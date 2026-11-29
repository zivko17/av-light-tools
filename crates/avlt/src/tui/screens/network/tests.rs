use std::net::Ipv4Addr;
use std::sync::Arc;
#[cfg(not(windows))]
use std::time::Instant;

use avlt_core::config::TuiConfig;
use avlt_core::net::model::{Adapter, PingHost, PingRound};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::symbols::Marker;

use super::ping::{PingRow, apply_round, loss_level};
use super::*;
use crate::jobs::{NoWake, Runner};
use crate::tui::app::{App, Cx, Effect, Notice, Tab};
use crate::tui::event::Event;
use crate::tui::feeds::{Feeds, Slot, UNSUPPORTED};
use crate::tui::screens::sample;
use crate::tui::test_util::draw_with;
use avlt_core::sys::format::Level;

fn runner() -> Runner {
    Runner::new(Arc::new(NoWake), "t").unwrap()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ch(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

/// An app whose feeds read nothing.
fn app() -> App {
    App::with_feeds(runner(), TuiConfig::default(), false, Feeds::default())
}

fn app_key(a: &mut App, k: KeyEvent) -> Vec<Effect> {
    a.handle(Event::Key(k))
}

/// Sends `keys` to the screen; returns the effects and the last notice.
fn press(
    scr: &mut NetworkScreen,
    feeds: &Feeds,
    runner: &Runner,
    keys: &[KeyEvent],
) -> (Vec<Effect>, Option<Notice>) {
    let mut cx = Cx {
        runner,
        admin: false,
        effects: Vec::new(),
        notice: None,
    };
    for &k in keys {
        scr.handle(k, feeds, &mut cx);
    }
    (cx.effects, cx.notice)
}

fn draw(scr: &mut NetworkScreen, feeds: &Feeds, w: u16, h: u16) -> String {
    draw_with(w, h, |f| scr.render(f, f.area(), feeds, Marker::Braille))
}

fn named(name: &str) -> Adapter {
    Adapter {
        name: name.into(),
        ..sample::adapter()
    }
}

fn names(list: &[&str]) -> Slot<Vec<Adapter>> {
    Slot::Ready(list.iter().map(|n| named(n)).collect())
}

fn round(host: &str, ip: Option<Ipv4Addr>, ms: Option<u64>) -> PingRound {
    PingRound {
        elapsed_s: 0.0,
        hosts: vec![PingHost {
            host: host.into(),
            ip,
            online: ms.is_some(),
            latency_ms: ms,
            failures: 0,
        }],
    }
}

#[test]
fn subtab_keys_and_digits() {
    let mut a = app();
    app_key(&mut a, ch('2'));
    assert_eq!(a.tab(), Tab::Network);
    assert_eq!(a.network().pane(), NetPane::Info);
    app_key(&mut a, key(KeyCode::Right));
    assert_eq!(a.network().pane(), NetPane::Traffic);
    app_key(&mut a, ch(']'));
    assert_eq!(a.network().pane(), NetPane::Ping);
    app_key(&mut a, key(KeyCode::Left));
    app_key(&mut a, key(KeyCode::Left));
    app_key(&mut a, key(KeyCode::Left));
    assert_eq!(a.network().pane(), NetPane::IpConfig, "wraps to the last");
    // Digits stay global: another tab, and back to Network on the same pane.
    app_key(&mut a, ch('4'));
    assert_eq!(a.tab(), Tab::System);
    app_key(&mut a, ch('2'));
    assert_eq!(a.tab(), Tab::Network);
    assert_eq!(a.network().pane(), NetPane::IpConfig);
    // `open` picks a pane directly.
    a.network_mut().open(NetPane::Connections);
    assert_eq!(a.network().pane(), NetPane::Connections);
    let s = crate::tui::test_util::draw(&mut a, 170, 48);
    assert!(s.contains("Connections"), "{s}");
    let last = s.lines().last().unwrap();
    assert!(last.contains("sort") && last.contains("filter"), "{last}");
}

#[test]
fn adapter_selection_by_name() {
    let (r, feeds) = (runner(), Feeds::default());
    let mut scr = NetworkScreen::default();
    scr.set_adapters(names(&["Ethernet", "Wi-Fi", "vEthernet"]));
    assert_eq!(scr.selected_name(), Some("Ethernet"));
    press(&mut scr, &feeds, &r, &[key(KeyCode::Down)]);
    assert_eq!(scr.selected_name(), Some("Wi-Fi"));
    // Reordered: still Wi-Fi, on its new row.
    scr.set_adapters(names(&["vEthernet", "Ethernet", "Wi-Fi"]));
    assert_eq!(scr.selected_name(), Some("Wi-Fi"));
    assert_eq!(scr.list.selected(), Some(2));
    // A failed read keeps the name for when the list comes back.
    scr.set_adapters(Slot::Failed("boom".into()));
    assert_eq!(scr.selected_name(), Some("Wi-Fi"));
    scr.set_adapters(names(&["Wi-Fi", "Ethernet"]));
    assert_eq!(scr.selected_name(), Some("Wi-Fi"));
    // Gone: the same row, now another adapter.
    scr.set_adapters(names(&["Ethernet"]));
    assert_eq!(scr.selected_name(), Some("Ethernet"));
}

#[test]
fn first_selection_is_the_default_adapter() {
    let feeds = sample::feeds();
    let mut scr = NetworkScreen::default();
    scr.follow(&feeds);
    scr.set_adapters(names(&["Wi-Fi", "Ethernet 2"]));
    assert_eq!(scr.selected_name(), Some("Ethernet 2"));
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("● Ethernet 2"), "{s}");
    assert!(!s.contains("● Wi-Fi"), "{s}");
}

#[test]
fn ping_stats_rows() {
    let ip = Ipv4Addr::new(8, 8, 8, 8);
    let mut rows = vec![
        PingRow::new("8.8.8.8".into()),
        PingRow::new("nope.invalid".into()),
    ];
    apply_round(&mut rows, &round("8.8.8.8", Some(ip), Some(10)));
    apply_round(&mut rows, &round("8.8.8.8", Some(ip), None));
    apply_round(&mut rows, &round("8.8.8.8", Some(ip), Some(20)));
    apply_round(&mut rows, &round("nope.invalid", None, None));
    let st = &rows[0].stats;
    assert_eq!(st.sent, 3);
    assert_eq!(st.min_ms, Some(10));
    assert_eq!(st.max_ms, Some(20));
    assert_eq!(st.avg_ms(), Some(15.0));
    assert_eq!(st.loss_pct().round(), 33.0);
    assert_eq!(rows[0].last, Some(Some(20)));
    // An unresolved host counts nothing and shows ERROR.
    assert!(rows[1].unresolved());
    assert_eq!(rows[1].stats.sent, 0);

    let feeds = sample::feeds();
    let mut scr = NetworkScreen::default();
    scr.ping.rows = rows;
    scr.open(NetPane::Ping);
    let s = draw(&mut scr, &feeds, 170, 48);
    let line = s.lines().find(|l| l.contains("8.8.8.8 ")).unwrap_or("");
    assert!(line.contains("33 %"), "{s}");
    assert!(line.contains("10 / 15.0 / 20"), "{line}");
    assert!(line.contains("20 ms"), "{line}");
    let bad = s.lines().find(|l| l.contains("nope.invalid")).unwrap_or("");
    assert!(bad.contains("ERROR"), "{s}");
}

#[test]
fn loss_thresholds() {
    assert_eq!(loss_level(0.0), Level::Good);
    assert_eq!(loss_level(2.0), Level::Warn);
    assert_eq!(loss_level(5.0), Level::Bad);
    assert_eq!(loss_level(100.0), Level::Bad);
}

#[test]
fn ping_hosts_field_is_text() {
    let mut a = app();
    app_key(&mut a, ch('2'));
    a.network_mut().open(NetPane::Ping);
    assert!(!a.text_focus());
    assert_eq!(a.network().ping.hosts_text(), "8.8.8.8, 1.1.1.1");
    app_key(&mut a, ch('a'));
    assert!(a.text_focus());
    assert!(app_key(&mut a, ch('q')).is_empty(), "q types");
    app_key(&mut a, ch('3'));
    assert_eq!(a.tab(), Tab::Network);
    assert_eq!(a.network().ping.hosts_text(), "8.8.8.8, 1.1.1.1q3");
    // ←/→ belong to the field: the pane stays.
    app_key(&mut a, key(KeyCode::Left));
    assert_eq!(a.network().pane(), NetPane::Ping);
    // Esc restores the targets and gives the keys back.
    app_key(&mut a, key(KeyCode::Esc));
    assert!(!a.text_focus());
    assert_eq!(a.network().ping.hosts_text(), "8.8.8.8, 1.1.1.1");
    // Enter applies the new list (spaces or commas between hosts).
    app_key(&mut a, ch('a'));
    for c in " 192.168.1.1".chars() {
        app_key(&mut a, ch(c));
    }
    app_key(&mut a, key(KeyCode::Enter));
    assert!(!a.text_focus());
    let hosts: Vec<&str> = a
        .network()
        .ping
        .rows
        .iter()
        .map(|r| r.host.as_str())
        .collect();
    assert_eq!(hosts, ["8.8.8.8", "1.1.1.1", "192.168.1.1"]);
    // An empty list is refused in the field.
    app_key(&mut a, ch('a'));
    for _ in 0..40 {
        app_key(&mut a, key(KeyCode::Backspace));
    }
    app_key(&mut a, key(KeyCode::Enter));
    assert!(a.text_focus(), "still editing");
    app_key(&mut a, key(KeyCode::Esc));
    app_key(&mut a, ch('3'));
    assert_eq!(a.tab(), Tab::Scan);
}

#[test]
fn ping_remove_and_pause() {
    let (r, feeds) = (runner(), Feeds::default());
    let mut scr = NetworkScreen::default();
    scr.open(NetPane::Ping);
    press(
        &mut scr,
        &feeds,
        &r,
        &[key(KeyCode::Down), key(KeyCode::Down), ch('d')],
    );
    assert_eq!(scr.ping.hosts_text(), "8.8.8.8");
    assert!(!scr.ping.paused);
    press(&mut scr, &feeds, &r, &[ch(' ')]);
    assert!(scr.ping.paused);
    let s = draw(&mut scr, &feeds, 100, 30);
    assert!(s.contains("paused"), "{s}");
}

// `on_tick` reads the adapter list (Unsupported at once on Linux).
#[cfg(not(windows))]
#[test]
fn hidden_panes_run_nothing() {
    let (r, feeds) = (runner(), sample::feeds());
    let mut scr = NetworkScreen::default();
    scr.follow(&feeds);
    scr.set_adapters(Slot::Ready(sample::network_adapters()));
    // Traffic on the default adapter reuses the feed: no meter of its own.
    scr.open(NetPane::Traffic);
    scr.ping.paused = true;
    scr.conns.stale = false;
    scr.on_tick(Instant::now(), &feeds, &r);
    assert!(scr.traffic.running_for().is_none());
    assert!(scr.ping.job.is_none());
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("TRAFFIC · Ethernet 2"), "{s}");
    assert!(s.contains("RX") && s.contains("48.2 Mb/s"), "{s}");
}

