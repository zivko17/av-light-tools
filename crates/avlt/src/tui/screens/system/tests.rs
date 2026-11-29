use std::sync::Arc;
#[cfg(not(windows))]
use std::time::{Duration, Instant};

use avlt_core::sys::format::Level;
use avlt_core::sys::model::{CleanupAnalysis, CleanupTargetSize, ProcessInfo, RecycleBinInfo};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::symbols::Marker;

use super::*;
use crate::jobs::{NoWake, Runner, Status};
use crate::tui::app::{Cx, Effect, Notice};
use crate::tui::feeds::{Feeds, Slot, UNSUPPORTED};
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

/// Sends `keys` to the screen; returns the effects and the last notice.
fn press_as(
    scr: &mut SystemScreen,
    feeds: &Feeds,
    runner: &Runner,
    admin: bool,
    keys: &[KeyEvent],
) -> (Vec<Effect>, Option<Notice>) {
    let mut cx = Cx {
        runner,
        admin,
        effects: Vec::new(),
        notice: None,
    };
    for &k in keys {
        scr.handle(k, feeds, &mut cx);
    }
    (cx.effects, cx.notice)
}

fn press(
    scr: &mut SystemScreen,
    feeds: &Feeds,
    runner: &Runner,
    keys: &[KeyEvent],
) -> (Vec<Effect>, Option<Notice>) {
    press_as(scr, feeds, runner, false, keys)
}

/// Draws the screen alone at `w`×`h`.
fn draw(scr: &mut SystemScreen, feeds: &Feeds, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| scr.render(f, f.area(), feeds, Marker::Braille))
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

fn proc(name: &str, pid: u32, cpu_pct: f64, critical: bool) -> ProcessInfo {
    ProcessInfo {
        name: name.into(),
        pid,
        memory_bytes: 1_240_000_000,
        cpu_pct,
        critical,
    }
}

/// Replaces the top sample's processes.
fn set_procs(feeds: &mut Feeds, edit: impl FnOnce(&mut Vec<ProcessInfo>)) {
    if let Slot::Ready(top) = &mut feeds.top {
        edit(&mut top.processes);
    }
}

/// The sample screen: mockup feeds and extras.
fn sample_screen() -> (SystemScreen, Feeds) {
    let scr = SystemScreen {
        extras: sample::system_extras(),
        ..SystemScreen::default()
    };
    (scr, sample::feeds())
}

fn down(n: usize) -> Vec<KeyEvent> {
    vec![key(KeyCode::Down); n]
}

#[test]
fn protected_never_confirms() {
    assert_eq!(
        kill_request(&proc("csrss.exe", 700, 0.1, false)),
        KillRequest::Protected
    );
    // Whatever the name, `critical` wins.
    assert_eq!(
        kill_request(&proc("MyService", 4321, 1.0, true)),
        KillRequest::Protected
    );
    // By PID (System) and kernel names.
    assert_eq!(
        kill_request(&proc("anything", 4, 0.0, false)),
        KillRequest::Protected
    );
    assert_eq!(
        kill_request(&proc("Registry", 120, 0.0, false)),
        KillRequest::Protected
    );
    assert_eq!(
        kill_request(&proc("chrome.exe", 10988, 2.9, false)),
        KillRequest::Confirm {
            pid: 10988,
            name: "chrome.exe".into(),
            memory_bytes: 1_240_000_000,
        }
    );
}

#[test]
fn kill_key_on_protected_shows_notice() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    // By CPU: Arena, StudioMonitor, obs64, MsMpEng, dwm.
    press(&mut scr, &feeds, &r, &down(4));
    assert_eq!(scr.selected_pid(), Some(1220));
    draw(&mut scr, &feeds, 170, 48);
    let (fx, notice) = press(&mut scr, &feeds, &r, &[ch('k')]);
    assert!(fx.is_empty());
    assert_eq!(
        notice,
        Some(Notice {
            text: PROTECTED.into(),
            level: Some(Level::Warn),
        })
    );
    assert_eq!(scr.pending_kill(), None);
    assert!(!draw(&mut scr, &feeds, 170, 48).contains("Close process?"));
}

