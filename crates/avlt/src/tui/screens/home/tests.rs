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
    layout(area, &vis, 4)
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
    let s = crate::tui::test_util::draw_with(60, 7, |f| {
        panels::edid(f, f.area(), &feeds, false, Some(7))
    });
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

fn history(values: &[f64]) -> crate::tui::widgets::History {
    let mut h = crate::tui::widgets::History::new(300);
    for &v in values {
        h.push(v);
    }
    h
}

fn graph_feeds() -> Feeds {
    let mut feeds = sample::feeds();
    let wave: Vec<f64> = (0..120).map(|i| f64::from(i % 7) * 1e6).collect();
    let mut rx = wave.clone();
    rx[60] = 43e6;
    feeds.rx_hist = history(&rx);
    feeds.tx_hist = history(&wave);
    feeds
}

#[test]
fn network_panel_shows_now_peak_and_scale() {
    let feeds = graph_feeds();
    let s = crate::tui::test_util::draw_with(100, 14, |f| {
        panels::network(f, f.area(), &feeds, false, Marker::Braille, Some(2))
    });
    assert!(s.contains("peak 43 Mb/s"), "{s}");
    assert!(s.contains("50 Mb/s"), "{s}");
    assert!(s.contains("▼ RX"), "{s}");
}

#[test]
fn rate_short_is_whole_numbers() {
    assert_eq!(panels::rate_short(43e6), "43 Mb/s");
    assert_eq!(panels::rate_short(50e6), "50 Mb/s");
    assert_eq!(panels::rate_short(551e3), "551 kb/s");
}

#[test]
fn latency_panel_shows_stats() {
    let feeds = graph_feeds();
    let s = crate::tui::test_util::draw_with(100, 14, |f| {
        panels::latency(f, f.area(), &feeds, false, Marker::Braille)
    });
    for want in ["min", "avg", "max", "loss 0.0 %", "last 5 min"] {
        assert!(s.contains(want), "missing {want}\n{s}");
    }
}

#[test]
fn latency_panel_shows_loss_column() {
    let mut feeds = graph_feeds();
    feeds.pings[0].record(None);
    let s = crate::tui::test_util::draw_with(100, 14, |f| {
        panels::latency(f, f.area(), &feeds, false, Marker::Braille)
    });
    assert!(s.contains('╎'), "{s}");
    assert!(
        !s.contains("loss 0.0 %") || s.matches("loss 0.0 %").count() < 4,
        "{s}"
    );
}

#[test]
fn latency_panel_without_targets() {
    let mut feeds = graph_feeds();
    feeds.pings.clear();
    let s = crate::tui::test_util::draw_with(100, 14, |f| {
        panels::latency(f, f.area(), &feeds, false, Marker::Braille)
    });
    assert!(s.contains("No targets — press , to add one"), "{s}");
}

#[test]
fn traffic_panel_axis_labels() {
    let feeds = graph_feeds();
    let s = crate::tui::test_util::draw_with(100, 12, |f| {
        panels::traffic(f, f.area(), &feeds, false, Marker::Braille)
    });
    for want in ["50 Mb/s", "25 Mb/s", " 0 ", "last 5 min", "▼ RX", "▲ TX"] {
        assert!(s.contains(want), "missing {want:?}\n{s}");
    }
}

#[test]
fn panel_hints_follow_hidden_tabs() {
    let mut a = app(sample::feeds());
    let s = draw(&mut a, 170, 48);
    for want in ["2 detail", "4 detail", "5 detail", "6 detail", "7 detail"] {
        assert!(s.contains(want), "missing {want}\n{s}");
    }
    let mut cfg = crate::tui::test_util::all_on();
    cfg.tabs.network = false;
    cfg.tabs.audio = false;
    a.apply_config(cfg);
    let s = draw(&mut a, 170, 48);
    // Home 1, Scan 2, System 3, Video 4, EDID 5, Tools 6.
    for want in ["3 detail", "4 detail", "5 detail"] {
        assert!(s.contains(want), "missing {want}\n{s}");
    }
    for gone in ["2 detail", "6 detail", "7 detail"] {
        assert!(!s.contains(gone), "{gone} left\n{s}");
    }
    // The Network panel's tab is hidden: its bottom edge (shared with Latency) has no hint.
    let net_bottom = s
        .lines()
        .find(|l| l.contains('╰') && l.contains("continuous ping"))
        .unwrap();
    assert!(!net_bottom.contains("detail"), "{net_bottom}");
}

#[test]
fn short_home_keeps_key_figures() {
    // Windows Terminal's default 120×30 and the narrowest sizes: the Network panel
    // keeps RX/TX, Latency its min · avg · max and loss, Traffic stays.
    for (w, h) in [(100, 30), (120, 30), (139, 34)] {
        let mut a = app(graph_feeds());
        let s = draw(&mut a, w, h);
        assert_eq!(s.matches("▼ RX").count(), 2, "{w}×{h}\n{s}");
        assert_eq!(s.matches("▲ TX").count(), 2, "{w}×{h}\n{s}");
        assert!(s.contains("peak 43 Mb/s"), "{w}×{h}\n{s}");
        assert_eq!(s.matches("avg ").count(), 4, "{w}×{h}\n{s}");
        assert_eq!(s.matches("loss 0.0 %").count(), 4, "{w}×{h}\n{s}");
        assert!(s.contains("TRAFFIC"), "{w}×{h}\n{s}");
    }
}

#[test]
fn short_home_with_many_targets_keeps_stats() {
    let mut feeds = graph_feeds();
    let extra = feeds.pings[1].clone();
    feeds.pings.extend([extra.clone(), extra]);
    let mut a = app(feeds);
    let s = draw(&mut a, 100, 30);
    // One line per target: name, ms and min avg max, nothing cut.
    assert_eq!(s.matches("avg ").count(), 6, "{s}");
    assert_eq!(s.matches("max 1.0 ").count(), 4, "{s}");
    assert!(s.contains("peak 43 Mb/s"), "{s}");
}

#[test]
fn network_panel_drops_spacer_when_short() {
    let feeds = graph_feeds();
    for h in [7, 6] {
        let s = crate::tui::test_util::draw_with(60, h, |f| {
            panels::network(f, f.area(), &feeds, false, Marker::Braille, Some(2))
        });
        assert!(s.contains("▼ RX") && s.contains("▲ TX"), "{s}");
    }
}

#[test]
fn short_layout_shares_by_need() {
    // 120×30: body 27. Latency's four targets get two lines each, Traffic the rest.
    let l = rects(Rect::new(0, 0, 120, 27), &[]);
    let h = |p| rect_of(&l, p).height;
    assert_eq!(h(HomePanel::Network), 10);
    assert_eq!(h(HomePanel::System), 6);
    assert_eq!(h(HomePanel::Video), 6);
    assert_eq!(h(HomePanel::Traffic), 5);
    // Spare lines go to the shortest rows first.
    let l = rects(Rect::new(0, 0, 130, 37), &[]);
    let hs: Vec<u16> = [
        HomePanel::Network,
        HomePanel::System,
        HomePanel::Video,
        HomePanel::Traffic,
    ]
    .into_iter()
    .map(|p| rect_of(&l, p).height)
    .collect();
    assert_eq!(hs, [10, 9, 9, 9]);
}
