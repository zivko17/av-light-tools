use std::sync::Arc;
#[cfg(not(windows))]
use std::time::{Duration, Instant};

use avlt_core::edid::{decode, text};
use avlt_core::sys::model::DisplayMode;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::*;
use crate::jobs::{NoWake, Runner};
use crate::tui::app::{Cx, Effect, Notice};
use crate::tui::feeds::{Feeds, Slot};
use crate::tui::palette::Target;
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
fn press(
    scr: &mut EdidScreen,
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

/// Draws the screen alone at `w`×`h`.
fn draw(scr: &mut EdidScreen, feeds: &Feeds, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| scr.render(f, f.area(), feeds)).unwrap();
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

/// Row and column (in chars) where `text` first appears.
fn find(screen: &str, text: &str) -> Option<(usize, usize)> {
    screen
        .lines()
        .enumerate()
        .find_map(|(y, l)| l.find(text).map(|b| (y, l[..b].chars().count())))
}

/// The sample feeds with the NovaStar (display 3, 256 bytes) selected.
fn novastar() -> (EdidScreen, Feeds) {
    let feeds = sample::feeds();
    let mut scr = EdidScreen::default();
    scr.select_display(3);
    (scr, feeds)
}

fn mode(width: u32, height: u32, refresh_hz: u32) -> DisplayMode {
    DisplayMode {
        width,
        height,
        refresh_hz,
    }
}

#[test]
fn mode_rows_marks_native() {
    let e = decode(&sample::edid_256());
    let rows = mode_rows(&e, None);
    let native: Vec<_> = rows.iter().filter(|r| r.note == ModeNote::Native).collect();
    assert_eq!(native.len(), 1, "{rows:#?}");
    let t = e.base.as_ref().unwrap().native.as_ref().unwrap();
    assert_eq!(native[0].res, format!("{}×{}", t.h_active, t.v_active));
    assert_eq!(native[0].source, "DTD 1");
    assert_eq!(native[0].hz, "60.00 Hz");
    assert_eq!(native[0].clock, "594.00 MHz");
    // Every source shows up: CTA DTD, VICs, standard and established timings.
    for src in ["DTD 2", "VIC 97", "VIC 5", "STD", "EST"] {
        assert!(rows.iter().any(|r| r.source == src), "{src}: {rows:#?}");
    }
    let vic5 = rows.iter().find(|r| r.source == "VIC 5").unwrap();
    assert_eq!(vic5.res, "1920×1080i");
    let dtd2 = rows.iter().find(|r| r.source == "DTD 2").unwrap();
    assert_eq!(dtd2.kind, "CVT-RB");
}

#[test]
fn mode_rows_marks_active() {
    let e = decode(&sample::edid_256());
    assert!(
        mode_rows(&e, None)
            .iter()
            .all(|r| r.note != ModeNote::Active)
    );
    let rows = mode_rows(&e, Some(mode(3840, 2160, 50)));
    let active: Vec<_> = rows.iter().filter(|r| r.note == ModeNote::Active).collect();
    assert_eq!(active.len(), 1, "{rows:#?}");
    assert_eq!(
        (active[0].source.as_str(), active[0].res.as_str()),
        ("VIC 96", "3840×2160")
    );
    assert_eq!(active[0].hz, "50.00 Hz");
    // A mode the EDID does not list: no row is active.
    let rows = mode_rows(&e, Some(mode(1234, 567, 60)));
    assert!(rows.iter().all(|r| r.note != ModeNote::Active));
}

#[test]
fn truncated_edid_renders() {
    let raw = sample::edid_256();
    let mut feeds = sample::feeds();
    feeds.edid = Slot::Ready(vec![sample::edid_summary(1, "Cut", &raw[..100])]);
    let mut scr = EdidScreen::default();
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("EDID blob too short (100 bytes"), "{s}");
    let (problem_y, _) = find(&s, "EDID blob too short").unwrap();
    let (checks_y, _) = find(&s, "CHECKS").unwrap();
    assert!(problem_y > checks_y, "{s}");
    assert!(s.contains("Manufacturer"), "{s}");
    // The hex shows the 100 bytes: six full lines and four bytes at 0x60.
    let line = s.lines().find(|l| l.contains("0060  ")).expect("0060");
    let after = &line[line.find("0060  ").unwrap() + 6..];
    let bytes = after
        .split_whitespace()
        .take_while(|t| t.len() == 2 && t.chars().all(|c| c.is_ascii_hexdigit()))
        .count();
    assert_eq!(bytes, 4, "{line}");
    assert!(!s.contains("0070  "), "{s}");
    // The narrow layout too.
    draw(&mut scr, &feeds, 120, 30);
    draw(&mut scr, &feeds, 100, 30);
}