#[test]
fn selection_follows_pid() {
    let r = runner();
    let (mut scr, mut feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &down(5));
    assert_eq!(scr.selected_pid(), Some(10988));
    assert_eq!(scr.selected_row(), Some(5));
    // A new sample: chrome is now third by CPU.
    set_procs(&mut feeds, |p| {
        if let Some(c) = p.iter_mut().find(|p| p.pid == 10988) {
            c.cpu_pct = 5.5;
        }
    });
    draw(&mut scr, &feeds, 170, 48);
    assert_eq!(scr.selected_row(), Some(2));
    assert_eq!(scr.selected_pid(), Some(10988));
}

#[test]
fn selection_when_pid_vanishes() {
    let r = runner();
    let (mut scr, mut feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &down(5));
    draw(&mut scr, &feeds, 170, 48);
    set_procs(&mut feeds, |p| p.retain(|p| p.pid != 10988));
    let s = draw(&mut scr, &feeds, 170, 48);
    // Same row: now DVS, the next by CPU; that is what is highlighted.
    assert_eq!(scr.selected_row(), Some(5));
    assert_eq!(scr.selected_pid(), Some(3380));
    assert!(
        s.lines().any(|l| l.contains("▌") && l.contains("DVS")),
        "{s}"
    );
    press(&mut scr, &feeds, &r, &[ch('k')]);
    assert_eq!(scr.pending_kill(), Some(3380));
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(
        s.contains("Close process?") && s.contains("PID 3380"),
        "{s}"
    );

    // The last row vanishing: the selection is the new last row.
    let (mut scr, mut feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &[key(KeyCode::End)]);
    let last = scr.selected_pid().unwrap();
    set_procs(&mut feeds, |p| p.retain(|p| p.pid != last));
    draw(&mut scr, &feeds, 170, 48);
    assert_eq!(scr.selected_row(), Some(sample::PROCESSES.len() - 2));
}

#[test]
fn k_waits_for_the_selection_on_screen() {
    let r = runner();
    let (mut scr, mut feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &down(5));
    draw(&mut scr, &feeds, 170, 48);
    // chrome vanishes and `k` comes before the next frame: DVS was never shown selected.
    set_procs(&mut feeds, |p| p.retain(|p| p.pid != 10988));
    let (_, notice) = press(&mut scr, &feeds, &r, &[ch('k')]);
    assert_eq!(scr.pending_kill(), None);
    assert!(notice.unwrap().text.contains("press k again"));
    draw(&mut scr, &feeds, 170, 48);
    press(&mut scr, &feeds, &r, &[ch('k')]);
    assert_eq!(scr.pending_kill(), Some(3380));
}

#[test]
fn confirmed_kill_of_a_gone_process_does_nothing() {
    let r = runner();
    let (mut scr, mut feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &down(5));
    draw(&mut scr, &feeds, 170, 48);
    press(&mut scr, &feeds, &r, &[ch('k')]);
    assert_eq!(scr.pending_kill(), Some(10988));
    // Cancel is the default.
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    assert_eq!(scr.pending_kill(), None);
    assert!(!scr.busy());
    press(&mut scr, &feeds, &r, &[ch('k')]);
    // chrome exits while the dialog is open: the confirm targets nobody else.
    set_procs(&mut feeds, |p| p.retain(|p| p.pid != 10988));
    draw(&mut scr, &feeds, 170, 48);
    let (_, notice) = press(&mut scr, &feeds, &r, &[ch('y')]);
    assert!(!scr.busy(), "no kill job");
    let n = notice.unwrap();
    assert!(
        n.text.contains("already gone") && n.text.contains("10988"),
        "{n:?}"
    );
    // The same PID now under another name: also gone.
    let (mut scr, mut feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &down(5));
    draw(&mut scr, &feeds, 170, 48);
    press(&mut scr, &feeds, &r, &[ch('k')]);
    set_procs(&mut feeds, |p| {
        if let Some(c) = p.iter_mut().find(|p| p.pid == 10988) {
            c.name = "notepad".into();
        }
    });
    draw(&mut scr, &feeds, 170, 48);
    let (_, notice) = press(&mut scr, &feeds, &r, &[ch('y')]);
    assert!(!scr.busy());
    assert!(notice.unwrap().text.contains("already gone"));
}

