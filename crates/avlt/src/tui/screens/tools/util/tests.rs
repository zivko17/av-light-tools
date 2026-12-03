#[cfg(not(windows))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use avlt_core::sys::weather::{WeatherFormat, weather_url};
use avlt_core::{Error, Result};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use super::backup::{BackupState, DEST, SOURCE};
#[cfg(not(windows))]
use super::search::FOLDER;
use super::search::{PATTERN, SearchState};
use super::timer::{DURATION, TimerState, big_lines};
use super::weather::{WeatherState, strip_ansi};
use super::*;
use crate::jobs::{NoWake, Runner};
use crate::tui::app::{App, Cx, Effect, Tab};
use crate::tui::event::Event;
use crate::tui::feeds::Feeds;
use crate::tui::palette::Target;
use crate::tui::screen::Screen;
use crate::tui::screens::tools::{Tool, ToolsFocus, ToolsScreen};
use crate::tui::screens::video::VideoPane;
use crate::tui::test_util::{draw, draw_with};
use crate::tui::theme::RED;

fn runner() -> Runner {
    Runner::new(Arc::new(NoWake), "t").unwrap()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn cx(r: &Runner) -> Cx<'_> {
    Cx {
        runner: r,
        admin: false,
        effects: Vec::new(),
        notice: None,
    }
}

fn app() -> App {
    App::with_feeds(
        runner(),
        crate::tui::test_util::all_on(),
        false,
        Feeds::default(),
    )
}

/// Field `i` of `form` set to `v`.
fn set(form: &mut Form, i: usize, v: &str) {
    form.fields[i] = form.fields[i].clone().with_value(v);
}

/// Polls until `done` holds (or 5 s pass).
fn wait_until(scr: &mut ToolsScreen, r: &Runner, done: impl Fn(&ToolsScreen) -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        scr.poll(r);
        if done(scr) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out");
}

// ---------------------------------------------------------------- timer

static BEEPS: AtomicUsize = AtomicUsize::new(0);

fn counted_beep(_: u32, _: u32) -> Result<()> {
    BEEPS.fetch_add(1, Ordering::SeqCst);
    // As on a machine without a speaker: the error is ignored.
    Err(Error::Unsupported)
}

#[test]
fn timer_parse_and_count() {
    let r = runner();
    let mut scr = ToolsScreen::default();
    scr.utils_mut().ops.beep = counted_beep;
    scr.open(Tool::Timer);
    set(&mut scr.utils_mut().timer.form, DURATION, "1m30s");
    let t0 = Instant::now();
    assert!(scr.utils_mut().timer.start(t0));
    assert_eq!(scr.utils().timer.countdown_text(), "01:30");
    assert!(scr.busy(), "a running timer counts as busy");
    for i in 1..=3 {
        scr.on_tick(t0 + Duration::from_secs(30 * i), &r);
    }
    let t = &scr.utils().timer;
    assert_eq!(t.countdown_text(), "00:00");
    assert!(t.finished(), "{:?}", t.state);
    assert!(!scr.busy());
    // Three beeps, on the runner.
    let end = Instant::now() + Duration::from_secs(5);
    while BEEPS.load(Ordering::SeqCst) < 3 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(BEEPS.load(Ordering::SeqCst), 3);
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(s.contains("DONE!") && s.contains("█"), "{s}");
}

