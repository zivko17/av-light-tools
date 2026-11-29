use std::sync::Arc;

use avlt_core::config::TuiConfig;
use avlt_core::sys::model::{AudioDevice, AudioFormat};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use super::*;
use crate::jobs::{NoWake, Runner};
use crate::tui::app::{App, Cx, Effect, Notice, Tab};
use crate::tui::event::Event;
use crate::tui::feeds::{Feeds, Slot};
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
    scr: &mut AudioScreen,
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

fn draw(scr: &mut AudioScreen, feeds: &Feeds, w: u16, h: u16) -> String {
    draw_with(w, h, |f| scr.render(f, f.area(), feeds))
}

fn fmt(sample_rate_hz: u32, bits: u16, channels: u16) -> AudioFormat {
    AudioFormat {
        sample_rate_hz,
        bits,
        channels,
    }
}

/// The sample feeds with no device reporting a format.
fn feeds_without_format() -> Feeds {
    let mut feeds = sample::feeds();
    if let Slot::Ready(a) = &mut feeds.audio {
        for d in a.playback.iter_mut().chain(a.recording.iter_mut()) {
            d.format = None;
        }
    }
    feeds
}

#[test]
fn audio_format_text() {
    assert_eq!(
        format_text(Some(&fmt(48_000, 24, 2))),
        "48 kHz · 24 bit · 2 ch"
    );
    assert_eq!(
        format_text(Some(&fmt(44_100, 16, 2))),
        "44.1 kHz · 16 bit · 2 ch"
    );
    assert!(format_text(Some(&fmt(44_100, 16, 2))).starts_with("44.1 kHz"));
    assert_eq!(
        format_text(Some(&fmt(96_000, 32, 8))),
        "96 kHz · 32 bit · 8 ch"
    );
    assert_eq!(format_text(None), "—");
}

#[test]
fn audio_renders() {
    for (w, h) in [(100, 30), (170, 48)] {
        let mut scr = AudioScreen::default();
        let feeds = sample::feeds();
        let s = draw(&mut scr, &feeds, w, h);
        for want in [
            "OUTPUTS",
            "INPUTS",
            "SERVICES",
            "Focusrite USB (2-3)",
            "Dante Virtual Soundcard",
            "48 kHz · 24 bit · 2 ch",
            "72 %",
            "muted",
            "Audiosrv",
        ] {
            assert!(s.contains(want), "{w}×{h}: missing {want:?}\n{s}");
        }
        // Failed feeds: the error, no panic.
        let feeds = sample::failed_feeds("Audio not available");
        let s = draw(&mut scr, &feeds, w, h);
        assert!(s.contains("Audio not available"), "{w}×{h}\n{s}");
        assert!(s.contains("OUTPUTS") && s.contains("SERVICES"), "{s}");
        // Devices without a format: `—`.
        let feeds = feeds_without_format();
        let s = draw(&mut scr, &feeds, w, h);
        assert!(s.contains('—'), "{w}×{h}\n{s}");
        assert!(!s.contains(" kHz"), "{w}×{h}\n{s}");
        // Loading.
        let s = draw(&mut scr, &Feeds::default(), w, h);
        assert!(s.contains('…'), "{s}");
    }
    // Empty lists.
    let mut feeds = sample::feeds();
    if let Slot::Ready(a) = &mut feeds.audio {
        a.playback.clear();
        a.recording.clear();
    }
    let s = draw(&mut AudioScreen::default(), &feeds, 100, 30);
    assert!(
        s.contains("No output devices") && s.contains("No input devices"),
        "{s}"
    );
    // More devices than rows: the tables shrink, the services stay.
    if let Slot::Ready(a) = &mut feeds.audio {
        let base = sample::feeds().audio.ready().unwrap().playback[0].clone();
        let named = |name: String| AudioDevice {
            name,
            default: false,
            ..base.clone()
        };
        for i in 0..30 {
            a.playback.push(named(format!("Out {i}")));
            a.recording.push(named(format!("In {i}")));
        }
    }
    let mut scr = AudioScreen::default();
    let s = draw(&mut scr, &feeds, 100, 30);
    assert!(
        s.contains("Out 0") && s.contains("In 0") && s.contains("SERVICES"),
        "{s}"
    );
    let (fx, _) = press(&mut scr, &feeds, &runner(), &[key(KeyCode::End), ch('c')]);
    assert_eq!(fx, vec![Effect::Copy("Out 29".into())]);
    assert!(draw(&mut scr, &feeds, 100, 30).contains("Out 29"));
}

#[test]
fn system_a_opens_audio_services() {
    let mut a = app_with(sample::feeds());
    app_key(&mut a, ch('4'));
    assert_eq!(a.tab(), Tab::System);
    app_key(&mut a, ch('a'));
    assert_eq!(a.tab(), Tab::Audio);
    assert_eq!(a.audio().focus(), AudioFocus::Services);
    // Enter restarts the first service: not elevated, the relaunch offer.
    crate::tui::test_util::draw(&mut a, 170, 48);
    app_key(&mut a, key(KeyCode::Enter));
    let s = crate::tui::test_util::draw(&mut a, 170, 48);
    assert!(
        s.contains("Restart Windows Audio") || s.contains("Relaunch"),
        "{s}"
    );
    assert!(a.text_focus());
    // The dialog takes `1`; leaving Audio another way closes it.
    app_key(&mut a, ch('1'));
    assert_eq!(a.tab(), Tab::Audio);
    app_key(&mut a, key(KeyCode::Esc));
    assert!(!a.text_focus());
    app_key(&mut a, key(KeyCode::Enter));
    assert!(a.text_focus());
    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 0,
        row: 0,
        modifiers: KeyModifiers::NONE,
    };
    // A click on the header's Home tab: the dialog is cancelled.
    let s = crate::tui::test_util::draw(&mut a, 170, 48);
    let header = s.lines().next().unwrap();
    let at = header[..header.find("Home").unwrap()].chars().count();
    a.handle(Event::Mouse(MouseEvent {
        column: u16::try_from(at).unwrap(),
        ..click
    }));
    assert_eq!(a.tab(), Tab::Home);
    app_key(&mut a, ch('5'));
    assert!(!a.text_focus());
    let s = crate::tui::test_util::draw(&mut a, 170, 48);
    assert!(!s.contains("Administrator required"), "{s}");
    // System has no services box any more.
    app_key(&mut a, ch('4'));
    assert!(!crate::tui::test_util::draw(&mut a, 170, 48).contains("AUDIO SERVICES"));
}

