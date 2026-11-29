use std::sync::Arc;
#[cfg(not(windows))]
use std::time::{Duration, Instant};

use avlt_core::Error;
use avlt_core::config::TuiConfig;
use avlt_core::sys::format::Level;
use avlt_core::sys::model::Connector;
use avlt_platform::ndi::NdiApp;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use super::*;
use crate::jobs::{NoWake, Runner};
use crate::tui::app::{App, Cx, Effect, Notice, Tab};
use crate::tui::event::Event;
use crate::tui::feeds::{Feeds, Slot, UNSUPPORTED};
use crate::tui::screens::display_mode::ModeStep;
use crate::tui::screens::sample;
use crate::tui::test_util::draw_with;

fn runner() -> Runner {
    Runner::new(Arc::new(NoWake), "t").unwrap()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ch(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

/// An app over `feeds` (they read nothing).
fn app_with(feeds: Feeds) -> App {
    App::with_feeds(runner(), TuiConfig::default(), false, feeds)
}

fn app_key(a: &mut App, k: KeyEvent) -> Vec<Effect> {
    a.handle(Event::Key(k))
}

/// Sends `keys` to the screen; returns the effects and the last notice.
fn press(
    scr: &mut VideoScreen,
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

fn draw(scr: &mut VideoScreen, feeds: &Feeds, w: u16, h: u16) -> String {
    draw_with(w, h, |f| scr.render(f, f.area(), feeds))
}

/// The sample screen (positions, a check and the Access Manager config) and feeds.
fn sample_screen() -> (VideoScreen, Feeds) {
    let mut scr = VideoScreen::default();
    scr.fill_sample();
    (scr, sample::feeds())
}

/// The line that shows `text`.
fn line_with<'a>(s: &'a str, text: &str) -> &'a str {
    s.lines()
        .find(|l| l.contains(text))
        .unwrap_or_else(|| panic!("no {text:?} in\n{s}"))
}

/// Polls until the screen posts a notice (Linux platform calls fail at once).
#[cfg(not(windows))]
fn wait_notice(scr: &mut VideoScreen) -> Notice {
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
fn system_m_opens_video_mode() {
    let mut a = app_with(sample::feeds());
    app_key(&mut a, ch('4'));
    app_key(&mut a, ch('m'));
    assert_eq!(a.tab(), Tab::Video);
    assert_eq!(a.video().pane(), VideoPane::Displays);
    assert!(a.video().mode.is_open());
    assert!(a.text_focus(), "the mode box takes the keys");
    let s = crate::tui::test_util::draw(&mut a, 170, 48);
    assert!(s.contains("DISPLAY MODE") && s.contains("DISPLAYS"), "{s}");
    // `1` stays in the box; Esc closes it, then `1` goes home.
    app_key(&mut a, ch('1'));
    assert_eq!(a.tab(), Tab::Video);
    app_key(&mut a, key(KeyCode::Esc));
    assert!(!a.text_focus());
    // The dialog: Cancel first, closed when leaving the tab.
    app_key(&mut a, ch('m'));
    for _ in 0..3 {
        app_key(&mut a, key(KeyCode::Enter));
    }
    let s = crate::tui::test_util::draw(&mut a, 170, 48);
    assert!(s.contains("Change display mode?"), "{s}");
    app_key(&mut a, key(KeyCode::Enter));
    assert!(a.video().mode.pending().is_none());
    assert!(!a.busy(), "Cancel changes nothing");
    app_key(&mut a, key(KeyCode::Esc));
    app_key(&mut a, ch('m'));
    assert!(a.video().mode.is_open());
    let s = crate::tui::test_util::draw(&mut a, 170, 48);
    let header = s.lines().next().unwrap();
    let at = header[..header.find("Home").unwrap()].chars().count();
    a.handle(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: u16::try_from(at).unwrap(),
        row: 0,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(a.tab(), Tab::Home);
    app_key(&mut a, ch('6'));
    assert!(!a.text_focus());
    assert!(!crate::tui::test_util::draw(&mut a, 170, 48).contains("DISPLAY MODE"));
}

#[test]
fn home_video_panel_opens_displays() {
    let mut a = app_with(sample::feeds());
    app_key(&mut a, ch('6'));
    a.video_mut().open(VideoPane::NdiLaunch);
    app_key(&mut a, ch('1'));
    // Home at full width: Network, Traffic, Latency, System, Audio, Video.
    crate::tui::test_util::draw(&mut a, 170, 48);
    for _ in 0..5 {
        app_key(&mut a, key(KeyCode::Tab));
    }
    app_key(&mut a, key(KeyCode::Enter));
    assert_eq!(a.tab(), Tab::Video);
    assert_eq!(a.video().pane(), VideoPane::Displays);
    assert!(!a.video().mode.is_open());
    let s = crate::tui::test_util::draw(&mut a, 170, 48);
    assert!(!s.contains("Coming soon"), "{s}");
}

#[test]
fn displays_connector_column() {
    let (mut scr, mut feeds) = sample_screen();
    if let Slot::Ready(ds) = &mut feeds.displays {
        ds[0].connector = Some(Connector::Hdmi);
        ds[1].connector = None;
        ds[2].connector = Some(Connector::DisplayPort);
    }
    for (w, h) in [(170, 48), (100, 30)] {
        let s = draw(&mut scr, &feeds, w, h);
        assert!(s.contains("PORT"), "{s}");
        let dell = line_with(&s, "DELL U2723QE");
        assert!(dell.contains("HDMI"), "{dell}");
        let barco = line_with(&s, "Barco E2 Input");
        assert!(barco.contains('—') && !barco.contains("HDMI"), "{barco}");
        assert!(line_with(&s, "NovaStar MCTRL4K").contains(" DP "), "{s}");
    }
}

#[test]
fn displays_show_mode_primary_and_position() {
    let (mut scr, feeds) = sample_screen();
    let s = draw(&mut scr, &feeds, 170, 48);
    let dell = line_with(&s, "DELL U2723QE");
    for want in ["3840×2160 @ 60 Hz", "primary", "0,0", "3840×2112"] {
        assert!(dell.contains(want), "missing {want:?}: {dell}");
    }
    assert!(line_with(&s, "Barco E2 Input").contains("3840,0"), "{s}");
    // No position for a display monitors() does not list.
    let novastar = line_with(&s, "NovaStar MCTRL4K");
    assert!(novastar.contains('—'), "{novastar}");
}

#[test]
fn tab_moves_focus_and_arrows_pick_the_ndi_pane() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    assert_eq!(scr.pane(), VideoPane::Displays);
    // With the displays focused, ←→ do nothing.
    press(&mut scr, &feeds, &r, &[key(KeyCode::Right)]);
    assert_eq!(scr.pane(), VideoPane::Displays);
    press(&mut scr, &feeds, &r, &[key(KeyCode::Tab)]);
    assert_eq!(scr.pane(), VideoPane::NdiCheck);
    press(&mut scr, &feeds, &r, &[key(KeyCode::Right)]);
    assert_eq!(scr.pane(), VideoPane::NdiServices);
    press(&mut scr, &feeds, &r, &[ch(']'), ch(']')]);
    assert_eq!(scr.pane(), VideoPane::NdiLaunch);
    press(&mut scr, &feeds, &r, &[key(KeyCode::Right)]);
    assert_eq!(scr.pane(), VideoPane::NdiCheck, "wraps");
    press(&mut scr, &feeds, &r, &[key(KeyCode::BackTab)]);
    assert_eq!(scr.pane(), VideoPane::Displays);
    // The NDI sub-tab is kept while the displays have the focus.
    press(
        &mut scr,
        &feeds,
        &r,
        &[key(KeyCode::Tab), key(KeyCode::Left)],
    );
    assert_eq!(scr.pane(), VideoPane::NdiLaunch);
    for pane in VideoPane::ALL {
        scr.open(pane);
        assert_eq!(scr.pane(), pane);
    }
}

#[test]
fn m_opens_the_mode_on_the_selected_display() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    press(&mut scr, &feeds, &r, &[key(KeyCode::Down), ch('m')]);
    assert!(scr.mode.is_open());
    assert!(scr.text_focus());
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("Resolution · Display 2"), "{s}");
    // From the NDI block too; Esc back, Esc closes.
    press(
        &mut scr,
        &feeds,
        &r,
        &[key(KeyCode::Esc), key(KeyCode::Esc)],
    );
    assert!(!scr.text_focus());
    press(&mut scr, &feeds, &r, &[key(KeyCode::Tab), ch('m')]);
    assert_eq!(scr.mode.step(), Some(&ModeStep::Display));
    scr.leave();
    assert!(!scr.text_focus());
}