#[test]
fn timer_counts_with_pause_and_blinks_red() {
    let r = runner();
    let mut scr = ToolsScreen::default();
    scr.open(Tool::Timer);
    let t0 = Instant::now();
    set(&mut scr.utils_mut().timer.form, DURATION, "90");
    assert!(scr.utils_mut().timer.start(t0));
    assert_eq!(scr.utils().timer.countdown_text(), "01:30:00");
    scr.on_tick(t0 + Duration::from_secs(10), &r);
    let t = &mut scr.utils_mut().timer;
    t.toggle_pause(t0 + Duration::from_secs(11));
    assert_eq!(
        t.state,
        TimerState::Paused {
            remaining: Duration::from_secs(90 * 60 - 11)
        }
    );
    // Paused: the ticks do not count.
    scr.on_tick(t0 + Duration::from_secs(500), &r);
    assert_eq!(scr.utils().timer.countdown_text(), "01:29:49");
    let t = &mut scr.utils_mut().timer;
    t.toggle_pause(t0 + Duration::from_secs(600));
    scr.on_tick(t0 + Duration::from_secs(601 + 90 * 60), &r);
    assert!(scr.utils().timer.finished());
    // The count blinks in red: lit, then dark, then lit.
    let at = t0 + Duration::from_secs(601 + 90 * 60);
    let mut lit = |ms: u64| {
        scr.on_tick(at + Duration::from_millis(ms), &r);
        scr.utils().timer.lit()
    };
    assert!(lit(100));
    assert!(!lit(600));
    assert!(lit(1100));
    assert_eq!(big_lines("00:00", 100, RED)[0].spans[0].style.fg, Some(RED));
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(s.contains("DONE!") && s.contains("█"), "{s}");
    // `x` clears it; the form is editable again.
    let rr = runner();
    let mut c = cx(&rr);
    scr.handle(key(KeyCode::Char('x')), &mut c);
    assert_eq!(scr.utils().timer.state, TimerState::Idle);
    assert!(scr.text_focus());
}

#[test]
fn timer_invalid_duration_marks_field() {
    let r = runner();
    let mut scr = ToolsScreen::default();
    scr.open(Tool::Timer);
    assert_eq!(scr.focus(), ToolsFocus::Form);
    set(&mut scr.utils_mut().timer.form, DURATION, "5x");
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let t = &scr.utils().timer;
    assert_eq!(t.state, TimerState::Idle);
    let err = t.form.fields[DURATION].error.clone().unwrap_or_default();
    assert!(err.contains("invalid duration '5x'"), "{err}");
    let s = draw_with(100, 30, |f| scr.render(f, f.area()));
    assert!(s.contains("invalid duration"), "{s}");
}

#[test]
fn timer_keys_and_quit() {
    let mut a = app();
    a.go_to(Target::Tool(Tool::Timer), &mut Vec::new());
    assert!(a.text_focus(), "idle: the form takes the keys");
    set(&mut a.tools_mut().utils_mut().timer.form, DURATION, "10s");
    a.handle(Event::Key(key(KeyCode::Enter)));
    assert!(matches!(
        a.tools().utils().timer.state,
        TimerState::Running { .. }
    ));
    assert!(!a.text_focus(), "running: the form is locked");
    a.handle(Event::Key(key(KeyCode::Char(' '))));
    assert!(matches!(
        a.tools().utils().timer.state,
        TimerState::Paused { .. }
    ));
    a.handle(Event::Key(key(KeyCode::Char(' '))));
    // It keeps running on another tab, and `q` asks.
    a.handle(Event::Key(key(KeyCode::Char('1'))));
    assert_eq!(a.tab(), Tab::Home);
    a.handle(Event::Tick);
    assert!(matches!(
        a.tools().utils().timer.state,
        TimerState::Running { .. }
    ));
    assert!(a.handle(Event::Key(key(KeyCode::Char('q')))).is_empty());
    let s = draw(&mut a, 170, 48);
    assert!(s.contains("Quit avlt?"), "{s}");
    a.handle(Event::Key(key(KeyCode::Esc)));
    a.go_to(Target::Tool(Tool::Timer), &mut Vec::new());
    a.handle(Event::Key(key(KeyCode::Char('x'))));
    assert_eq!(a.tools().utils().timer.state, TimerState::Idle);
    assert_eq!(a.handle(Event::Key(key(KeyCode::Esc))), vec![]);
    assert_eq!(
        a.handle(Event::Key(key(KeyCode::Char('q')))),
        vec![Effect::Quit]
    );
}

// ---------------------------------------------------------------- weather