// Starts the kill job: Linux has no `find_processes`, so it ends as unsupported.
#[cfg(not(windows))]
#[test]
fn confirmed_kill_runs_and_reports() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &down(5));
    draw(&mut scr, &feeds, 170, 48);
    press(&mut scr, &feeds, &r, &[ch('k')]);
    draw(&mut scr, &feeds, 170, 48);
    press(&mut scr, &feeds, &r, &[ch('y')]);
    assert!(scr.busy());
    let notice = wait_notice(&mut scr);
    assert!(notice.text.contains(UNSUPPORTED), "{notice:?}");
    assert_eq!(notice.level, Some(Level::Bad));
    assert!(!scr.busy());
}

/// Polls until the screen posts a notice (Linux platform calls fail at once).
#[cfg(not(windows))]
fn wait_notice(scr: &mut SystemScreen) -> Notice {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(n) = scr.poll() {
            return n;
        }
        assert!(Instant::now() < end, "no notice");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn own_process_is_not_offered() {
    let r = runner();
    let mut feeds = sample::feeds();
    let me = std::process::id();
    set_procs(&mut feeds, |p| {
        *p = vec![proc("avlt", me, 50.0, false)];
    });
    let mut scr = SystemScreen::default();
    draw(&mut scr, &feeds, 170, 48);
    let (_, notice) = press(&mut scr, &feeds, &r, &[ch('k')]);
    assert_eq!(scr.pending_kill(), None);
    assert!(notice.unwrap().text.contains("avlt itself"));
}

#[test]
fn k_in_filter_is_text() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &[ch('/'), ch('k')]);
    assert!(scr.text_focus());
    assert_eq!(scr.filter.value(), "k");
    assert_eq!(scr.pending_kill(), None);
    // "k" matches no sample process name... except those with a k in them.
    let names: Vec<String> = scr
        .visible(&feeds)
        .iter()
        .map(|&i| feeds.top.ready().unwrap().processes[i].name.to_lowercase())
        .collect();
    assert!(names.iter().all(|n| n.contains('k')), "{names:?}");
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    assert!(!scr.text_focus());
    press(&mut scr, &feeds, &r, &[key(KeyCode::Esc)]);
    assert_eq!(scr.filter.value(), "");
}

#[test]
fn filter_and_sort() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    let procs = &feeds.top.ready().unwrap().processes;
    let first = |scr: &SystemScreen| procs[scr.visible(&feeds)[0]].name.clone();
    assert_eq!(first(&scr), "Arena");
    press(&mut scr, &feeds, &r, &[ch('o')]);
    assert_eq!(scr.sort, ProcSort::Memory);
    let v = scr.visible(&feeds);
    assert_eq!(procs[v[1]].name, "chrome");
    press(&mut scr, &feeds, &r, &[ch('o')]);
    assert_eq!(scr.sort, ProcSort::Name);
    let v = scr.visible(&feeds);
    assert_eq!([&procs[v[0]].name, &procs[v[1]].name], ["Arena", "audiodg"]);
    press(&mut scr, &feeds, &r, &[ch('o')]);
    assert_eq!(scr.sort, ProcSort::Cpu);
    // By PID too.
    press(
        &mut scr,
        &feeds,
        &r,
        &[ch('/'), ch('1'), ch('0'), ch('9'), ch('8')],
    );
    let v = scr.visible(&feeds);
    assert_eq!(v.len(), 1);
    assert_eq!(scr.selected_pid(), Some(10988));
}