#[test]
fn hex_toggle() {
    let r = runner();
    let (mut scr, feeds) = novastar();
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains(" HEX "), "{s}");
    assert!(s.contains("0000  00 FF FF FF FF FF FF 00  3A D3"), "{s}");
    press(&mut scr, &feeds, &r, &[ch('h')]);
    assert!(!draw(&mut scr, &feeds, 170, 48).contains(" HEX "));
    press(&mut scr, &feeds, &r, &[ch('h')]);
    assert!(draw(&mut scr, &feeds, 170, 48).contains(" HEX "));
}

#[test]
fn copy_report() {
    let r = runner();
    let (mut scr, feeds) = novastar();
    let (fx, _) = press(&mut scr, &feeds, &r, &[ch('c')]);
    let [Effect::Copy(text)] = fx.as_slice() else {
        panic!("{fx:?}");
    };
    // The CLI's `edid info` text, then the checks with their hints.
    let items = feeds.edid.ready().unwrap();
    let item = items.iter().find(|i| i.index == 3).unwrap();
    let mut info = vec![text::title(&item.name)];
    info.extend(text::info_lines(&item.resolved.edid));
    assert!(text.starts_with(&info.join("\n")), "{text}");
    assert!(text.contains("MCTRL4K"), "{text}");
    assert!(text.contains("96  3840x2160p50"), "{text}");
    assert!(text.contains("\n--- Checks ---\n"), "{text}");
    assert!(
        text.contains("    [WARN ] Physical size not reported"),
        "{text}"
    );
    assert!(text.contains("Normal for projectors"), "the hints: {text}");
    assert!(
        text.ends_with("\n--- Windows ---\n  Current mode:      3840x2160 @ 50 Hz\n"),
        "{text}"
    );
}

#[test]
fn copied_report_omits_windows_mode_when_unknown() {
    let feeds = sample::feeds();
    let items = feeds.edid.ready().unwrap();
    let item = items.iter().find(|i| i.index == 3).unwrap();
    let text = report::report_text(&item.name, &item.resolved.edid, &item.findings, None);
    assert!(!text.contains("--- Windows ---"), "{text}");
    assert!(text.contains("\n--- Checks ---\n"), "{text}");
}

#[test]
fn open_path_keys_are_text() {
    let r = runner();
    let (mut scr, feeds) = novastar();
    press(&mut scr, &feeds, &r, &[ch('o')]);
    assert!(scr.text_focus());
    press(&mut scr, &feeds, &r, &[ch('q'), ch('3'), ch('h')]);
    assert_eq!(scr.path_input(), Some("q3h"));
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("q3h"), "{s}");
    assert!(s.contains(" HEX "), "h typed, the hex stays");
    press(&mut scr, &feeds, &r, &[key(KeyCode::Esc)]);
    assert!(!scr.text_focus());
    assert_eq!(scr.path_input(), None);
}

#[test]
fn palette_lists_displays() {
    let (mut scr, feeds) = novastar();
    scr.follow(&feeds);
    let entries = scr.palette_entries();
    for i in 1..=3 {
        assert!(
            entries.iter().any(|e| e.target == Target::Display(i)),
            "{i}: {entries:#?}"
        );
    }
    let nova = entries
        .iter()
        .find(|e| e.target == Target::Display(3))
        .unwrap();
    assert_eq!(nova.title, "NovaStar MCTRL4K");
    assert_eq!(nova.group, "edid");
    assert!(
        entries
            .iter()
            .any(|e| e.target == Target::Action(crate::tui::palette::Action::ExportEdid))
    );
}

#[test]
fn narrow_layout() {
    let (mut scr, feeds) = novastar();
    let s = draw(&mut scr, &feeds, 120, 30);
    let (id_y, id_x) = find(&s, "MCTRL4K ").expect("identity");
    let (chk_y, chk_x) = find(&s, " CHECKS ").expect("checks");
    let (modes_y, modes_x) = find(&s, " MODES ").expect("modes");
    assert!(chk_y > id_y && modes_y > chk_y, "{s}");
    assert_eq!(chk_x, modes_x, "{s}");
    assert!(chk_x <= id_x, "{s}");
    // Full width: CHECKS beside the card.
    let s = draw(&mut scr, &feeds, 170, 48);
    let (id_y, _) = find(&s, " NovaStar MCTRL4K ").expect("identity");
    let (chk_y, _) = find(&s, " CHECKS ").expect("checks");
    assert_eq!(id_y, chk_y, "{s}");
    draw(&mut scr, &feeds, 100, 30);
}