#[test]
fn weather_strips_ansi() {
    assert_eq!(strip_ansi("\x1b[38;5;226mSunny\x1b[0m"), "Sunny");
    assert_eq!(strip_ansi("a\x1b]8;;http://x\x07b\x1b]8;;\x1b\\c"), "abc");
    assert_eq!(strip_ansi("+20°C ☀"), "+20°C ☀");
}

#[test]
fn strip_ansi_sequences_and_controls() {
    // Charset designations.
    assert_eq!(strip_ansi("\x1b(Bq\x1b)0x\x1b(B"), "qx");
    // DCS, SOS, PM and APC strings, up to ST (ESC \) or BEL.
    assert_eq!(strip_ansi("a\x1bP1$r0m\x1b\\b"), "ab");
    assert_eq!(strip_ansi("a\x1bXsos\x07b"), "ab");
    assert_eq!(strip_ansi("a\x1b^pm\x1b\\b"), "ab");
    assert_eq!(strip_ansi("a\x1b_apc\x07b"), "ab");
    // 8-bit CSI, OSC and ST.
    assert_eq!(strip_ansi("\u{9b}1;31mred\u{9b}0m"), "red");
    assert_eq!(strip_ansi("a\u{9d}0;title\u{9c}b"), "ab");
    // Other controls go; tab and newline stay.
    assert_eq!(strip_ansi("a\rb\x07c\x08d\x7fe\u{85}f"), "abcdef");
    assert_eq!(strip_ansi("a\tb\nc"), "a\tb\nc");
    // A lone ESC, and one at the end.
    assert_eq!(strip_ansi("a\x1b7b\x1b"), "ab");
    // An unterminated string drops the rest.
    assert_eq!(strip_ansi("a\x1b]8;;http://x"), "a");
}

static URLS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn fake_fetch(url: &str) -> Result<String> {
    URLS.lock().unwrap().push(url.to_string());
    Ok("\x1b[1mLisbon\x1b[0m: \x1b[38;5;226m☀\x1b[0m +20°C".to_string())
}

#[test]
fn weather_fetches_plain_text() {
    let r = runner();
    let mut scr = ToolsScreen::default();
    scr.utils_mut().ops.fetch_weather = fake_fetch;
    scr.utils_mut().ops.weather_city = || Ok("Lisbon".to_string());
    scr.open(Tool::Weather);
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| {
        !matches!(s.utils().weather.state, WeatherState::Fetching)
    });
    assert_eq!(
        URLS.lock().unwrap().as_slice(),
        [weather_url("Lisbon", WeatherFormat::Short, false)]
    );
    assert!(URLS.lock().unwrap()[0].ends_with("&T"), "without colors");
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(
        s.contains("REPORT · Lisbon") && s.contains("Lisbon: ☀ +20°C"),
        "{s}"
    );
    assert!(!s.contains('\x1b'));
    // The fetch fails: the error shows.
    scr.utils_mut().ops.fetch_weather = |_| Err(Error::Other("timed out".into()));
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| {
        matches!(s.utils().weather.state, WeatherState::Failed(_))
    });
    let s = draw_with(100, 30, |f| scr.render(f, f.area()));
    assert!(s.contains("timed out"), "{s}");
}

// ---------------------------------------------------------------- search

#[cfg(not(windows))]
static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