#[test]
fn clicks_pick_displays_subtabs_and_apps() {
    let r = runner();
    let mut cx = Cx {
        runner: &r,
        admin: false,
        effects: Vec::new(),
        notice: None,
    };
    let (mut scr, feeds) = sample_screen();
    let s = draw(&mut scr, &feeds, 170, 48);
    let at = |s: &str, text: &str| {
        let (y, line) = s
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains(text))
            .unwrap_or_else(|| panic!("no {text:?} in\n{s}"));
        let x = line[..line.find(text).unwrap()].chars().count();
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: u16::try_from(x).unwrap(),
            row: u16::try_from(y).unwrap(),
            modifiers: KeyModifiers::NONE,
        }
    };
    scr.on_mouse(at(&s, "Launch "), &feeds, &mut cx);
    assert_eq!(scr.pane(), VideoPane::NdiLaunch);
    let s = draw(&mut scr, &feeds, 170, 48);
    scr.on_mouse(at(&s, "Access Manager (groups"), &feeds, &mut cx);
    assert_eq!(scr.launch_selected(), Some(NdiApp::Manager));
    scr.on_mouse(at(&s, "NovaStar MCTRL4K"), &feeds, &mut cx);
    assert_eq!(scr.pane(), VideoPane::Displays);
    press(&mut scr, &feeds, &r, &[ch('m'), key(KeyCode::Enter)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("Resolution · Display 3"), "{s}");
    assert!(cx.effects.is_empty() && cx.notice.is_none());
}