#[test]
fn renders_without_per_core() {
    let (mut scr, mut feeds) = sample_screen();
    if let Slot::Ready(t) = &mut feeds.telemetry {
        t.cpu_per_core.clear();
    }
    for (w, h) in [(170, 48), (100, 30)] {
        let s = draw(&mut scr, &feeds, w, h);
        assert!(
            s.lines().any(|l| l.contains("Total") && l.contains("42%")),
            "{s}"
        );
        assert!(!s.contains(" 15 "), "{s}");
    }
}

#[test]
fn renders_sample() {
    let (mut scr, feeds) = sample_screen();
    let s = draw(&mut scr, &feeds, 170, 48);
    for want in [
        "CPU · Intel Core i9-13900K · 24 cores",
        "MEMORY & GPU",
        "18.4 / 32 GB",
        "RTX 4080",
        "Uptime",
        "DISKS & USB",
        "56 GB free",
        "Focusrite Scarlett 2i2",
        "PROCESSES",
        "32 processes · sorted by CPU ▼",
        "10988",
        "◆",
        "100%",
    ] {
        assert!(s.contains(want), "missing {want:?}\n{s}");
    }
    assert!(!s.contains("USB Root Hub"), "hubs are left out\n{s}");
    // Protected rows: the diamond on svchost's line.
    assert!(
        s.lines().any(|l| l.contains("◆") && l.contains("svchost")),
        "{s}"
    );
    let s = draw(&mut scr, &feeds, 100, 30);
    for want in ["PROCESSES", "MEMORY & GPU", "DISKS & USB", "Arena"] {
        assert!(s.contains(want), "missing {want:?}\n{s}");
    }
}

#[test]
fn renders_failed() {
    let mut feeds = sample::failed_feeds(UNSUPPORTED);
    feeds.cpu_hist = crate::tui::widgets::History::new(10);
    let mut scr = SystemScreen {
        extras: Extras::failed(UNSUPPORTED),
        ..SystemScreen::default()
    };
    for (w, h) in [(100, 30), (170, 48)] {
        let s = draw(&mut scr, &feeds, w, h);
        for t in ["CPU", "MEMORY & GPU", "DISKS & USB", "PROCESSES"] {
            assert!(s.contains(t), "{t} missing at {w}×{h}\n{s}");
        }
        assert!(s.matches(UNSUPPORTED).count() >= 4, "{w}×{h}\n{s}");
    }
}

#[test]
fn renders_loading_and_tiny() {
    let mut scr = SystemScreen::default();
    let feeds = Feeds::default();
    for (w, h) in [(100, 30), (170, 48), (20, 5), (1, 1)] {
        draw(&mut scr, &feeds, w, h);
    }
    let (mut scr, feeds) = sample_screen();
    for (w, h) in [(20, 5), (60, 12), (240, 70)] {
        draw(&mut scr, &feeds, w, h);
    }
}

fn analysis() -> CleanupAnalysis {
    CleanupAnalysis {
        targets: vec![CleanupTargetSize {
            name: "User Temp".into(),
            path: "C:\\Users\\x\\AppData\\Local\\Temp".into(),
            size_bytes: 734_003_200,
            files: 1200,
        }],
        recycle_bin: RecycleBinInfo {
            bytes: 104_857_600,
            items: 3,
        },
    }
}

#[test]
fn cleanup_asks_after_the_analysis() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    scr.overlay = Some(Overlay::Cleanup);
    scr.analysis.status = Status::Done(analysis());
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("User Temp") && s.contains("700 MB"), "{s}");
    assert!(
        s.contains("Recycle Bin") && s.contains("Up to 800 MB"),
        "{s}"
    );
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("Clean up?"), "{s}");
    // Cancel is the default: nothing runs.
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    assert!(!scr.busy());
    assert!(!draw(&mut scr, &feeds, 170, 48).contains("Clean up?"));
    // Esc closes the overlay.
    press(&mut scr, &feeds, &r, &[key(KeyCode::Esc)]);
    assert!(scr.overlay.is_none());
    assert!(!scr.text_focus());
}