#[cfg(not(windows))]
fn record_open(p: &Path) -> Result<()> {
    OPENED.lock().unwrap().push(p.to_path_buf());
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn search_enter_opens_selected() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["alpha.txt", "alpha2.txt", "beta.txt"] {
        std::fs::write(dir.path().join(name), b"hello").unwrap();
    }
    let r = runner();
    let mut scr = ToolsScreen::default();
    let ops = &mut scr.utils_mut().ops;
    ops.search = avlt_core::sys::fsops::search_cancellable;
    ops.open_path = record_open;
    scr.open(Tool::Search);
    let form = &mut scr.utils_mut().search.form;
    set(form, PATTERN, "alpha");
    set(form, FOLDER, &format!("\"{}\"", dir.path().display()));
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| {
        matches!(s.utils().search.state, SearchState::Done { .. })
    });
    let hits: Vec<PathBuf> = scr
        .utils()
        .search
        .hits()
        .iter()
        .map(|h| h.path.clone())
        .collect();
    assert_eq!(hits.len(), 2, "{hits:?}");
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(
        s.contains("RESULTS · 2") && s.contains("alpha2.txt") && s.contains("5 B"),
        "{s}"
    );
    // ↓ from the last field goes to the results; the second row is opened.
    scr.handle(key(KeyCode::Down), &mut cx(&r));
    scr.handle(key(KeyCode::Down), &mut cx(&r));
    assert_eq!(scr.focus(), ToolsFocus::Results);
    assert!(!scr.text_focus());
    scr.handle(key(KeyCode::Down), &mut cx(&r));
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let end = Instant::now() + Duration::from_secs(5);
    while OPENED.lock().unwrap().is_empty() && Instant::now() < end {
        scr.poll(&r);
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(OPENED.lock().unwrap().as_slice(), [hits[1].clone()]);
    // `c` copies the path.
    let mut c = cx(&r);
    scr.handle(key(KeyCode::Char('c')), &mut c);
    assert_eq!(c.effects, vec![Effect::Copy(hits[1].display().to_string())]);
    // `↑` up to the first row, then to the form.
    scr.handle(key(KeyCode::Up), &mut cx(&r));
    scr.handle(key(KeyCode::Up), &mut cx(&r));
    assert_eq!(scr.focus(), ToolsFocus::Form);
}

#[test]
fn executables_by_extension() {
    use super::search::is_executable;
    for p in [
        "C:\\Show\\setup.exe",
        "run.BAT",
        "x.Cmd",
        "a.com",
        "s.ps1",
        "v.VBS",
        "i.msi",
        "Show.lnk",
        "saver.scr",
    ] {
        assert!(is_executable(Path::new(p)), "{p}");
    }
    for p in [
        "song.wav",
        "notes.txt",
        "exe",
        "readme",
        "a.exe.txt",
        "dir.d",
    ] {
        assert!(!is_executable(Path::new(p)), "{p}");
    }
}

static REVEALED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static RUN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Two hits: a program and a text file (no disk: doubles).
fn exe_and_txt(_: &Path, _: &str, _: &AtomicBool) -> Result<Vec<avlt_core::sys::model::SearchHit>> {
    let hit = |p: &str| avlt_core::sys::model::SearchHit {
        path: PathBuf::from(p),
        is_dir: false,
        size_bytes: 5,
        modified_unix: None,
    };
    Ok(vec![hit("Show/Setup.EXE"), hit("Show/notes.txt")])
}