// Launches on the runner: Linux has no NDI Tools, so it ends as unsupported. Never on
// Windows, where it would start a real app.
#[cfg(not(windows))]
#[test]
fn ndi_launch_runs_in_runner() {
    let r = runner();
    let (mut scr, feeds) = sample_screen();
    scr.open(VideoPane::NdiLaunch);
    assert_eq!(scr.launch_selected(), Some(NdiApp::Monitor));
    let (fx, notice) = press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    // The key returns at once: a job, no result yet.
    assert!(fx.is_empty() && notice.is_none());
    assert!(scr.launching());
    let n = wait_notice(&mut scr);
    assert!(n.text.contains("Studio Monitor"), "{n:?}");
    assert!(n.text.contains(UNSUPPORTED), "{n:?}");
    assert_eq!(n.level, Some(Level::Bad));
    assert!(!scr.launching());
}

#[test]
fn launch_notices() {
    let ok = launch_notice(
        NdiApp::Monitor,
        Ok(Launch::Started(std::path::PathBuf::from(r"C:\NDI\x.exe"))),
    );
    assert_eq!(ok.level, Some(Level::Good));
    assert!(ok.text.contains("Studio Monitor"), "{ok:?}");
    let missing = launch_outcome(Err(Error::MissingTool {
        tool: r"C:\NDI\x.exe".into(),
        hint: "NDI Tools from https://ndi.video/tools/".into(),
    }));
    let n = launch_notice(NdiApp::Router, missing.map_err(|e| e.to_string()));
    assert_eq!(n.level, Some(Level::Warn));
    assert!(n.text.contains("https://ndi.video/tools/"), "{n:?}");
    let bad = launch_notice(NdiApp::Test, Err("boom".into()));
    assert_eq!(bad.level, Some(Level::Bad));
    assert!(bad.text.contains("boom"));
}

// Runs the (read-only) check: unsupported on Linux.
#[cfg(not(windows))]
#[test]
fn ndi_check_runs_on_enter() {
    let r = runner();
    let mut scr = VideoScreen::default();
    let feeds = sample::feeds();
    scr.open(VideoPane::NdiCheck);
    let s = draw(&mut scr, &feeds, 100, 30);
    assert!(s.contains("Enter"), "{s}");
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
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
}