#[test]
fn full_view_matches_mockup() {
    let (mut scr, feeds) = novastar();
    let s = draw(&mut scr, &feeds, 170, 48);
    for want in [
        "DISPLAYS",
        "DELL U2723QE",
        "Barco E2 Input",
        "NovaStar MCTRL4K",
        "Manufacturer",
        "NVS",
        "0x4000",
        "week 38 · 2021",
        "3840×2160 @ 60 Hz",
        "3840×2160 @ 50 Hz",
        "← Windows",
        "← active",
        "native",
        "VIC 97",
        "594.00 MHz",
        "header",
    ] {
        assert!(s.contains(want), "missing {want:?}\n{s}");
    }
}

#[test]
fn selection_moves_and_follows_identity() {
    let r = runner();
    let mut feeds = sample::feeds();
    let mut scr = EdidScreen::default();
    draw(&mut scr, &feeds, 170, 48);
    assert_eq!(scr.selected_key(), Some(Key::Display(1)));
    press(&mut scr, &feeds, &r, &[key(KeyCode::Down)]);
    assert_eq!(scr.selected_key(), Some(Key::Display(2)));
    // Display 1 goes away: the selection stays on display 2.
    if let Slot::Ready(v) = &mut feeds.edid {
        v.remove(0);
    }
    draw(&mut scr, &feeds, 170, 48);
    assert_eq!(scr.selected_key(), Some(Key::Display(2)));
}

#[test]
fn compare_needs_a_second_entry_then_shows_the_diff() {
    let r = runner();
    let mut feeds = sample::feeds();
    let only = match &feeds.edid {
        Slot::Ready(v) => v[2].clone(),
        _ => unreachable!(),
    };
    feeds.edid = Slot::Ready(vec![only]);
    let mut scr = EdidScreen::default();
    let (_, n) = press(&mut scr, &feeds, &r, &[ch('d')]);
    assert!(n.unwrap().text.contains("Nothing to compare"));
    assert!(!scr.text_focus());

    let (mut scr, feeds) = novastar();
    press(&mut scr, &feeds, &r, &[ch('d')]);
    assert!(scr.text_focus());
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("Compare NovaStar MCTRL4K with"), "{s}");
    press(&mut scr, &feeds, &r, &[key(KeyCode::Enter)]);
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("COMPARE"), "{s}");
    assert!(s.contains("differences"), "{s}");
    assert!(
        s.contains("DELL U2723QE") && s.contains("Manufacturer"),
        "{s}"
    );
    press(
        &mut scr,
        &feeds,
        &r,
        &[key(KeyCode::PageDown), key(KeyCode::Down)],
    );
    press(&mut scr, &feeds, &r, &[key(KeyCode::Esc)]);
    assert!(!scr.text_focus());
    assert!(!draw(&mut scr, &feeds, 170, 48).contains("COMPARE"));
}

#[test]
fn leave_closes_boxes() {
    let r = runner();
    let (mut scr, feeds) = novastar();
    press(&mut scr, &feeds, &r, &[ch('o'), ch('x')]);
    scr.leave();
    assert!(!scr.text_focus());
    press(&mut scr, &feeds, &r, &[ch('d')]);
    scr.leave();
    assert!(!scr.text_focus());
}

#[test]
fn failed_feed_shows_the_reason() {
    let feeds = sample::failed_feeds(crate::tui::feeds::UNSUPPORTED);
    let mut scr = EdidScreen::default();
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains(crate::tui::feeds::UNSUPPORTED), "{s}");
    let r = runner();
    for c in ['c', 'e', 'd', 'h'] {
        press(&mut scr, &feeds, &r, &[ch(c)]);
    }
    draw(&mut scr, &feeds, 120, 30);
}

#[test]
fn path_is_cleaned() {
    assert_eq!(clean_path("  \"C:\\EDID\\a b.bin\"  "), "C:\\EDID\\a b.bin");
    assert_eq!(clean_path("'/tmp/x.bin'"), "/tmp/x.bin");
    assert_eq!(clean_path(" /tmp/x.bin\n"), "/tmp/x.bin");
}