/// `Enter` on a program shows it in Explorer (never runs it) and says so; another file
/// opens.
#[test]
fn search_enter_reveals_programs() {
    let r = runner();
    let mut scr = ToolsScreen::default();
    let ops = &mut scr.utils_mut().ops;
    ops.search = exe_and_txt;
    ops.user_dir = || Ok(PathBuf::from("home"));
    ops.open_path = |p| {
        RUN.lock().unwrap().push(p.to_path_buf());
        Ok(())
    };
    ops.reveal_path = |p| {
        REVEALED.lock().unwrap().push(p.to_path_buf());
        Ok(())
    };
    scr.open(Tool::Search);
    set(&mut scr.utils_mut().search.form, PATTERN, "s");
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| {
        matches!(s.utils().search.state, SearchState::Done { .. })
    });
    // Down to the results: the first row, the program.
    scr.handle(key(KeyCode::Down), &mut cx(&r));
    scr.handle(key(KeyCode::Down), &mut cx(&r));
    assert_eq!(scr.focus(), ToolsFocus::Results);
    let notice_after = |scr: &mut ToolsScreen| {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(n) = scr.poll(&r) {
                return n;
            }
            assert!(Instant::now() < end, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let n = notice_after(&mut scr);
    assert_eq!(n.text, "Shown in Explorer (not run)");
    assert_eq!(n.level, None, "dim");
    assert_eq!(
        REVEALED.lock().unwrap().as_slice(),
        [PathBuf::from("Show/Setup.EXE")]
    );
    assert!(RUN.lock().unwrap().is_empty(), "never run");
    scr.handle(key(KeyCode::Down), &mut cx(&r));
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let n = notice_after(&mut scr);
    assert!(n.text.starts_with("Opened "), "{n:?}");
    assert_eq!(
        RUN.lock().unwrap().as_slice(),
        [PathBuf::from("Show/notes.txt")]
    );
    assert_eq!(REVEALED.lock().unwrap().len(), 1);
}

static STARTED: AtomicUsize = AtomicUsize::new(0);
static SAW_CANCEL: AtomicUsize = AtomicUsize::new(0);

/// Walks until cancelled (or 5 s), counting the searches that saw their flag set.
fn endless_search(
    _: &std::path::Path,
    _: &str,
    cancel: &AtomicBool,
) -> Result<Vec<avlt_core::sys::model::SearchHit>> {
    STARTED.fetch_add(1, Ordering::SeqCst);
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        if cancel.load(Ordering::SeqCst) {
            SAW_CANCEL.fetch_add(1, Ordering::SeqCst);
            return Err(Error::Other("cancelled".into()));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(Vec::new())
}

/// Waits until `n` reaches `want` (or 5 s pass).
fn wait_count(n: &AtomicUsize, want: usize) {
    let end = Instant::now() + Duration::from_secs(5);
    while n.load(Ordering::SeqCst) < want && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(n.load(Ordering::SeqCst), want);
}

#[test]
fn new_search_cancels_the_running_one() {
    let r = runner();
    let mut scr = ToolsScreen::default();
    scr.utils_mut().ops.search = endless_search;
    scr.utils_mut().ops.user_dir = || Ok(PathBuf::from("/nowhere"));
    scr.open(Tool::Search);
    set(&mut scr.utils_mut().search.form, PATTERN, "show");
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_count(&STARTED, 1);
    // A second search: the first one's flag is set and its walk stops.
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_count(&SAW_CANCEL, 1);
    wait_count(&STARTED, 2);
    assert!(matches!(
        scr.utils().search.state,
        SearchState::Searching(_)
    ));
    // `Esc` while searching cancels it, with a dim notice; the focus stays.
    let mut c = cx(&r);
    scr.handle(key(KeyCode::Esc), &mut c);
    let n = c.notice.unwrap();
    assert_eq!((n.text.as_str(), n.level), ("Search cancelled", None));
    assert_eq!(scr.focus(), ToolsFocus::Form);
    assert_eq!(scr.utils().search.state, SearchState::Idle);
    wait_count(&SAW_CANCEL, 2);
    // The cancelled searches leave no result behind.
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(scr.poll(&r), None);
    assert_eq!(scr.utils().search.state, SearchState::Idle);
    // Not searching: `Esc` goes back to the list.
    scr.handle(key(KeyCode::Esc), &mut cx(&r));
    assert_eq!(scr.focus(), ToolsFocus::List);
}

#[test]
fn search_needs_a_pattern() {
    let r = runner();
    let mut scr = ToolsScreen::default();
    scr.open(Tool::Search);
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let form = &scr.utils().search.form;
    assert!(form.fields[PATTERN].error.is_some());
    assert_eq!(scr.utils().search.state, SearchState::Idle);
}

// ---------------------------------------------------------------- backup

#[cfg(not(windows))]
#[test]
fn backup_into_tempdir() {
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("a.txt"), b"abc").unwrap();
    std::fs::create_dir(src.path().join("sub")).unwrap();
    std::fs::write(src.path().join("sub").join("b.txt"), b"defg").unwrap();
    let dest = tempfile::tempdir().unwrap();
    let r = runner();
    let mut scr = ToolsScreen::default();
    scr.utils_mut().ops.backup = avlt_core::sys::fsops::backup;
    scr.open(Tool::Backup);
    let form = &mut scr.utils_mut().backup.form;
    set(form, SOURCE, &format!(" \"{}\" ", src.path().display()));
    set(form, DEST, &dest.path().display().to_string());
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    assert!(scr.busy(), "copying counts as busy");
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(s.contains("Copying…") || !scr.busy(), "{s}");
    wait_until(&mut scr, &r, |s| !s.busy());
    let BackupState::Done(rep) = &scr.utils().backup.state else {
        panic!("{:?}", scr.utils().backup.state);
    };
    assert_eq!(rep.files, 2);
    assert!(rep.failed.is_empty());
    assert!(rep.destination.starts_with(dest.path()));
    assert!(rep.destination.join("sub").join("b.txt").is_file());
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(
        s.contains("Backup saved") && s.contains("2 files · 7 B") && s.contains("Folder created"),
        "{s}"
    );
}

#[test]
fn backup_needs_both_paths() {
    let r = runner();
    let mut scr = ToolsScreen::default();
    scr.open(Tool::Backup);
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let b = &scr.utils().backup;
    assert!(b.form.fields[SOURCE].error.is_some());
    assert_eq!(b.state, BackupState::Idle);
    set(&mut scr.utils_mut().backup.form, SOURCE, "C:\\x");
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let b = &scr.utils().backup;
    assert_eq!(
        b.form.fields[DEST].error.as_deref(),
        Some("choose a destination folder")
    );
    assert_eq!(b.form.focus, DEST);
}

// ---------------------------------------------------------------- NDI, drawing

#[test]
fn ndi_entry_goes_to_video() {
    let mut a = app();
    a.go_to(Target::Tool(Tool::Ndi), &mut Vec::new());
    assert_eq!(a.tab(), Tab::Tools);
    assert_eq!(a.tools().tool(), Tool::Ndi);
    let s = draw(&mut a, 170, 48);
    assert!(s.contains("NDI") && s.contains("Video"), "{s}");
    a.handle(Event::Key(key(KeyCode::Enter)));
    assert_eq!(a.tab(), Tab::Video);
    assert_eq!(a.video().pane(), VideoPane::NdiLaunch);
}

#[test]
fn ndi_click_goes_to_video() {
    let click = |x: u16, y: u16| {
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        })
    };
    let mut a = app();
    a.go_to(Target::Tool(Tool::Timer), &mut Vec::new());
    let s = draw(&mut a, 170, 48);
    let (y, line) = s
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("NDI tools"))
        .unwrap();
    let x = line[..line.find("NDI tools").unwrap()].chars().count();
    a.handle(click(u16::try_from(x).unwrap(), u16::try_from(y).unwrap()));
    assert_eq!(a.tab(), Tab::Video);
    assert_eq!(a.video().pane(), VideoPane::NdiLaunch);
    // A click on another row only selects it.
    a.go_to(Target::Tool(Tool::Timer), &mut Vec::new());
    let s = draw(&mut a, 170, 48);
    let (y, line) = s
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("Weather "))
        .unwrap();
    let x = line[..line.find("Weather").unwrap()].chars().count();
    a.handle(click(u16::try_from(x).unwrap(), u16::try_from(y).unwrap()));
    assert_eq!(a.tab(), Tab::Tools);
    assert_eq!(a.tools().tool(), Tool::Weather);
}