// Runs the (read-only) analysis: unsupported on Linux, and then nothing to confirm.
#[cfg(not(windows))]
#[test]
fn cleanup_analysis_unsupported() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &[ch('x')]);
    assert!(scr.overlay.is_some());
    assert!(scr.text_focus(), "the overlay takes the keys");
    let end = Instant::now() + Duration::from_secs(5);
    while scr.analysis.is_running() && Instant::now() < end {
        scr.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    let s = draw(&mut scr, &feeds, 100, 30);
    assert!(s.contains("CLEANUP") && s.contains(UNSUPPORTED), "{s}");
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    assert!(!draw(&mut scr, &feeds, 100, 30).contains("Clean up?"));
}

#[test]
fn restart_service_needs_admin() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &[ch('a')]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(
        s.contains("AUDIO SERVICES") && s.contains("Audiosrv"),
        "{s}"
    );
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("Relaunch as administrator"), "{s}");
    let (fx, _) = press(&mut scr, &feeds, &r, &[ch('y')]);
    assert_eq!(fx, vec![Effect::RelaunchAdmin]);
    assert!(!scr.busy());
    // As administrator: "Restart …?", Cancel by default.
    let (mut scr, feeds) = sample_screen();
    press_as(
        &mut scr,
        &feeds,
        &r,
        true,
        &[ch('a'), key(KeyCode::Down), key(KeyCode::Enter)],
    );
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("Restart Audio Endpoint Builder?"), "{s}");
    assert!(s.contains("Service AudioEndpointBuilder"), "{s}");
    assert!(s.contains("Audio stops for a moment."), "{s}");
    let (fx, _) = press_as(&mut scr, &feeds, &r, true, &[key(KeyCode::Enter)]);
    assert!(fx.is_empty());
    assert!(!scr.busy());
}