#[cfg(not(windows))]
#[test]
fn traffic_stops_on_leave() {
    let (r, feeds) = (runner(), sample::feeds());
    let mut scr = NetworkScreen::default();
    scr.follow(&feeds);
    scr.set_adapters(Slot::Ready(sample::network_adapters()));
    scr.open(NetPane::Traffic);
    press(&mut scr, &feeds, &r, &[key(KeyCode::Down)]);
    assert_eq!(scr.selected_name(), Some("Dante Primary"));
    scr.on_tick(Instant::now(), &feeds, &r);
    assert_eq!(scr.traffic.running_for(), Some("Dante Primary"));
    scr.leave();
    assert!(scr.traffic.running_for().is_none());
    // Another adapter or another pane stops it too.
    scr.on_tick(Instant::now(), &feeds, &r);
    assert!(scr.traffic.running_for().is_some());
    press(&mut scr, &feeds, &r, &[key(KeyCode::Down)]);
    assert!(scr.traffic.running_for().is_none());
    scr.on_tick(Instant::now(), &feeds, &r);
    assert_eq!(scr.traffic.running_for(), Some("Wi-Fi"));
    press(&mut scr, &feeds, &r, &[key(KeyCode::Right)]);
    assert!(scr.traffic.running_for().is_none());
}