#[test]
fn renders_utilities() {
    for (w, h) in [(100, 30), (170, 48), (140, 30)] {
        let mut scr = ToolsScreen::default();
        for (tool, want) in [
            (Tool::Backup, ["BACKUP", "Source", "Destination"]),
            (Tool::Search, ["SEARCH", "Pattern", "RESULTS"]),
            (Tool::Weather, ["WEATHER", "City", "REPORT"]),
            (Tool::Timer, ["TIMER", "Duration", "COUNTDOWN"]),
            (Tool::Ndi, ["NDI", "Video", "Launch"]),
        ] {
            scr.open(tool);
            let s = draw_with(w, h, |f| scr.render(f, f.area()));
            for x in want {
                assert!(s.contains(x), "{w}×{h} {tool:?} missing {x:?}\n{s}");
            }
            assert!(!s.contains("Coming soon"), "{s}");
        }
    }
    let mut scr = ToolsScreen::default();
    for tool in [Tool::Backup, Tool::Search, Tool::Weather, Tool::Timer] {
        scr.open(tool);
        for (w, h) in [(0, 0), (1, 1), (10, 3), (30, 8)] {
            draw_with(w, h, |f| scr.render(f, f.area()));
        }
    }
}

#[test]
#[ignore = "prints the utilities: cargo test -p avlt show_utils -- --ignored --nocapture"]
fn show_utils() {
    let r = runner();
    let mut scr = ToolsScreen::default();
    let ops = &mut scr.utils_mut().ops;
    ops.backup = |src, dest, stamp| {
        Ok(avlt_core::sys::model::BackupReport {
            source: src.to_path_buf(),
            destination: dest.join(format!("Show_backup_{stamp}")),
            is_file: false,
            files: 1284,
            bytes: 3_456_789_012,
            failed: vec!["D:\\Show\\locked.mov: access denied".into()],
        })
    };
    ops.search = |root, _, _| {
        Ok((0..12)
            .map(|i| avlt_core::sys::model::SearchHit {
                path: root.join(format!("Shows\\2026\\cue_{i:02}.wav")),
                is_dir: i == 3,
                size_bytes: 1_572_864 * (i + 1),
                modified_unix: Some(1_790_000_000 + i64::try_from(i).unwrap() * 3600),
            })
            .collect())
    };
    ops.user_dir = || Ok(PathBuf::from("C:\\Users\\tech"));
    ops.fetch_weather = |_| {
        Ok("Weather report: Madrid\n\n     \\  /       Partly cloudy\n   _ /\"\".-.     +18(17) °C\n     \\_(   ).   ↗ 11 km/h\n     /(___(__)  10 km\n                0.0 mm".into())
    };
    ops.weather_city = || Ok("Madrid".into());
    let print = |scr: &mut ToolsScreen| {
        for (w, h) in [(170, 48), (100, 30)] {
            println!("{}", draw_with(w, h, |f| scr.render(f, f.area())));
        }
    };
    scr.open(Tool::Backup);
    set(&mut scr.utils_mut().backup.form, SOURCE, "D:\\Show");
    set(&mut scr.utils_mut().backup.form, DEST, "E:\\Backups");
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| !s.busy());
    print(&mut scr);
    scr.open(Tool::Search);
    set(&mut scr.utils_mut().search.form, PATTERN, "cue");
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| {
        matches!(s.utils().search.state, SearchState::Done { .. })
    });
    scr.handle(key(KeyCode::Down), &mut cx(&r));
    scr.handle(key(KeyCode::Down), &mut cx(&r));
    scr.handle(key(KeyCode::Down), &mut cx(&r));
    print(&mut scr);
    scr.open(Tool::Weather);
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| {
        matches!(s.utils().weather.state, WeatherState::Done { .. })
    });
    print(&mut scr);
    scr.open(Tool::Timer);
    set(&mut scr.utils_mut().timer.form, DURATION, "1h30m");
    let t0 = Instant::now();
    scr.utils_mut().timer.start(t0);
    scr.on_tick(t0 + Duration::from_secs(1), &r);
    print(&mut scr);
    set(&mut scr.utils_mut().timer.form, DURATION, "45s");
    scr.utils_mut().timer.start(t0);
    scr.on_tick(t0 + Duration::from_secs(40), &r);
    print(&mut scr);
    scr.on_tick(t0 + Duration::from_secs(46), &r);
    print(&mut scr);
    scr.open(Tool::Ndi);
    print(&mut scr);
    let mut a = app();
    a.go_to(Target::Tool(Tool::Timer), &mut Vec::new());
    println!("{}", draw(&mut a, 100, 30));
}
