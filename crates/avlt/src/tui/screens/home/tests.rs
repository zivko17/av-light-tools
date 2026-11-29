use std::sync::Arc;

use avlt_core::config::TuiConfig;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::*;
use crate::jobs::{NoWake, Runner};
use crate::tui::app::App;
use crate::tui::event::Event;
use crate::tui::feeds::UNSUPPORTED;
use crate::tui::screens::sample;
use crate::tui::test_util::draw;

fn app(feeds: Feeds) -> App {
    let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
    App::with_feeds(runner, TuiConfig::default(), false, feeds)
}

fn code(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

const TITLES: [&str; 7] = [
    "NETWORK", "LATENCY", "SYSTEM", "AUDIO", "VIDEO", "SCAN", "EDID",
];

#[test]
fn home_renders_with_failed_feeds() {
    let mut a = app(sample::failed_feeds(UNSUPPORTED));
    for (w, h) in [(170, 48), (100, 30)] {
        let s = draw(&mut a, w, h);
        for t in TITLES {
            assert!(s.contains(t), "{t} missing at {w}×{h}\n{s}");
        }
        assert!(s.contains(UNSUPPORTED), "{s}");
        assert_eq!(s.contains("TRAFFIC"), w >= 140, "{s}");
    }
}

#[test]
fn home_renders_loading_feeds() {
    let mut a = app(Feeds::default());
    for (w, h) in [(100, 30), (139, 40), (170, 48), (240, 70)] {
        let s = draw(&mut a, w, h);
        assert!(s.contains("…"), "{s}");
        assert!(s.contains("Reading network adapter…"), "{s}");
        assert!(!s.contains("No network adapter with IPv4"), "{s}");
    }
}

#[test]
fn home_renders_sample_data() {
    let mut a = app(sample::feeds());
    *a.scan_state_mut() = sample::scan_state();
    let s = draw(&mut a, 170, 48);
    for want in [
        "192.168.1.42",
        "Focusrite",
        "3840×2160 @ 60",
        "TRAFFIC · Ethernet 2",
        "Gateway",
        "router-foh",
        "SCAN 192.168.1.0/24",
        "DELL U2723QE",
        "DEL 41A9 · 2023",
        "NDI Access Manager",
        "Arena",
    ] {
        assert!(s.contains(want), "missing {want:?}\n{s}");
    }
    // The narrow layout folds Traffic into Network.
    let s = draw(&mut a, 120, 40);
    assert!(!s.contains("TRAFFIC") && s.contains("▼ RX"), "{s}");
}

#[test]
fn home_enter_opens_detail() {
    let mut a = app(Feeds::default());
    draw(&mut a, 170, 48);
    for _ in 0..3 {
        a.handle(code(KeyCode::Tab));
    }
    a.handle(code(KeyCode::Enter));
    assert_eq!(a.tab(), Tab::System);
    a.set_tab(Tab::Home);
    // Shift+Tab back to Latency, which opens Network.
    a.handle(Event::Key(KeyEvent::new(
        KeyCode::BackTab,
        KeyModifiers::SHIFT,
    )));
    a.handle(code(KeyCode::Enter));
    assert_eq!(a.tab(), Tab::Network);
}

#[test]
fn home_focus_wraps_and_skips_hidden_traffic() {
    let mut h = HomeScreen::default();
    h.move_focus(-1);
    assert_eq!(h.focus, HomePanel::Edid);
    h.move_focus(1);
    assert_eq!(h.focus, HomePanel::Network);
    h.move_focus(1);
    assert_eq!(h.focus, HomePanel::Traffic);
    h.narrow = true;
    h.focus = HomePanel::Network;
    h.move_focus(1);
    assert_eq!(h.focus, HomePanel::Latency);
}

#[test]
fn home_click_focuses_panel() {
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let mut a = app(sample::failed_feeds(UNSUPPORTED));
    let s = draw(&mut a, 170, 48);
    let (y, line) = s
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("AUDIO"))
        .unwrap();
    let x = line[..line.find("AUDIO").unwrap()].chars().count();
    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: u16::try_from(x).unwrap(),
        row: u16::try_from(y + 2).unwrap(),
        modifiers: KeyModifiers::NONE,
    };
    a.handle(Event::Mouse(click));
    a.handle(code(KeyCode::Enter));
    assert_eq!(a.tab(), Tab::Audio);
}

#[test]
fn home_s_without_adapter_is_a_notice() {
    let s_key = || Event::Key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
    // Still loading: a plain notice, no warning.
    let mut a = app(Feeds::default());
    assert!(a.handle(s_key()).is_empty());
    let s = draw(&mut a, 170, 48);
    let footer = s.lines().last().unwrap();
    assert!(footer.contains("Reading network adapter…"), "{footer}");
    // Read, but without IPv4: the warning, in the panel and on `s`.
    let mut feeds = Feeds::default();
    let mut adapter = sample::adapter();
    adapter.ipv4.clear();
    feeds.adapter = crate::tui::feeds::Slot::Ready(adapter);
    let mut a = app(feeds);
    a.handle(s_key());
    let s = draw(&mut a, 170, 48);
    let footer = s.lines().last().unwrap();
    assert!(footer.contains("No network adapter with IPv4"), "{footer}");
    assert_eq!(s.matches("No network adapter with IPv4").count(), 2, "{s}");
}

#[test]
fn home_edid_wraps() {
    use avlt_core::edid::check::{Finding, Severity};
    let warn = "Preferred timing 3840x2160 at 60 Hz exceeds the HDMI 2.0 TMDS limit of the sink port today";
    assert_eq!(warn.chars().count(), 90);
    let finding = |severity, message: &str| Finding {
        severity,
        message: message.into(),
        hint: None,
    };
    let mut e = sample::edid_summary(1, "DELL U2723QE", &sample::edid_256());
    e.findings = vec![
        finding(Severity::Warn, warn),
        finding(Severity::Ok, "Checksums valid"),
        finding(Severity::Warn, warn),
    ];
    let mut feeds = Feeds::default();
    feeds.edid = crate::tui::feeds::Slot::Ready(vec![e]);
    let s = crate::tui::test_util::draw_with(60, 7, |f| panels::edid(f, f.area(), &feeds, false));
    let words: Vec<&str> = warn.split_whitespace().collect();
    let mut warn_rows = 0;
    for row in s.lines() {
        // The panel's inside, without the borders: a warning's first line (`  ⚠ …`) or
        // one of its continuations (indented under the text).
        let inner: String = row.chars().skip(2).take(56).collect();
        let text = match inner.strip_prefix("  ⚠ ") {
            Some(t) => t,
            None if inner.starts_with("    ") => &inner,
            None => continue,
        };
        if text.trim().is_empty() {
            continue;
        }
        warn_rows += 1;
        for w in text.split_whitespace() {
            assert!(words.contains(&w), "{w:?} cut mid-word\n{s}");
        }
    }
    assert!(warn_rows >= 2, "the warning is not wrapped\n{s}");
    assert!(s.contains("Checksums valid"), "{s}");
    assert!(s.contains("+1 more"), "{s}");
    // Each line stays inside the panel.
    assert!(s.lines().all(|l| l.chars().count() == 60), "{s}");
}