#[test]
fn restart_dialog_names_the_service_and_warns_for_dante() {
    let r = runner();
    let (mut scr, mut feeds) = sample_screen();
    press_as(&mut scr, &feeds, &r, true, &[ch('a'), key(KeyCode::End)]);
    draw(&mut scr, &feeds, 170, 48);
    press_as(&mut scr, &feeds, &r, true, &[key(KeyCode::Enter)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("Restart Dante Virtual Soundcard?"), "{s}");
    assert!(s.contains("Dante network audio drops"), "{s}");
    assert!(
        s.contains("Dante Virtual Soundcard may lose clocking"),
        "{s}"
    );
    assert!(!s.contains("Audio stops for a moment."), "{s}");
    press_as(&mut scr, &feeds, &r, true, &[key(KeyCode::Esc)]);

    // The list is read again with another order: Enter still means the service that
    // was selected, found by name.
    press_as(
        &mut scr,
        &feeds,
        &r,
        true,
        &[key(KeyCode::Home), key(KeyCode::Down)],
    );
    if let Slot::Ready(list) = &mut feeds.audio_services {
        list.reverse();
    }
    press_as(&mut scr, &feeds, &r, true, &[key(KeyCode::Enter)]);
    assert_eq!(
        scr.confirm.as_ref().map(|c| c.action.clone()),
        Some(SysAction::RestartService("AudioEndpointBuilder".into()))
    );
}

#[test]
fn k_needs_the_process_drawn_selected() {
    let r = runner();
    // No sample yet, a frame, then the first sample arrives together with `k`: row 0
    // was never shown highlighted.
    let mut feeds = Feeds::default();
    let mut scr = SystemScreen::default();
    draw(&mut scr, &feeds, 170, 48);
    feeds.top = sample::feeds().top;
    let (_, notice) = press(&mut scr, &feeds, &r, &[ch('k')]);
    assert_eq!(scr.pending_kill(), None);
    assert!(notice.unwrap().text.contains("press k again"));
    // A failed sample in between, then a recovered one with the key: same.
    draw(&mut scr, &feeds, 170, 48);
    feeds.top = Slot::Failed(UNSUPPORTED.into());
    draw(&mut scr, &feeds, 170, 48);
    feeds.top = sample::feeds().top;
    press(&mut scr, &feeds, &r, &[ch('k')]);
    assert_eq!(scr.pending_kill(), None);
    // Once drawn, it works.
    draw(&mut scr, &feeds, 170, 48);
    press(&mut scr, &feeds, &r, &[ch('k')]);
    assert_eq!(scr.pending_kill(), Some(8412));
}

#[test]
fn selection_survives_missing_samples_and_empty_filter() {
    let r = runner();
    let (mut scr, mut feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &down(5));
    draw(&mut scr, &feeds, 170, 48);
    assert_eq!(scr.selected_pid(), Some(10988));
    for slot in [Slot::Loading, Slot::Failed(UNSUPPORTED.into())] {
        let good = std::mem::replace(&mut feeds.top, slot);
        draw(&mut scr, &feeds, 170, 48);
        // Keys on an empty table move nothing.
        press(
            &mut scr,
            &feeds,
            &r,
            &[key(KeyCode::Down), key(KeyCode::Home)],
        );
        feeds.top = good;
        draw(&mut scr, &feeds, 170, 48);
        assert_eq!(scr.selected_pid(), Some(10988));
        assert_eq!(scr.selected_row(), Some(5));
    }
    // A filter matching nothing, then cleared: chrome again.
    let mut keys = vec![ch('/')];
    keys.extend("zzz".chars().map(ch));
    keys.push(key(KeyCode::Enter));
    press(&mut scr, &feeds, &r, &keys);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("No processes match the filter"), "{s}");
    let (_, notice) = press(&mut scr, &feeds, &r, &[ch('k')]);
    assert_eq!(scr.pending_kill(), None, "hidden by the filter");
    assert!(notice.is_some());
    press(&mut scr, &feeds, &r, &[key(KeyCode::Esc)]);
    draw(&mut scr, &feeds, 170, 48);
    assert_eq!(scr.selected_pid(), Some(10988));
}

#[test]
fn k_then_y_before_a_frame_does_not_close() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &down(5));
    draw(&mut scr, &feeds, 170, 48);
    // Both keys in one batch: the dialog opens but was never drawn, so `y` is ignored.
    press(&mut scr, &feeds, &r, &[ch('k'), ch('y')]);
    assert_eq!(scr.pending_kill(), Some(10988));
    assert!(!scr.busy());
    // Ctrl+Y / Alt+Y never confirm.
    draw(&mut scr, &feeds, 170, 48);
    for m in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
        press(
            &mut scr,
            &feeds,
            &r,
            &[KeyEvent::new(KeyCode::Char('y'), m)],
        );
    }
    assert_eq!(scr.pending_kill(), Some(10988));
    assert!(!scr.busy());
}

#[test]
fn display_mode_steps() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &[ch('m')]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(
        s.contains("DISPLAY MODE") && s.contains("Barco E2 Input"),
        "{s}"
    );
    // Display 1, then 2560×1440, then its only rate.
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("1920×1080"), "{s}");
    press(
        &mut scr,
        &feeds,
        &r,
        &[key(KeyCode::Down), key(KeyCode::Enter)],
    );
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("60 Hz"), "{s}");
    // Esc goes back a step, Enter forward again.
    press(
        &mut scr,
        &feeds,
        &r,
        &[key(KeyCode::Esc), key(KeyCode::Enter)],
    );
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("Change display mode?"), "{s}");
    assert!(s.contains("2560×1440 @ 60 Hz"), "{s}");
    assert_eq!(
        scr.confirm.as_ref().map(|c| c.action.clone()),
        Some(SysAction::SetMode {
            device_name: r"\\.\DISPLAY1".into(),
            label: "Display 1 · DELL U2723QE".into(),
            mode: avlt_core::sys::model::DisplayMode {
                width: 2560,
                height: 1440,
                refresh_hz: 60,
            },
        })
    );
    press(&mut scr, &feeds, &r, &[key(KeyCode::Esc)]);
    assert!(scr.confirm.is_none());
    assert!(!scr.busy());
}