/// Polls until the screen posts a notice.
#[cfg(not(windows))]
fn wait_notice(scr: &mut EdidScreen) -> Notice {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(n) = scr.poll() {
            return n;
        }
        assert!(Instant::now() < end, "no notice");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Types `text` into the open path field and submits it.
#[cfg(not(windows))]
fn type_path(scr: &mut EdidScreen, feeds: &Feeds, r: &Runner, text: &str) {
    press(scr, feeds, r, &[ch('o')]);
    let keys: Vec<KeyEvent> = text.chars().map(ch).collect();
    press(scr, feeds, r, &keys);
    press(scr, feeds, r, &[key(KeyCode::Enter)]);
}

// Reads real files (resolve_file is plain file I/O on every platform).
#[cfg(not(windows))]
#[test]
fn open_bin_adds_a_file_entry() {
    let dir = std::env::temp_dir().join(format!("avlt-edid-open-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("nova.bin");
    std::fs::write(&path, sample::edid_256()).unwrap();
    // A corrupted header byte, as broken projector EDIDs often have.
    let mut raw = sample::edid_256();
    raw[1] = 0x7F;
    let broken = dir.join("broken.bin");
    std::fs::write(&broken, &raw).unwrap();
    let empty = dir.join("empty.bin");
    std::fs::write(&empty, b"").unwrap();

    let r = runner();
    let (mut scr, feeds) = novastar();
    // Quoted, as Windows Terminal pastes a dropped file.
    type_path(&mut scr, &feeds, &r, &format!("\"{}\"", path.display()));
    assert!(!scr.text_focus());
    let n = wait_notice(&mut scr);
    assert!(n.text.contains("nova.bin"), "{n:?}");
    assert!(matches!(scr.selected_key(), Some(Key::File(_))));
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("file: nova.bin"), "{s}");

    // The file entry can be compared with a display.
    press(
        &mut scr,
        &feeds,
        &r,
        &[ch('d'), key(KeyCode::End), key(KeyCode::Enter)],
    );
    assert!(draw(&mut scr, &feeds, 170, 48).contains("identical"));
    press(&mut scr, &feeds, &r, &[key(KeyCode::Esc)]);

    // A broken header opens: the problem shows in red in CHECKS, with its hint.
    type_path(&mut scr, &feeds, &r, &broken.display().to_string());
    let n = wait_notice(&mut scr);
    assert!(n.text.contains("broken.bin"), "{n:?}");
    assert_eq!(n.level, Some(avlt_core::sys::format::Level::Good));
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("file: broken.bin"), "{s}");
    assert!(
        s.contains("✗  Invalid 00 FF FF FF FF FF FF 00 header"),
        "{s}"
    );
    assert!(s.contains("The first bytes are corrupted"), "{s}");
    assert!(s.contains("0000  00 7F FF"), "{s}");

    type_path(&mut scr, &feeds, &r, &empty.display().to_string());
    let n = wait_notice(&mut scr);
    assert!(n.text.contains("Empty file"), "{n:?}");
    assert_eq!(n.level, Some(avlt_core::sys::format::Level::Bad));

    type_path(&mut scr, &feeds, &r, "/no/such/file.bin");
    let n = wait_notice(&mut scr);
    assert!(n.text.contains("File not found"), "{n:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn checks_show_a_hint_under_each_finding() {
    let (mut scr, feeds) = novastar();
    let s = draw(&mut scr, &feeds, 170, 48);
    let (warn_y, _) = find(&s, "⚠  Physical size not reported").expect("finding");
    let (hint_y, _) = find(&s, "Normal for projectors and LED processors").expect("hint");
    assert_eq!(hint_y, warn_y + 1, "{s}");
    // Narrow: at most 6 rows; the findings come before the hints.
    let s = draw(&mut scr, &feeds, 120, 30);
    assert!(s.contains("⚠  Physical size not reported"), "{s}");
    assert!(s.contains("⚠  Preferred timing is 594 MHz"), "{s}");
}

// Linux: entries(true) is unsupported, the list keeps the live displays.
#[cfg(not(windows))]
#[test]
fn remembered_read_runs_on_tick() {
    let r = runner();
    let (mut scr, feeds) = novastar();
    scr.on_tick(&r);
    let end = Instant::now() + Duration::from_secs(5);
    while scr.reading_remembered() {
        assert!(Instant::now() < end);
        scr.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    let s = draw(&mut scr, &feeds, 170, 48);
    assert!(s.contains("DELL U2723QE"), "{s}");
    scr.on_tick(&r);
    assert!(!scr.reading_remembered(), "read once until r");
    scr.refresh();
    scr.on_tick(&r);
    assert!(scr.reading_remembered());
}