#[test]
fn video_renders() {
    for (w, h) in [(100, 30), (170, 48)] {
        let (mut scr, feeds) = sample_screen();
        let s = draw(&mut scr, &feeds, w, h);
        for want in [
            "DISPLAYS",
            "DELL U2723QE",
            "Barco E2 Input",
            "3840×2160 @ 60 Hz",
            "NDI",
            "Check",
            "Services",
            "Access Manager",
            "Launch",
        ] {
            assert!(s.contains(want), "{w}×{h}: missing {want:?}\n{s}");
        }
        let panes: [(VideoPane, &[&str]); 4] = [
            (
                VideoPane::NdiCheck,
                &[
                    "NDI 6 Tools",
                    "Ethernet",
                    "1 Gbps",
                    "Wi-Fi",
                    "5353",
                    "✓",
                    "⚠",
                ],
            ),
            (
                VideoPane::NdiServices,
                &[
                    "NDI Access Manager",
                    "Running",
                    "NDI Studio Monitor",
                    "4242",
                ],
            ),
            (
                VideoPane::NdiAccess,
                &["ndi-config.v1.json", "Stage", "public", "192.168.1.20"],
            ),
            (
                VideoPane::NdiLaunch,
                &[
                    "Studio Monitor (view NDI sources)",
                    "NDI Launcher (main hub)",
                ],
            ),
        ];
        for (pane, wants) in panes {
            scr.open(pane);
            let s = draw(&mut scr, &feeds, w, h);
            for want in wants {
                assert!(s.contains(want), "{w}×{h} {pane:?}: missing {want:?}\n{s}");
            }
        }
        // Failed: the error in every part, no panic.
        let feeds = sample::failed_feeds(UNSUPPORTED);
        let mut scr = VideoScreen::default();
        scr.set_monitors(Slot::Failed(UNSUPPORTED.into()));
        let s = draw(&mut scr, &feeds, w, h);
        assert!(
            s.contains("DISPLAYS") && s.contains(UNSUPPORTED),
            "{w}×{h}\n{s}"
        );
        for pane in VideoPane::ALL {
            scr.open(pane);
            draw(&mut scr, &feeds, w, h);
        }
        scr.open(VideoPane::NdiServices);
        let s = draw(&mut scr, &feeds, w, h);
        assert!(s.matches(UNSUPPORTED).count() >= 2, "{w}×{h}\n{s}");
    }
    // Loading and tiny areas do not panic.
    let mut scr = VideoScreen::default();
    let feeds = Feeds::default();
    for (w, h) in [(100, 30), (20, 5), (1, 1)] {
        draw(&mut scr, &feeds, w, h);
    }
    let (mut scr, feeds) = sample_screen();
    scr.mode.open(None);
    for (w, h) in [(20, 5), (60, 12), (240, 70)] {
        draw(&mut scr, &feeds, w, h);
    }
}

#[test]
fn access_manager_without_a_file() {
    let (mut scr, feeds) = sample_screen();
    scr.set_config(Ok(avlt_platform::ndi::NdiConfig {
        path: r"C:\Users\x\AppData\Roaming\NDI\ndi-config.v1.json".into(),
        found: false,
        groups_send: Vec::new(),
        groups_recv: Vec::new(),
        discovery: Vec::new(),
        ips: Vec::new(),
        raw: None,
    }));
    scr.open(VideoPane::NdiAccess);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("No config file"), "{s}");
    assert!(s.contains("Access Manager once"), "{s}");
}

#[test]
fn video_keys_listed() {
    let mut scr = VideoScreen::default();
    assert!(!scr.launching() && !scr.busy());
    let has = |scr: &VideoScreen, k: &str, d: &str| {
        scr.screen_keys()
            .iter()
            .any(|(kk, dd)| *kk == k && dd.contains(d))
    };
    assert!(has(&scr, "m", "display mode"));
    scr.open(VideoPane::NdiLaunch);
    assert!(has(&scr, "Enter", "launch"));
    scr.open(VideoPane::NdiCheck);
    assert!(has(&scr, "Enter", "run check"));
    scr.mode.open(None);
    assert!(has(&scr, "Esc", "back"));
}

#[test]
fn video_tab_in_the_app() {
    let mut a = app_with(Feeds::default());
    app_key(&mut a, ch('6'));
    let s = crate::tui::test_util::draw(&mut a, 170, 48);
    assert!(s.contains("DISPLAYS") && s.contains("NDI"), "{s}");
    assert!(!s.contains("Coming soon"), "{s}");
    let last = s.lines().last().unwrap();
    assert!(
        last.contains(" m ") && last.contains("display mode"),
        "{last}"
    );
}