#[test]
fn report_lines_of_values() {
    let extras = sample::system_extras();
    let info = serde_json::to_value(extras.info.ready().unwrap()).unwrap();
    let lines = report_lines(&info);
    assert!(lines.contains(&ReportLine::Pair("Hostname".into(), "FOH-RIG-01".into())));
    assert!(lines.contains(&ReportLine::Heading("OS".into())));
    assert!(lines.contains(&ReportLine::Pair("Uptime".into(), "3d 4h 12m".into())));
    assert!(lines.contains(&ReportLine::Pair("Total".into(), "32.0 GB".into())));
    assert!(
        lines
            .iter()
            .any(|l| matches!(l, ReportLine::Table { header, rows }
            if header[0] == "NAME" && rows[0][0] == "NVIDIA GeForce RTX 4080")),
        "{lines:#?}"
    );
    assert_eq!(
        report_lines(&serde_json::Value::Null),
        vec![ReportLine::Note("Nothing to report".into())]
    );
}

// Runs a report: unsupported on Linux.
#[cfg(not(windows))]
#[test]
fn reports_overlay_runs_a_report() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &[ch('i')]);
    let s = draw(&mut scr, &feeds, 100, 30);
    for want in ["REPORTS", "System info", "USB devices", "Startup programs"] {
        assert!(s.contains(want), "missing {want}\n{s}");
    }
    press(
        &mut scr,
        &feeds,
        &r,
        &[key(KeyCode::Down), key(KeyCode::Enter)],
    );
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        scr.poll();
        let s = draw(&mut scr, &feeds, 100, 30);
        if s.contains(UNSUPPORTED) {
            break;
        }
        assert!(Instant::now() < end, "{s}");
        std::thread::sleep(Duration::from_millis(5));
    }
    press(&mut scr, &feeds, &r, &[key(KeyCode::Esc)]);
    assert!(scr.overlay.is_none());
}

#[test]
fn mouse_selects_rows() {
    let (mut scr, feeds) = sample_screen();
    let s = draw(&mut scr, &feeds, 170, 48);
    let (y, line) = s
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("Avenue"))
        .unwrap();
    let x = line[..line.find("Avenue").unwrap()].chars().count();
    let ev = |kind, x: usize, y: usize| MouseEvent {
        kind,
        column: u16::try_from(x).unwrap(),
        row: u16::try_from(y).unwrap(),
        modifiers: KeyModifiers::NONE,
    };
    let r = runner();
    let mut cx = Cx {
        runner: &r,
        admin: false,
        effects: Vec::new(),
        notice: None,
    };
    scr.on_mouse(
        ev(MouseEventKind::Down(MouseButton::Left), x, y),
        &feeds,
        &mut cx,
    );
    assert_eq!(scr.selected_pid(), Some(7720));
    scr.on_mouse(ev(MouseEventKind::ScrollDown, x, y), &feeds, &mut cx);
    assert_eq!(scr.selected_row(), Some(10));
    // A click on the confirm's Cancel closes it (Teams: row 10 is explorer, protected).
    press(&mut scr, &feeds, &r, &[key(KeyCode::Up)]);
    draw(&mut scr, &feeds, 170, 48);
    press(&mut scr, &feeds, &r, &[ch('k')]);
    assert_eq!(scr.pending_kill(), Some(11004));
    let s = draw(&mut scr, &feeds, 170, 48);
    let (y, line) = s
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("Cancel"))
        .unwrap();
    let x = line[..line.find("Cancel").unwrap()].chars().count();
    scr.on_mouse(
        ev(MouseEventKind::Down(MouseButton::Left), x, y),
        &feeds,
        &mut cx,
    );
    assert_eq!(scr.pending_kill(), None);
    assert!(cx.effects.is_empty() && !scr.busy());
}

