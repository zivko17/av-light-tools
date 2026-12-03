use std::sync::Arc;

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
    App::with_feeds(runner, crate::tui::test_util::all_on(), false, feeds)
}

fn code(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

const TITLES: [&str; 7] = [
    "NETWORK", "LATENCY", "SYSTEM", "AUDIO", "VIDEO", "TRAFFIC", "EDID",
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
    }
}

#[test]
fn home_renders_loading_feeds() {
    let mut a = app(Feeds::default());
    for (w, h) in [(100, 30), (139, 40), (170, 48), (240, 70)] {
        let s = draw(&mut a, w, h);
        assert!(s.contains("…"), "{s}");
    }
}

#[test]
fn home_renders_sample_data() {
    let mut a = app(sample::feeds());
    let s = draw(&mut a, 170, 48);
    for want in [
        "192.168.1.42",
        "Focusrite",
        "3840×2160 @ 60",
        "TRAFFIC · Ethernet 2",
        "Gateway",
        "DELL U2723QE",
        "DEL 41A9 · 2023",
        "NDI Access Manager",
        "Arena",
    ] {
        assert!(s.contains(want), "missing {want:?}\n{s}");
    }
}

#[test]
fn home_enter_opens_detail() {
    let mut a = app(Feeds::default());
    draw(&mut a, 170, 48);
    for _ in 0..2 {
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
fn home_focus_wraps_and_skips_hidden() {
    let mut h = HomeScreen::default();
    h.move_focus(-1);
    assert_eq!(h.focus, HomePanel::Edid);
    h.move_focus(1);
    assert_eq!(h.focus, HomePanel::Network);
    h.move_focus(1);
    assert_eq!(h.focus, HomePanel::Latency);
    h.set_visible(vec![HomePanel::Network, HomePanel::Audio, HomePanel::Edid]);
    h.focus = HomePanel::Network;
    h.move_focus(1);
    assert_eq!(h.focus, HomePanel::Audio);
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
fn home_has_no_scan() {
    let mut a = app(Feeds::default());
    let s = draw(&mut a, 170, 48);
    assert!(!s.contains("SCAN"), "{s}");
    let key = Event::Key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
    assert!(a.handle(key).is_empty());
    assert!(!a.scan_state_mut().running);
    assert_eq!(a.tab(), Tab::Home);
}

#[test]
fn narrow_home_shows_traffic() {
    let mut a = app(sample::feeds());
    let s = draw(&mut a, 130, 40);
    assert!(s.contains("TRAFFIC"), "{s}");
}

fn rects(area: Rect, hidden: &[HomePanel]) -> Vec<(Rect, HomePanel)> {
    let vis: Vec<_> = HomePanel::ALL
        .into_iter()
        .filter(|p| !hidden.contains(p))
        .collect();
    layout(area, &vis)
}

fn rect_of(l: &[(Rect, HomePanel)], p: HomePanel) -> Rect {
    l.iter().find(|(_, q)| *q == p).unwrap().0
}

#[test]
fn layout_reflows_hidden_panels() {
    let area = Rect::new(0, 0, 180, 50);
    let full = rects(area, &[]);
    assert_eq!(full.len(), 7);
    let sys = rect_of(&full, HomePanel::System);
    assert!(sys.width < 70, "{sys:?}");
    // Audio hidden: System and Video split row 2 in halves.
    let l = rects(area, &[HomePanel::Audio]);
    let (sys, vid) = (
        rect_of(&l, HomePanel::System),
        rect_of(&l, HomePanel::Video),
    );
    assert_eq!(sys.width + vid.width, 180);
    assert!(sys.width.abs_diff(vid.width) <= 1, "{sys:?} {vid:?}");
    assert_eq!(sys.y, vid.y);
    // Traffic and EDID hidden: two rows, the second fills to the bottom.
    let l = rects(area, &[HomePanel::Traffic, HomePanel::Edid]);
    assert_eq!(l.len(), 5);
    let net = rect_of(&l, HomePanel::Network);
    let sys = rect_of(&l, HomePanel::System);
    assert_eq!(net.height, 14);
    assert_eq!(sys.y + sys.height, 50);
    // Traffic alone fills its row; with EDID it keeps 62/38.
    let l = rects(area, &[HomePanel::Edid]);
    assert_eq!(rect_of(&l, HomePanel::Traffic).width, 180);
    let t = rect_of(&full, HomePanel::Traffic);
    let e = rect_of(&full, HomePanel::Edid);
    assert_eq!(t.width, 112);
    assert_eq!(e.width, 68);
    // A whole row hidden vanishes.
    let l = rects(
        area,
        &[HomePanel::System, HomePanel::Audio, HomePanel::Video],
    );
    assert_eq!(rect_of(&l, HomePanel::Traffic).y, 14);
}

#[test]
fn narrow_layout_rows() {
    let l = rects(Rect::new(0, 0, 130, 60), &[]);
    let t = rect_of(&l, HomePanel::Traffic);
    assert_eq!((t.x, t.width, t.y + t.height), (0, 130, 60));
    let v = rect_of(&l, HomePanel::Video);
    let e = rect_of(&l, HomePanel::Edid);
    assert_eq!(v.y, e.y);
}

#[test]
fn hiding_current_panel_moves_focus() {
    let mut h = HomeScreen {
        focus: HomePanel::Audio,
        ..Default::default()
    };
    h.set_visible(
        HomePanel::ALL
            .into_iter()
            .filter(|&p| p != HomePanel::Audio)
            .collect(),
    );
    assert_eq!(h.focus, HomePanel::Network);
}

#[test]
fn all_panels_hidden_message() {
    let mut a = app(Feeds::default());
    let mut cfg = crate::tui::test_util::all_on();
    for k in avlt_core::config::HomePanels::KEYS {
        cfg.home.set(k, false);
    }
    a.apply_config(cfg);
    let s = draw(&mut a, 170, 48);
    assert!(
        s.contains("All panels are hidden — press , to choose"),
        "{s}"
    );
    assert!(a.handle(code(KeyCode::Enter)).is_empty());
    assert_eq!(a.tab(), Tab::Home);
}

#[test]
fn video_without_ndi_has_no_ndi_line() {
    let mut cfg = crate::tui::test_util::all_on();
    cfg.tools.set("ndi", false);
    let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
    let mut a = App::with_feeds(runner, cfg, false, sample::feeds());
    let s = draw(&mut a, 170, 48);
    assert!(!s.contains("NDI"), "{s}");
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