#[test]
fn connections_sort_and_filter() {
    let (r, feeds) = (runner(), Feeds::default());
    let mut scr = NetworkScreen::default();
    scr.conns.data = Slot::Ready(sample::connections());
    scr.conns.stale = false;
    scr.open(NetPane::Connections);
    let first = |scr: &NetworkScreen| {
        let v = scr.conns.visible();
        scr.conns.data.ready().unwrap()[v[0]].process.clone()
    };
    assert_eq!(first(&scr), "chrome", "by process, case-insensitive");
    press(&mut scr, &feeds, &r, &[ch('o')]);
    assert_eq!(first(&scr), "svchost", "by PID");
    press(&mut scr, &feeds, &r, &[ch('/')]);
    assert!(scr.text_focus());
    press(&mut scr, &feeds, &r, &[ch('1'), ch('.'), ch('7'), ch('1')]);
    assert_eq!(scr.conns.visible().len(), 1);
    assert_eq!(first(&scr), "Companion");
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    assert!(!scr.text_focus());
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("192.168.1.71:9999"), "{s}");
    press(&mut scr, &feeds, &r, &[key(KeyCode::Esc)]);
    assert_eq!(scr.conns.visible().len(), 7);
}

#[test]
fn info_copies_the_ip() {
    let (r, feeds) = (runner(), sample::feeds());
    let mut scr = NetworkScreen::default();
    scr.follow(&feeds);
    scr.set_adapters(Slot::Ready(sample::network_adapters()));
    let (fx, _) = press(&mut scr, &feeds, &r, &[ch('c')]);
    assert_eq!(fx, vec![Effect::Copy("192.168.1.42".into())]);
    let s = draw(&mut scr, &feeds, 170, 48);
    for want in [
        "INFO · Ethernet 2",
        "192.168.1.42/24",
        "192.168.1.1",
        "1.1.1.1, 8.8.8.8",
        "Manual",
        "A4-BB-6D-12-9F-30",
        "1 Gbps",
        "83.45.112.9",
    ] {
        assert!(s.contains(want), "missing {want}\n{s}");
    }
    press(&mut scr, &feeds, &r, &[key(KeyCode::Down)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    for want in ["(none)", "(automatic)", "DHCP"] {
        assert!(s.contains(want), "missing {want}\n{s}");
    }
}

#[test]
fn home_and_network_print_the_same_rate() {
    let mut feeds = sample::feeds();
    if let Some(t) = &mut feeds.traffic {
        t.down_bps = 12.34e6;
        t.up_bps = 870e3;
    }
    let mut a = App::with_feeds(runner(), TuiConfig::default(), false, feeds);
    let home = crate::tui::test_util::draw(&mut a, 170, 48);
    a.network_mut().fill_sample(&sample::feeds());
    app_key(&mut a, ch('2'));
    a.network_mut().open(NetPane::Traffic);
    let net = crate::tui::test_util::draw(&mut a, 170, 48);
    for want in ["12.3 Mb/s", "870 kb/s"] {
        assert!(home.contains(want), "Home lacks {want}\n{home}");
        assert!(net.contains(want), "Network lacks {want}\n{net}");
    }
    // One unit label for rates (link speeds keep `1 Gbps`, as on Home).
    let rates = net.lines().find(|l| l.contains("▼ RX")).unwrap_or("");
    assert!(rates.contains("peak") && !rates.contains("bps"), "{rates}");
}

#[test]
fn pane_change_closes_fields() {
    let (r, feeds) = (runner(), Feeds::default());
    let mut scr = NetworkScreen::default();
    scr.open(NetPane::Ping);
    press(&mut scr, &feeds, &r, &[ch('a'), ch('x')]);
    assert!(scr.text_focus());
    scr.open(NetPane::Connections);
    assert!(!scr.text_focus());
    assert_eq!(
        scr.ping.hosts_text(),
        "8.8.8.8, 1.1.1.1",
        "the edit is dropped"
    );
    press(&mut scr, &feeds, &r, &[ch('/')]);
    assert!(scr.text_focus());
    // A click on a sub-tab title (row 0 of the screen) also closes the filter.
    draw(&mut scr, &feeds, 170, 48);
    let click = ratatui::crossterm::event::MouseEvent {
        kind: ratatui::crossterm::event::MouseEventKind::Down(
            ratatui::crossterm::event::MouseButton::Left,
        ),
        column: 2,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    scr.on_mouse(click, &feeds);
    assert_eq!(scr.pane(), NetPane::Info);
    assert!(!scr.text_focus());
}

#[cfg(not(windows))]
#[test]
fn meter_never_outlives_its_selection() {
    let (r, feeds) = (runner(), sample::feeds());
    let mut scr = NetworkScreen::default();
    scr.follow(&feeds);
    scr.set_adapters(Slot::Ready(sample::network_adapters()));
    scr.open(NetPane::Traffic);
    press(&mut scr, &feeds, &r, &[key(KeyCode::Down)]);
    scr.on_tick(Instant::now(), &feeds, &r);
    assert_eq!(scr.traffic.running_for(), Some("Dante Primary"));
    // The list is read again without Dante: the selection lands on the default adapter,
    // whose traffic is the feed's; the next tick stops the meter.
    scr.set_adapters(Slot::Ready(vec![sample::adapter()]));
    assert_eq!(scr.selected_name(), Some("Ethernet 2"));
    scr.on_tick(Instant::now(), &feeds, &r);
    assert!(scr.traffic.running_for().is_none());
}

#[test]
fn renders_all_panes() {
    let sample_feeds = sample::feeds();
    let failed_feeds = sample::failed_feeds(UNSUPPORTED);
    for pane in NetPane::ALL {
        for (w, h) in [(100, 30), (170, 48)] {
            let mut scr = NetworkScreen::default();
            scr.fill_sample(&sample_feeds);
            scr.open(pane);
            let s = draw(&mut scr, &sample_feeds, w, h);
            assert!(s.contains("ADAPTERS"), "{pane:?} {w}x{h}\n{s}");
            assert!(s.contains("Who is on"), "{pane:?} {w}x{h}\n{s}");

            let mut scr = NetworkScreen::default();
            scr.set_adapters(Slot::Failed(UNSUPPORTED.into()));
            scr.conns.data = Slot::Failed(UNSUPPORTED.into());
            scr.open(pane);
            let s = draw(&mut scr, &failed_feeds, w, h);
            if matches!(
                pane,
                NetPane::Info | NetPane::Traffic | NetPane::Connections
            ) {
                assert!(s.contains(UNSUPPORTED), "{pane:?} {w}x{h}\n{s}");
            }
        }
    }
    // Every pane through the app, tiny and huge, editing and filtering.
    let mut a = App::with_feeds(runner(), TuiConfig::default(), false, sample::feeds());
    a.network_mut().fill_sample(&sample::feeds());
    app_key(&mut a, ch('2'));
    for pane in NetPane::ALL {
        a.network_mut().open(pane);
        for (w, h) in [(100, 30), (140, 40), (200, 60)] {
            crate::tui::test_util::draw(&mut a, w, h);
        }
    }
    a.network_mut().open(NetPane::Ping);
    app_key(&mut a, ch('a'));
    crate::tui::test_util::draw(&mut a, 100, 30);
}
