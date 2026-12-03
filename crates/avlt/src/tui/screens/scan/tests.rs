use std::net::Ipv4Addr;
use std::sync::Arc;
#[cfg(not(windows))]
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::symbols::Marker;

use super::state_tests::{alive, ip, resolved};
use super::*;
use crate::jobs::{NoWake, Runner};
use crate::tui::app::{Cx, Effect};
use crate::tui::feeds::Feeds;
use crate::tui::screens::sample;

fn runner() -> Runner {
    Runner::new(Arc::new(NoWake), "t").unwrap()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ch(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

/// Sends `keys` to the screen; returns the effects and the notice.
fn press(
    scr: &mut ScanScreen,
    state: &mut ScanState,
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
        scr.handle(k, state, &mut cx);
    }
    (cx.effects, cx.notice)
}

/// Draws the screen alone at `w`×`h`.
fn draw(scr: &mut ScanScreen, state: &mut ScanState, feeds: &Feeds, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| scr.render(f, f.area(), state, feeds, Marker::Braille))
        .unwrap();
    let buf = term.backend().buffer();
    let mut out = String::new();
    for y in 0..h {
        for x in 0..w {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

#[test]
fn scan_filter_and_sort() {
    let r = runner();
    let mut state = sample::scan_state();
    let mut scr = ScanScreen::default();
    press(
        &mut scr,
        &mut state,
        &r,
        &[ch('/'), ch('p'), ch('A'), ch('n'), ch('a')],
    );
    let vendors: Vec<&str> = scr
        .visible(&state)
        .iter()
        .map(|&i| state.rows[i].host.vendor.as_deref().unwrap())
        .collect();
    assert_eq!(vendors.len(), 4, "{vendors:?}");
    assert!(
        vendors.iter().all(|v| v.contains("Panasonic")),
        "{vendors:?}"
    );
    press(&mut scr, &mut state, &r, &[key(KeyCode::Esc)]);
    assert!(!scr.text_focus());
    assert_eq!(scr.visible(&state).len(), 17);
    // IP → name → vendor → latency.
    press(&mut scr, &mut state, &r, &[ch('o'), ch('o'), ch('o')]);
    assert_eq!(scr.sort, SortKey::Latency);
    let ms: Vec<f64> = scr
        .visible(&state)
        .iter()
        .map(|&i| state.rows[i].latency().unwrap())
        .collect();
    assert!(ms.windows(2).all(|w| w[0] <= w[1]), "{ms:?}");
    assert_eq!(ms.last(), Some(&64.0));
    press(&mut scr, &mut state, &r, &[ch('o')]);
    assert_eq!(scr.sort, SortKey::Ip);
}

#[test]
fn scan_selection_survives_shrink() {
    let r = runner();
    let mut state = sample::scan_state();
    let mut scr = ScanScreen::default();
    let down: Vec<KeyEvent> = vec![key(KeyCode::Down); 10];
    press(&mut scr, &mut state, &r, &down);
    assert_eq!(scr.list.selected(), Some(10));
    assert_eq!(scr.selected_ip(&state), Some(ip(60)), "cl5-foh");
    // MACs with "A:3": pj-left, pj-right and the iPhone; cl5-foh is filtered out.
    let mut keys = vec![ch('/')];
    keys.extend("a:3".chars().map(ch));
    press(&mut scr, &mut state, &r, &keys);
    let vis = scr.visible(&state);
    assert_eq!(vis.len(), 3);
    assert_eq!(scr.list.selected(), Some(2));
    assert_eq!(scr.selected_ip(&state), Some(ip(142)));
    assert_eq!(state.rows[vis[2]].host.ip, ip(142));
}

#[test]
fn scan_keys_in_filter_are_text() {
    let r = runner();
    let mut state = ScanState::fixed(Some((ip(0), 24)), Vec::new());
    let mut scr = ScanScreen::default();
    press(&mut scr, &mut state, &r, &[ch('/'), ch('s')]);
    assert!(scr.text_focus());
    assert_eq!(scr.filter.value(), "s");
    assert!(!state.running, "s typed, no scan");
    assert_eq!(state.generation, 0);
    // Enter keeps the filter and leaves the field; then `s` scans.
    press(&mut scr, &mut state, &r, &[key(KeyCode::Enter)]);
    assert!(!scr.text_focus());
    assert_eq!(scr.filter.value(), "s");
    press(&mut scr, &mut state, &r, &[ch('s')]);
    assert_eq!(state.generation, 1);
}

#[test]
fn scan_no_adapter_message() {
    let r = runner();
    let mut state = ScanState::default();
    let mut scr = ScanScreen::default();
    let s = draw(&mut scr, &mut state, &Feeds::default(), 170, 45);
    assert!(s.contains("No network adapter with IPv4"), "{s}");
    let (fx, notice) = press(&mut scr, &mut state, &r, &[ch('s')]);
    assert!(fx.is_empty());
    let n = notice.expect("a notice");
    assert_eq!(n.text, "No network adapter with IPv4");
    assert_eq!(n.level, Some(Level::Warn));
    assert!(!state.running);
}

#[test]
fn scan_press_s_before_first_scan() {
    let mut state = ScanState::fixed(Some((Ipv4Addr::new(192, 168, 1, 0), 24)), Vec::new());
    let mut scr = ScanScreen::default();
    let s = draw(&mut scr, &mut state, &Feeds::default(), 170, 45);
    assert!(s.contains("Press s to scan 192.168.1.0/24"), "{s}");
    state.apply(alive(5, 1));
    let s = draw(&mut scr, &mut state, &Feeds::default(), 170, 45);
    assert!(s.contains("192.168.1.5"), "{s}");
}

#[test]
fn scan_copy_and_open() {
    let r = runner();
    let mut state = sample::scan_state();
    let mut scr = ScanScreen::default();
    scr.select_ip(ip(71), &mut state);
    assert_eq!(scr.selected_ip(&state), Some(ip(71)));
    let (fx, _) = press(&mut scr, &mut state, &r, &[ch('c'), ch('w'), ch('C')]);
    assert_eq!(
        fx,
        [
            Effect::Copy("192.168.1.71".into()),
            Effect::OpenUrl("http://192.168.1.71".into()),
            Effect::Copy("00:1B:E9:66:12:71".into()),
        ]
    );
    // No MAC yet: a notice instead.
    state.apply(alive(200, 1));
    scr.select_ip(ip(200), &mut state);
    let (fx, notice) = press(&mut scr, &mut state, &r, &[ch('C')]);
    assert!(fx.is_empty());
    assert!(notice.unwrap().text.contains("192.168.1.200"));
}

#[test]
fn scan_rows_stream_and_selection_follows_host() {
    let r = runner();
    let mut state = ScanState::fixed(
        Some((ip(0), 24)),
        vec![
            alive(20, 1),
            alive(5, 1),
            resolved(20, "a", "AA", "X", 1),
            alive(3, 40),
        ],
    );
    let mut scr = ScanScreen::default();
    press(&mut scr, &mut state, &r, &[ch('s')]);
    super::state_tests::wait(&mut state);
    assert_eq!(state.rows.len(), 3);
    scr.select_ip(ip(20), &mut state);
    state.apply(alive(1, 1));
    press(&mut scr, &mut state, &r, &[]);
    scr.sync(&mut state);
    assert_eq!(
        scr.selected_ip(&state),
        Some(ip(20)),
        "same host after an insert"
    );
    assert_eq!(scr.list.selected(), Some(3));
}

#[test]
fn scan_range_edit() {
    let r = runner();
    let mut state = ScanState::fixed(Some((ip(0), 24)), Vec::new());
    let mut scr = ScanScreen::default();
    press(&mut scr, &mut state, &r, &[ch('R')]);
    assert!(scr.text_focus());
    assert_eq!(scr.range.value(), "192.168.1.0/24");
    let clear: Vec<KeyEvent> = vec![key(KeyCode::Backspace); 14];
    press(&mut scr, &mut state, &r, &clear);
    press(
        &mut scr,
        &mut state,
        &r,
        &"10.0.0".chars().map(ch).collect::<Vec<_>>(),
    );
    assert!(scr.range_error.is_none());
    press(&mut scr, &mut state, &r, &[ch('/'), ch('8')]);
    assert!(scr.range_error.is_some(), "/8 is too large");
    let (_, notice) = press(&mut scr, &mut state, &r, &[key(KeyCode::Enter)]);
    assert_eq!(notice.unwrap().level, Some(Level::Bad));
    assert!(scr.text_focus(), "stays open on an error");
    let s = draw(&mut scr, &mut state, &Feeds::default(), 170, 45);
    assert!(s.contains("10.0.0/8"), "{s}");
    press(
        &mut scr,
        &mut state,
        &r,
        &[key(KeyCode::Backspace), key(KeyCode::Backspace)],
    );
    press(&mut scr, &mut state, &r, &[key(KeyCode::Enter)]);
    assert!(!scr.text_focus());
    assert_eq!(state.target_text().as_deref(), Some("10.0.0.0/24"));
}

#[test]
fn scan_narrow_layout() {
    let mut state = sample::scan_state();
    let mut scr = ScanScreen::default();
    scr.select_ip(ip(71), &mut state);
    let s = draw(&mut scr, &mut state, &sample::feeds(), 120, 27);
    let lines: Vec<&str> = s.lines().collect();
    let table = lines.iter().position(|l| l.contains("HOSTS")).unwrap();
    let detail = lines
        .iter()
        .position(|l| l.contains("╭ 192.168.1.71 "))
        .unwrap_or_else(|| panic!("no detail title in\n{s}"));
    assert!(detail > table, "detail below the table\n{s}");
    assert!(!lines[table].contains("192.168.1.71"), "not beside it\n{s}");
    assert!(s.contains("ptz-stage-r"), "{s}");
    // Wide: beside the table.
    let s = draw(&mut scr, &mut state, &sample::feeds(), 170, 45);
    let row = s.lines().find(|l| l.contains("HOSTS")).unwrap();
    assert!(row.contains("192.168.1.71"), "{s}");
}

#[test]
fn scan_renders_at_all_sizes() {
    let mut state = sample::scan_state();
    let mut scr = ScanScreen::default();
    scr.select_ip(ip(71), &mut state);
    if let Some(row) = state.row_mut(ip(71)) {
        let mut t = crate::tui::feeds::PingTrack::new("192.168.1.71".into());
        for v in [Some(38.0), None, Some(40.0)] {
            t.record(v);
        }
        row.ping = Some(t);
        row.ping_live = true;
    }
    for (w, h) in [(1, 1), (20, 5), (100, 27), (139, 37), (170, 45), (240, 70)] {
        draw(&mut scr, &mut state, &sample::feeds(), w, h);
    }
    let s = draw(&mut scr, &mut state, &sample::feeds(), 170, 45);
    assert!(s.contains("PING LAST 60 s"), "{s}");
    assert!(s.contains("loss 33 %"), "{s}");
}

/// Polls until the selected host's ping got a reply or a timeout (3 s at most).
#[cfg(not(windows))]
fn wait_ping(scr: &mut ScanScreen, state: &mut ScanState, at: Ipv4Addr) {
    let end = Instant::now() + Duration::from_secs(3);
    let sent = |s: &ScanState| {
        s.row(at)
            .and_then(|r| r.ping.as_ref())
            .map_or(0, |p| p.sent)
    };
    let before = sent(state);
    while sent(state) == before && Instant::now() < end {
        scr.poll(state);
        std::thread::sleep(Duration::from_millis(10));
    }
}

// Linux has no ICMP: every ping times out, shown as a red "—".
#[cfg(not(windows))]
#[test]
fn scan_ping_starts_after_settle_and_stops_on_move() {
    let r = runner();
    let mut state = sample::scan_state();
    let mut scr = ScanScreen::default();
    scr.select_ip(ip(71), &mut state);
    let t0 = Instant::now();
    scr.on_tick(t0, &mut state, &r);
    assert!(!scr.pinging(), "not before the selection settles");
    scr.on_tick(
        t0 + PING_SETTLE + Duration::from_millis(100),
        &mut state,
        &r,
    );
    assert!(scr.pinging(), "starts by itself");
    wait_ping(&mut scr, &mut state, ip(71));
    let row = state.row(ip(71)).unwrap();
    assert!(row.ping_live);
    assert_eq!(row.latency(), None, "a timeout");
    let s = draw(&mut scr, &mut state, &sample::feeds(), 170, 45);
    assert!(s.contains("pause ping") && s.contains("—"), "{s}");
    // Moving stops it; the old row shows the scan's latency again.
    press(&mut scr, &mut state, &r, &[key(KeyCode::Down)]);
    assert!(!scr.pinging(), "moving stops the ping");
    let old = state.row(ip(71)).unwrap();
    assert!(!old.ping_live && old.ping.is_some());
    assert_eq!(old.latency(), Some(38.0), "no stale latency");
    // Scrolling on: nothing starts until the new selection settles.
    scr.on_tick(Instant::now(), &mut state, &r);
    assert!(!scr.pinging());
    scr.on_tick(Instant::now() + PING_SETTLE, &mut state, &r);
    assert!(scr.pinging());
    assert_eq!(scr.selected_ip(&state), Some(ip(80)));
}

#[cfg(not(windows))]
#[test]
fn scan_p_pauses_and_resumes() {
    let r = runner();
    let mut state = sample::scan_state();
    let mut scr = ScanScreen::default();
    scr.select_ip(ip(71), &mut state);
    scr.on_tick(Instant::now() + PING_SETTLE, &mut state, &r);
    wait_ping(&mut scr, &mut state, ip(71));
    press(&mut scr, &mut state, &r, &[ch('p')]);
    assert!(!scr.pinging() && scr.paused());
    let row = state.row(ip(71)).unwrap();
    assert_eq!(row.latency(), Some(38.0), "paused: the scan's latency");
    let sent = row.ping.as_ref().unwrap().sent;
    let s = draw(&mut scr, &mut state, &sample::feeds(), 170, 45);
    assert!(s.contains("PING LAST 60 s  paused"), "{s}");
    assert!(s.contains("resume ping"), "{s}");
    // Ticks do not restart a paused ping.
    scr.on_tick(Instant::now() + PING_SETTLE * 4, &mut state, &r);
    assert!(!scr.pinging());
    // `p` resumes at once and keeps the graph.
    press(&mut scr, &mut state, &r, &[ch('p')]);
    assert!(scr.pinging() && !scr.paused());
    wait_ping(&mut scr, &mut state, ip(71));
    assert!(state.row(ip(71)).unwrap().ping.as_ref().unwrap().sent > sent);
}

#[cfg(not(windows))]
#[test]
fn scan_leave_and_no_target_scan_keep_or_stop_ping() {
    let r = runner();
    let mut state = sample::scan_state();
    let mut scr = ScanScreen::default();
    scr.select_ip(ip(71), &mut state);
    scr.on_tick(Instant::now() + PING_SETTLE, &mut state, &r);
    assert!(scr.pinging());
    // `s` with no target: a notice, and the ping keeps running.
    state.target = None;
    let (_, notice) = press(&mut scr, &mut state, &r, &[ch('s')]);
    assert!(notice.is_some());
    assert!(scr.pinging(), "s without a target leaves the ping alone");
    // Leaving the tab stops it; back on the tab it starts again after settling.
    scr.leave(&mut state);
    assert!(!scr.pinging());
    assert!(!state.row(ip(71)).unwrap().ping_live);
    scr.on_tick(Instant::now() + PING_SETTLE, &mut state, &r);
    assert!(scr.pinging());
}

// Port scan of this machine (nothing listens on the common ports in CI, or some do:
// either way the job finishes and fills `ports`).
#[cfg(not(windows))]
#[test]
fn scan_ports_of_localhost() {
    let r = runner();
    let mut state = ScanState::default();
    state.apply(alive(1, 1));
    let local = Ipv4Addr::LOCALHOST;
    state.apply(avlt_platform::net::ScanEvent::Alive {
        ip: local,
        latency_ms: 0,
    });
    let mut scr = ScanScreen::default();
    scr.select_ip(local, &mut state);
    press(&mut scr, &mut state, &r, &[ch('t')]);
    assert!(scr.scanning_ports() && scr.busy());
    // `s` with no target leaves the port scan running.
    press(&mut scr, &mut state, &r, &[ch('s')]);
    assert!(scr.scanning_ports());
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while scr.scanning_ports() && std::time::Instant::now() < end {
        scr.poll(&mut state);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(state.row(local).unwrap().ports.is_some());
    assert!(!scr.busy());
}
