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
    let mut cx = Cx {
        runner: &r,
        admin: false,
        effects: Vec::new(),
        notice: None,
    };
    scr.on_mouse(click, &feeds, &mut cx);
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

// ---------------------------------------------------------------- Ports, Who is on,
// Speed test, IP config. Nothing here changes the network: IP config runs on doubles
// (`IpOps`), and the pane's default ops in tests are inert too.

mod changes {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::time::{Duration, Instant};

    use avlt_core::Error;
    use avlt_core::config::Config;

    use super::*;
    use crate::jobs::Status;
    use crate::tui::screens::network::ipconfig::IpOps;
    use crate::tui::screens::network::speedtest::{SpeedOutcome, outcome};

    /// Ops that change nothing, for the fields a test does not count.
    fn inert() -> IpOps {
        IpOps {
            load: || Ok(Config::default()),
            setip_adapter: |_| Ok(named("Ethernet")),
            find_adapter: |n| Ok(named(n)),
            apply: |_, _| Err(Error::Other("double".into())),
            wait: |n, _| Some(named(n)),
            restart: |_| Err(Error::Other("double".into())),
            flush: || Err(Error::Other("double".into())),
        }
    }

    fn cx(runner: &Runner, admin: bool) -> Cx<'_> {
        Cx {
            runner,
            admin,
            effects: Vec::new(),
            notice: None,
        }
    }

    /// The IP config pane with the default profiles (`0`, `1`) and `ops`.
    fn ip_screen(ops: IpOps) -> NetworkScreen {
        let mut scr = NetworkScreen::default();
        scr.set_adapters(Slot::Ready(sample::network_adapters()));
        scr.ipconf.ops = ops;
        scr.ipconf.set_config(Ok(Config::default()));
        scr.open(NetPane::IpConfig);
        scr
    }

    fn send(scr: &mut NetworkScreen, cx: &mut Cx, keys: &[KeyEvent]) {
        let feeds = Feeds::default();
        for &k in keys {
            scr.handle(k, &feeds, cx);
        }
    }

    fn typed(text: &str) -> Vec<KeyEvent> {
        text.chars().map(ch).collect()
    }

    /// Polls until `done` holds (5 s at most).
    fn wait_for(scr: &mut NetworkScreen, done: impl Fn(&NetworkScreen) -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !done(scr) {
            assert!(Instant::now() < end, "timed out");
            scr.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn ipconfig_invalid_target_marks_field() {
        let r = runner();
        let mut scr = ip_screen(inert());
        let mut c = cx(&r, true);
        send(&mut scr, &mut c, &[ch('e')]);
        assert!(scr.text_focus(), "e edits the form");
        send(&mut scr, &mut c, &[key(KeyCode::Backspace); 4]);
        send(&mut scr, &mut c, &typed("192.168.1.300/24"));
        send(&mut scr, &mut c, &[key(KeyCode::Enter)]);
        let err = scr.ipconf.form.form.fields[0].error.clone();
        assert!(err.is_some_and(|e| e.contains("192.168.1.300")));
        assert!(scr.ipconf.confirm.is_none(), "nothing opens");
        assert!(!scr.ipconf.looking_up(), "no adapter lookup either");
        assert!(scr.text_focus(), "back in the field to fix it");
        let s = draw(&mut scr, &Feeds::default(), 170, 48);
        assert!(s.contains("192.168.1.300"), "{s}");
        // A bad gateway is marked on the gateway field.
        send(&mut scr, &mut c, &[key(KeyCode::Esc)]);
        scr.ipconf.form.form.fields[0] =
            crate::tui::widgets::Field::text("Target").with_value("192.168.1.25/24");
        scr.ipconf.form.form.fields[1] =
            crate::tui::widgets::Field::text("Gateway").with_value("192.168.1");
        send(&mut scr, &mut c, &[key(KeyCode::Enter)]);
        assert!(scr.ipconf.form.form.fields[1].error.is_some());
        assert!(scr.ipconf.confirm.is_none());
    }

    static ADMIN_APPLIED: AtomicUsize = AtomicUsize::new(0);
    static ADMIN_LOOKUPS: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn ipconfig_needs_admin() {
        let r = runner();
        let mut scr = ip_screen(IpOps {
            apply: |_, _| {
                ADMIN_APPLIED.fetch_add(1, SeqCst);
                Ok(())
            },
            setip_adapter: |_| {
                ADMIN_LOOKUPS.fetch_add(1, SeqCst);
                Ok(named("Ethernet"))
            },
            ..inert()
        });
        let mut c = cx(&r, false);
        send(&mut scr, &mut c, &[key(KeyCode::Enter)]);
        let title = scr.ipconf.confirm.as_ref().map(|d| d.title.clone());
        assert_eq!(title.as_deref(), Some("Relaunch as administrator?"));
        assert!(scr.text_focus(), "the dialog takes the keys");
        // Typed ahead, before the dialog is drawn: nothing.
        send(&mut scr, &mut c, &[ch('y')]);
        assert!(c.effects.is_empty());
        let s = draw(&mut scr, &Feeds::default(), 170, 48);
        assert!(s.contains("Relaunch as administrator?"), "{s}");
        send(&mut scr, &mut c, &[ch('y')]);
        assert_eq!(c.effects, vec![Effect::RelaunchAdmin]);
        assert!(scr.ipconf.confirm.is_none());
        assert!(!scr.busy());
        // `R` needs it too.
        let mut c = cx(&r, false);
        send(&mut scr, &mut c, &[ch('R')]);
        let title = scr.ipconf.confirm.as_ref().map(|d| d.title.clone());
        assert_eq!(title.as_deref(), Some("Relaunch as administrator?"));
        send(&mut scr, &mut c, &[key(KeyCode::Esc)]);
        assert!(c.effects.is_empty(), "cancelled");
        std::thread::sleep(Duration::from_millis(50));
        scr.poll();
        assert_eq!(ADMIN_APPLIED.load(SeqCst), 0, "never applied");
        assert_eq!(ADMIN_LOOKUPS.load(SeqCst), 0, "not even looked up");
    }

    static HELP_APPLIED: AtomicUsize = AtomicUsize::new(0);

    /// A lookup that ends while the `?` help is open opens its "Set …?" dialog on top: the
    /// help closes, and a `y` typed before the dialog is drawn applies nothing.
    #[test]
    fn ipconfig_dialog_is_never_hidden_under_help() {
        let mut a = App::with_feeds(runner(), TuiConfig::default(), true, Feeds::default());
        app_key(&mut a, ch('2'));
        let scr = a.network_mut();
        scr.set_adapters(Slot::Ready(sample::network_adapters()));
        scr.ipconf.ops = IpOps {
            apply: |_, _| {
                HELP_APPLIED.fetch_add(1, SeqCst);
                Ok(())
            },
            ..inert()
        };
        scr.ipconf.set_config(Ok(Config::default()));
        scr.open(NetPane::IpConfig);
        crate::tui::test_util::draw(&mut a, 170, 48);
        app_key(&mut a, key(KeyCode::Enter));
        assert!(a.network().ipconf.looking_up());
        app_key(&mut a, ch('?'));
        assert!(a.help_open(), "help opens while it looks up");
        let end = Instant::now() + Duration::from_secs(5);
        while a.network().ipconf.confirm.is_none() {
            assert!(Instant::now() < end, "timed out");
            a.handle(Event::Wake);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!a.help_open(), "the dialog closes the help");
        // Typed ahead, before a draw: nothing.
        assert!(app_key(&mut a, ch('y')).is_empty());
        assert!(a.network().ipconf.confirm.is_some());
        assert!(!a.network().busy());
        let s = crate::tui::test_util::draw(&mut a, 170, 48);
        assert!(s.contains("Set DHCP (automatic) on 'Ethernet'?"), "{s}");
        assert!(!s.contains("Graphs: "), "no help over it\n{s}");
        // `?` goes to the dialog, not to the help.
        app_key(&mut a, ch('?'));
        assert!(!a.help_open());
        app_key(&mut a, key(KeyCode::Esc));
        assert!(a.network().ipconf.confirm.is_none());
        std::thread::sleep(Duration::from_millis(50));
        a.handle(Event::Wake);
        assert_eq!(HELP_APPLIED.load(SeqCst), 0, "never applied");
    }

    static ONCE_APPLIED: AtomicUsize = AtomicUsize::new(0);
    static ONCE_RELEASE: AtomicBool = AtomicBool::new(false);

    #[test]
    fn ipconfig_double_enter_applies_once() {
        let r = runner();
        let mut scr = ip_screen(IpOps {
            apply: |_, _| {
                ONCE_APPLIED.fetch_add(1, SeqCst);
                let end = Instant::now() + Duration::from_secs(5);
                while !ONCE_RELEASE.load(SeqCst) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(())
            },
            ..inert()
        });
        let mut c = cx(&r, true);
        send(&mut scr, &mut c, &[key(KeyCode::Enter)]);
        assert!(
            scr.ipconf.looking_up(),
            "the adapter is looked up on the runner"
        );
        // Enter again while it looks up: nothing more.
        send(&mut scr, &mut c, &[key(KeyCode::Enter)]);
        wait_for(&mut scr, |s| s.ipconf.confirm.is_some());
        let lines: Vec<String> = scr.ipconf.confirm.as_ref().map_or(Vec::new(), |d| {
            d.lines.iter().map(ToString::to_string).collect()
        });
        let text = lines.join(" ");
        assert!(
            text.contains("Set DHCP (automatic) on 'Ethernet'?"),
            "{text}"
        );
        // The focus starts on Cancel: Enter there applies nothing.
        draw(&mut scr, &Feeds::default(), 170, 48);
        send(&mut scr, &mut c, &[key(KeyCode::Enter)]);
        assert!(scr.ipconf.confirm.is_none());
        assert!(!scr.busy());
        // Again, confirmed this time.
        send(&mut scr, &mut c, &[key(KeyCode::Enter)]);
        wait_for(&mut scr, |s| s.ipconf.confirm.is_some());
        draw(&mut scr, &Feeds::default(), 170, 48);
        send(
            &mut scr,
            &mut c,
            &[key(KeyCode::Right), key(KeyCode::Enter)],
        );
        assert!(scr.busy(), "the change counts as busy");
        // While it runs: no other dialog, by Enter or R.
        send(&mut scr, &mut c, &[key(KeyCode::Enter), ch('y'), ch('R')]);
        assert!(scr.ipconf.confirm.is_none());
        assert!(!scr.ipconf.looking_up());
        assert!(c.notice.is_some(), "it says why");
        ONCE_RELEASE.store(true, SeqCst);
        wait_for(&mut scr, |s| !s.busy());
        assert_eq!(ONCE_APPLIED.load(SeqCst), 1, "applied once");
        let s = draw(&mut scr, &Feeds::default(), 170, 48);
        assert!(s.contains("192.168.1.42/24"), "the re-read adapter\n{s}");
    }

    #[test]
    fn ipconfig_no_ip_yet() {
        let r = runner();
        let mut scr = ip_screen(IpOps {
            apply: |_, _| Ok(()),
            wait: |_, _| None,
            ..inert()
        });
        let mut c = cx(&r, true);
        send(&mut scr, &mut c, &[key(KeyCode::Enter)]);
        wait_for(&mut scr, |s| s.ipconf.confirm.is_some());
        draw(&mut scr, &Feeds::default(), 170, 48);
        send(&mut scr, &mut c, &[ch('y')]);
        wait_for(&mut scr, |s| !s.busy());
        let s = draw(&mut scr, &Feeds::default(), 170, 48);
        assert!(s.contains("No IP yet, wait and press r"), "{s}");
    }

    #[test]
    fn dialog_names_the_adapter_verbatim() {
        let r = runner();
        let mut scr = ip_screen(IpOps {
            find_adapter: |n| Ok(named(n)),
            ..inert()
        });
        scr.ipconf.form.form.fields[2] =
            crate::tui::widgets::Field::text("Adapter").with_value("Ethernet  2");
        let mut c = cx(&r, true);
        for k in [key(KeyCode::Enter), ch('R')] {
            send(&mut scr, &mut c, &[k]);
            wait_for(&mut scr, |s| s.ipconf.confirm.is_some());
            let lines: Vec<String> = scr.ipconf.confirm.as_ref().map_or(Vec::new(), |d| {
                d.lines.iter().map(ToString::to_string).collect()
            });
            assert!(
                lines.iter().any(|l| l.contains("'Ethernet  2'?")),
                "{lines:?}"
            );
            send(&mut scr, &mut c, &[key(KeyCode::Esc)]);
        }
    }

    static FLUSH_BLOCKED: AtomicUsize = AtomicUsize::new(0);
    static FLUSH_RELEASE: AtomicBool = AtomicBool::new(false);

    #[test]
    fn flush_waits_for_a_change() {
        let r = runner();
        let mut scr = ip_screen(IpOps {
            apply: |_, _| {
                let end = Instant::now() + Duration::from_secs(5);
                while !FLUSH_RELEASE.load(SeqCst) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(())
            },
            flush: || {
                FLUSH_BLOCKED.fetch_add(1, SeqCst);
                Ok(())
            },
            ..inert()
        });
        let mut c = cx(&r, true);
        send(&mut scr, &mut c, &[key(KeyCode::Enter)]);
        wait_for(&mut scr, |s| s.ipconf.confirm.is_some());
        draw(&mut scr, &Feeds::default(), 170, 48);
        send(&mut scr, &mut c, &[ch('y')]);
        assert!(scr.busy());
        let mut c = cx(&r, true);
        send(&mut scr, &mut c, &[ch('F')]);
        let n = c.notice.clone().expect("a notice");
        assert_eq!(n.level, None, "dim");
        assert!(n.text.contains("network change"), "{}", n.text);
        FLUSH_RELEASE.store(true, SeqCst);
        wait_for(&mut scr, |s| !s.busy());
        assert_eq!(FLUSH_BLOCKED.load(SeqCst), 0, "not flushed");
    }

    #[test]
    fn ipconfig_profiles_cycle() {
        let r = runner();
        let mut scr = ip_screen(inert());
        let mut c = cx(&r, true);
        assert_eq!(scr.ipconf.form.form.text(0), "dhcp");
        send(&mut scr, &mut c, &[ch('e')]);
        let mut seen = Vec::new();
        for _ in 0..3 {
            send(&mut scr, &mut c, &[key(KeyCode::Right)]);
            seen.push(scr.ipconf.form.form.text(0).to_string());
        }
        assert_eq!(seen, ["0", "1", "dhcp"]);
        send(&mut scr, &mut c, &[key(KeyCode::Left)]);
        assert_eq!(scr.ipconf.form.form.text(0), "1");
        assert_eq!(scr.pane(), NetPane::IpConfig, "←→ stay in the field");
        let s = draw(&mut scr, &Feeds::default(), 170, 48);
        assert!(s.contains("192.168.1.99/24"), "the profile is shown\n{s}");
        // A typed address keeps ←→ for the cursor.
        send(&mut scr, &mut c, &[key(KeyCode::Backspace)]);
        send(&mut scr, &mut c, &typed("10.0.0.5/8"));
        send(&mut scr, &mut c, &[key(KeyCode::Left)]);
        assert_eq!(scr.ipconf.form.form.text(0), "10.0.0.5/8");
        // Not editing, ←→ change the pane.
        send(&mut scr, &mut c, &[key(KeyCode::Esc), key(KeyCode::Right)]);
        assert_eq!(scr.pane(), NetPane::Info);
    }

    #[test]
    fn ports_field_validation() {
        let r = runner();
        let mut scr = NetworkScreen::default();
        scr.open(NetPane::Ports);
        let mut c = cx(&r, false);
        assert_eq!(scr.ports.form.form.text(1), "80");
        for bad in ["0", "70000"] {
            scr.ports.form.form.fields[0] =
                crate::tui::widgets::Field::text("Host").with_value("127.0.0.1");
            scr.ports.form.form.fields[1] =
                crate::tui::widgets::Field::int("Port", "", Some(1)).with_value(bad);
            send(&mut scr, &mut c, &[key(KeyCode::Enter)]);
            assert!(
                scr.ports.form.form.fields[1].error.is_some(),
                "{bad} is refused"
            );
            assert!(!scr.ports.running(), "{bad}: nothing runs");
        }
        let s = draw(&mut scr, &Feeds::default(), 170, 48);
        assert!(s.contains("at most 65535"), "{s}");
        // No host: the host field.
        // (The error put the keys in the field: Esc gives them back first.)
        assert!(scr.text_focus());
        send(&mut scr, &mut c, &[key(KeyCode::Esc)]);
        scr.ports.form.form.fields[0] = crate::tui::widgets::Field::text("Host");
        send(&mut scr, &mut c, &[ch('s')]);
        assert!(scr.ports.form.form.fields[0].error.is_some());
        assert!(!scr.ports.running());
    }

    #[test]
    fn ports_results_render() {
        use avlt_core::net::model::PortStatus;
        let mut scr = NetworkScreen::default();
        scr.open(NetPane::Ports);
        let ip = Ipv4Addr::new(192, 168, 1, 10);
        scr.ports.check.status = Status::Done((ip, 80, true));
        scr.ports.scan.status = Status::Done((
            ip,
            vec![
                PortStatus {
                    port: 22,
                    service: "SSH".into(),
                    open: false,
                },
                PortStatus {
                    port: 80,
                    service: "HTTP".into(),
                    open: true,
                },
            ],
        ));
        let s = draw(&mut scr, &Feeds::default(), 170, 48);
        assert!(s.contains("OPEN") && s.contains("192.168.1.10:80"), "{s}");
        assert!(s.contains("SSH") && s.contains("closed"), "{s}");
        scr.ports.check.status = Status::Done((ip, 81, false));
        let s = draw(&mut scr, &Feeds::default(), 100, 30);
        assert!(s.contains("CLOSED"), "{s}");
    }

    #[test]
    fn whois_result_rows() {
        use avlt_core::net::model::{VendorSource, WhoIsOn};
        let mut scr = NetworkScreen::default();
        scr.open(NetPane::WhoIsOn);
        let ip = Ipv4Addr::new(192, 168, 1, 20);
        scr.whois.task.status = Status::Done(WhoIsOn {
            ip,
            mac: Some("00-1D-C1-AA-BB-CC".into()),
            vendor: Some("Audinate".into()),
            vendor_source: Some(VendorSource::Oui),
        });
        let s = draw(&mut scr, &Feeds::default(), 170, 48);
        for want in ["192.168.1.20", "00-1D-C1-AA-BB-CC", "Audinate", "embedded"] {
            assert!(s.contains(want), "missing {want}\n{s}");
        }
        assert!(s.contains("Offline (embedded OUI only)"), "{s}");
        scr.whois.task.status = Status::Done(WhoIsOn {
            ip,
            mac: None,
            vendor: None,
            vendor_source: None,
        });
        let s = draw(&mut scr, &Feeds::default(), 100, 30);
        assert!(s.contains("No ARP response"), "{s}");
    }

    #[test]
    fn speedtest_missing_tool_message() {
        let missing = outcome(Err(Error::MissingTool {
            tool: "speedtest".into(),
            hint: "winget install Ookla.Speedtest.CLI".into(),
        }));
        assert!(matches!(missing, Ok(SpeedOutcome::Missing(_))));
        let mut scr = NetworkScreen::default();
        scr.open(NetPane::Speedtest);
        scr.speed.task.status = Status::Done(missing.unwrap());
        let s = draw(&mut scr, &Feeds::default(), 100, 30);
        assert!(s.contains("winget install Ookla.Speedtest.CLI"), "{s}");
        // Other errors stay errors.
        assert!(outcome(Err(Error::Other("x".into()))).is_err());
    }

    #[test]
    fn speedtest_result_in_mbps() {
        let v = serde_json::json!({
            "ping": { "latency": 12.5, "jitter": 1.2 },
            "download": { "bandwidth": 12_500_000 },
            "upload": { "bandwidth": 2_500_000 },
            "isp": "Movistar",
            "server": { "name": "Vodafone", "location": "Madrid" },
        });
        let mut scr = NetworkScreen::default();
        scr.open(NetPane::Speedtest);
        scr.speed.task.status = Status::Done(SpeedOutcome::Done(v));
        let s = draw(&mut scr, &Feeds::default(), 170, 48);
        for want in ["100.0 Mbps", "20.0 Mbps", "12.5 ms", "Vodafone", "Movistar"] {
            assert!(s.contains(want), "missing {want}\n{s}");
        }
    }

    static FLUSHED: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn flush_dns_no_confirm() {
        let r = runner();
        let mut scr = ip_screen(IpOps {
            flush: || {
                FLUSHED.fetch_add(1, SeqCst);
                Ok(())
            },
            ..inert()
        });
        let mut c = cx(&r, false);
        send(&mut scr, &mut c, &[ch('F')]);
        assert!(scr.ipconf.confirm.is_none(), "no dialog");
        let end = Instant::now() + Duration::from_secs(5);
        let mut notice = None;
        while notice.is_none() {
            assert!(Instant::now() < end, "timed out");
            notice = scr.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(FLUSHED.load(SeqCst), 1);
        assert!(notice.is_some_and(|n| n.text.contains("DNS cache cleared")));
    }

    #[test]
    fn form_panes_give_keys_back() {
        let mut a = app();
        app_key(&mut a, ch('2'));
        for pane in [NetPane::Ports, NetPane::WhoIsOn, NetPane::IpConfig] {
            a.network_mut().open(pane);
            assert!(!a.text_focus(), "{pane:?}");
            app_key(&mut a, ch('e'));
            assert!(a.text_focus(), "{pane:?}");
            assert!(app_key(&mut a, ch('q')).is_empty(), "q types");
            app_key(&mut a, key(KeyCode::Esc));
            assert!(!a.text_focus(), "{pane:?}");
        }
        // Leaving the tab closes the field.
        app_key(&mut a, ch('e'));
        a.network_mut().leave();
        assert!(!a.text_focus());
    }
}