#[test]
fn home_audio_panel_opens_outputs() {
    let mut a = app_with(sample::feeds());
    // Leave the Audio tab with the services focused.
    app_key(&mut a, ch('4'));
    app_key(&mut a, ch('a'));
    assert_eq!(a.audio().focus(), AudioFocus::Services);
    app_key(&mut a, ch('1'));
    // Home at full width: Network, Traffic, Latency, System, Audio.
    crate::tui::test_util::draw(&mut a, 170, 48);
    for _ in 0..4 {
        app_key(&mut a, key(KeyCode::Tab));
    }
    app_key(&mut a, key(KeyCode::Enter));
    assert_eq!(a.tab(), Tab::Audio);
    assert_eq!(a.audio().focus(), AudioFocus::Outputs);
}

#[test]
fn tab_moves_focus_and_c_copies_the_device() {
    let r = runner();
    let feeds = sample::feeds();
    let mut scr = AudioScreen::default();
    draw(&mut scr, &feeds, 170, 48);
    assert_eq!(scr.focus(), AudioFocus::Outputs);
    let (fx, _) = press(&mut scr, &feeds, &r, &[ch('c')]);
    assert_eq!(fx, vec![Effect::Copy("Focusrite USB (2-3)".into())]);
    let (fx, _) = press(&mut scr, &feeds, &r, &[key(KeyCode::Down), ch('c')]);
    assert_eq!(fx, vec![Effect::Copy("NVIDIA HDMI Audio".into())]);
    press(&mut scr, &feeds, &r, &[key(KeyCode::Tab)]);
    assert_eq!(scr.focus(), AudioFocus::Inputs);
    let (fx, _) = press(&mut scr, &feeds, &r, &[ch('c')]);
    assert_eq!(fx, vec![Effect::Copy("Dante Virtual Soundcard".into())]);
    press(&mut scr, &feeds, &r, &[key(KeyCode::Tab)]);
    assert_eq!(scr.focus(), AudioFocus::Services);
    // `c` copies devices only.
    let (fx, _) = press(&mut scr, &feeds, &r, &[ch('c')]);
    assert!(fx.is_empty());
    press(&mut scr, &feeds, &r, &[key(KeyCode::Tab)]);
    assert_eq!(scr.focus(), AudioFocus::Outputs);
    press(&mut scr, &feeds, &r, &[key(KeyCode::BackTab)]);
    assert_eq!(scr.focus(), AudioFocus::Services);
    // The output selection stayed on NVIDIA.
    press(&mut scr, &feeds, &r, &[key(KeyCode::Tab)]);
    let (fx, _) = press(&mut scr, &feeds, &r, &[ch('c')]);
    assert_eq!(fx, vec![Effect::Copy("NVIDIA HDMI Audio".into())]);
}

#[test]
fn selection_follows_the_device_name() {
    let r = runner();
    let mut feeds = sample::feeds();
    let mut scr = AudioScreen::default();
    press(&mut scr, &feeds, &r, &[key(KeyCode::Down)]);
    if let Slot::Ready(a) = &mut feeds.audio {
        a.playback.reverse();
    }
    draw(&mut scr, &feeds, 170, 48);
    let (fx, _) = press(&mut scr, &feeds, &r, &[ch('c')]);
    assert_eq!(fx, vec![Effect::Copy("NVIDIA HDMI Audio".into())]);
}

#[test]
fn clicks_focus_and_select() {
    let r = runner();
    let mut cx = Cx {
        runner: &r,
        admin: false,
        effects: Vec::new(),
        notice: None,
    };
    let feeds = sample::feeds();
    let mut scr = AudioScreen::default();
    let s = draw(&mut scr, &feeds, 170, 48);
    let at = |text: &str| {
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
    scr.on_mouse(at("DanteVSC"), &feeds, &mut cx);
    assert_eq!(scr.focus(), AudioFocus::Services);
    assert_eq!(scr.services.selected_name(), Some("DanteVSC"));
    scr.on_mouse(at("NVIDIA HDMI Audio"), &feeds, &mut cx);
    assert_eq!(scr.focus(), AudioFocus::Outputs);
    let (fx, _) = press(&mut scr, &feeds, &r, &[ch('c')]);
    assert_eq!(fx, vec![Effect::Copy("NVIDIA HDMI Audio".into())]);
    scr.on_mouse(at("Dante Virtual Soundcard"), &feeds, &mut cx);
    assert_eq!(scr.focus(), AudioFocus::Inputs);
}

#[test]
fn audio_keys_listed() {
    let mut scr = AudioScreen::default();
    assert!(scr.screen_keys().iter().any(|(k, _)| *k == "c"));
    scr.open(true);
    assert!(
        scr.screen_keys()
            .iter()
            .any(|(k, d)| *k == "Enter" && *d == "restart")
    );
}