/// Where `text` is drawn: (column, row).
fn at_text(s: &str, text: &str) -> (u16, u16) {
    let (y, line) = s
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(text))
        .unwrap_or_else(|| panic!("no {text:?} in\n{s}"));
    let x = line[..line.find(text).unwrap()].chars().count();
    (u16::try_from(x).unwrap(), u16::try_from(y).unwrap())
}

fn mouse_at(kind: MouseEventKind, (column, row): (u16, u16)) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

#[test]
fn services_click_and_wheel_pick_the_service() {
    let r = runner();
    let mut cx = Cx {
        runner: &r,
        admin: true,
        effects: Vec::new(),
        notice: None,
    };
    let click = MouseEventKind::Down(MouseButton::Left);
    // A click on DanteVSC, a frame, Enter: the dialog names DanteVSC.
    let (mut scr, feeds) = sample_screen();
    press_as(&mut scr, &feeds, &r, true, &[ch('a')]);
    let s = draw(&mut scr, &feeds, 170, 48);
    scr.on_mouse(mouse_at(click, at_text(&s, "DanteVSC")), &feeds, &mut cx);
    draw(&mut scr, &feeds, 170, 48);
    press_as(&mut scr, &feeds, &r, true, &[key(KeyCode::Enter)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("Restart Dante Virtual Soundcard?"), "{s}");
    // The wheel moves it too (from the first row down to the last).
    let (mut scr, feeds) = sample_screen();
    press_as(&mut scr, &feeds, &r, true, &[ch('a')]);
    let s = draw(&mut scr, &feeds, 170, 48);
    let on = at_text(&s, "Audiosrv");
    scr.on_mouse(mouse_at(MouseEventKind::ScrollDown, on), &feeds, &mut cx);
    draw(&mut scr, &feeds, 170, 48);
    press_as(&mut scr, &feeds, &r, true, &[key(KeyCode::Enter)]);
    assert_eq!(
        scr.confirm.as_ref().map(|c| c.action.clone()),
        Some(SysAction::RestartService("DanteVSC".into()))
    );
    assert!(cx.effects.is_empty() && !scr.busy());
}

#[test]
fn mode_and_reports_clicks_stick() {
    let r = runner();
    let mut cx = Cx {
        runner: &r,
        admin: false,
        effects: Vec::new(),
        notice: None,
    };
    let click = MouseEventKind::Down(MouseButton::Left);
    // Display mode: a click on Display 2, a frame, Enter: its resolutions.
    let (mut scr, feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &[ch('m')]);
    let s = draw(&mut scr, &feeds, 170, 48);
    scr.on_mouse(
        mouse_at(click, at_text(&s, "Barco E2 Input")),
        &feeds,
        &mut cx,
    );
    draw(&mut scr, &feeds, 170, 48);
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("Resolution · Display 2"), "{s}");
    // Reports: a click on USB devices stays after a frame.
    let (mut scr, feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &[ch('i')]);
    let s = draw(&mut scr, &feeds, 170, 48);
    scr.on_mouse(mouse_at(click, at_text(&s, "USB devices")), &feeds, &mut cx);
    draw(&mut scr, &feeds, 170, 48);
    assert_eq!(scr.reports.list.selected(), Some(1));
    // The wheel moves the selection and puts the report back at its top.
    scr.reports.scroll = 5;
    let on = at_text(&s, "USB devices");
    scr.on_mouse(mouse_at(MouseEventKind::ScrollDown, on), &feeds, &mut cx);
    assert_eq!(scr.reports.scroll, 0);
    draw(&mut scr, &feeds, 170, 48);
    assert_ne!(scr.reports.list.selected(), Some(1));
}
