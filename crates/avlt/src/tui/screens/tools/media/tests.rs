use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use avlt_core::config::TuiConfig;
use avlt_core::media::{JobResult, MediaOp, ProbeInfo};
use avlt_core::{Error, Result};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::*;
use crate::jobs::{NoWake, Runner, Status};
use crate::tui::app::{App, Cx, Tab};
use crate::tui::event::Event;
use crate::tui::feeds::Feeds;
use crate::tui::palette::Target;
use crate::tui::screen::Screen;
use crate::tui::screens::tools::{Tool, ToolsFocus, ToolsScreen};
use crate::tui::test_util::{draw, draw_with};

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

// ---------------------------------------------------------------- doubles

fn ffmpeg_ok() -> Result<PathBuf> {
    Ok(PathBuf::from("ffmpeg"))
}

fn ffmpeg_missing() -> Result<PathBuf> {
    Err(Error::MissingTool {
        tool: "ffmpeg".into(),
        hint: "winget install Gyan.FFmpeg".into(),
    })
}

fn no_default_dir() -> Result<PathBuf> {
    Err(Error::Other("no default folder in tests".into()))
}

fn failed(input: &Path, why: &str) -> JobResult {
    JobResult {
        input: input.to_path_buf(),
        output: None,
        ok: false,
        size_bytes: None,
        error: Some(why.into()),
    }
}

/// Runs until cancelled, as ffmpeg killed by the flag.
fn blocks(_: &Path, _: &MediaOp, input: &Path, _: &Path, cancel: &AtomicBool) -> JobResult {
    let end = Instant::now() + Duration::from_secs(10);
    while !cancel.load(Ordering::Relaxed) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(2));
    }
    failed(input, "cancelled")
}

/// `a*` files convert (writing an empty output in the folder), the others fail.
fn a_ok(_: &Path, _: &MediaOp, input: &Path, dir: &Path, _: &AtomicBool) -> JobResult {
    let name = file_name(input);
    if name.starts_with('a') {
        let out = dir.join(format!("{name}.mp3"));
        std::fs::write(&out, b"").unwrap();
        JobResult {
            input: input.to_path_buf(),
            output: Some(out),
            ok: true,
            size_bytes: Some(1_572_864),
            error: None,
        }
    } else {
        failed(input, "Invalid data found when processing input")
    }
}

fn ops(
    ffmpeg: fn() -> Result<PathBuf>,
    run_job: fn(&Path, &MediaOp, &Path, &Path, &AtomicBool) -> JobResult,
) -> MediaOps {
    MediaOps {
        ffmpeg,
        out_dir: no_default_dir,
        run_job,
        probe: |_| Err(Error::Other("no probe".into())),
    }
}

/// Field `i` of the pane's form set to `v`.
fn set(pane: &mut MediaPane, i: usize, v: &str) {
    let fm = pane.form_mut();
    fm.fields[i] = fm.fields[i].clone().with_value(v);
}

/// The output folder field.
fn out_field(pane: &MediaPane) -> usize {
    pane.form().fields.len() - 1
}

/// Media opened with `ops`, the path `input` and the output folder `out`.
fn screen(ops: MediaOps, input: &Path, out: &Path) -> ToolsScreen {
    let mut scr = ToolsScreen::default();
    scr.open(Tool::Media);
    let pane = scr.media_mut();
    pane.ops = ops;
    set(pane, PATH, &input.display().to_string());
    let o = out_field(pane);
    set(pane, o, &out.display().to_string());
    scr
}

/// Polls until `done` holds (or 5 s pass); the last notice.
fn wait_until(
    scr: &mut ToolsScreen,
    r: &Runner,
    done: impl Fn(&ToolsScreen) -> bool,
) -> Option<Notice> {
    let end = Instant::now() + Duration::from_secs(5);
    let mut last = None;
    while Instant::now() < end {
        if let Some(n) = scr.poll(r) {
            last = Some(n);
        }
        if done(scr) {
            return last;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out");
}

fn states(scr: &ToolsScreen) -> Vec<&JobState> {
    scr.media().jobs.iter().map(|j| &j.state).collect()
}

fn running(s: &JobState) -> bool {
    matches!(s, JobState::Running { .. })
}

// ---------------------------------------------------------------- the form

#[test]
fn path_quotes_trimmed() {
    assert_eq!(
        clean_path("\"C:\\Show\\Música 1.wav\" "),
        PathBuf::from("C:\\Show\\Música 1.wav")
    );
    // The form reads the path (and the output folder) that way.
    let mut fm = form(OpKind::Normalize);
    fm.fields[PATH] = fm.fields[PATH]
        .clone()
        .with_value("  \"C:\\Show\\Música 1.wav\" ");
    let last = fm.fields.len() - 1;
    fm.fields[last] = fm.fields[last].clone().with_value("\"D:\\Out\"");
    assert_eq!(
        request(OpKind::Normalize, &fm),
        Ok(Request::Job(JobSpec {
            op: MediaOp::Normalize,
            input: PathBuf::from("C:\\Show\\Música 1.wav"),
            out_dir: Some(PathBuf::from("D:\\Out")),
        }))
    );
    // Only quotes is no path at all.
    fm.fields[PATH] = fm.fields[PATH].clone().with_value(" \"\" ");
    assert_eq!(request(OpKind::Normalize, &fm).unwrap_err().0, PATH);
}

#[test]
fn form_builds_every_operation() {
    let with_path = |kind| {
        let mut fm = form(kind);
        fm.fields[PATH] = fm.fields[PATH].clone().with_value("song.wav");
        fm
    };
    let job = |kind, fm: &Form| match request(kind, fm) {
        Ok(Request::Job(spec)) => spec,
        other => panic!("{kind:?}: {other:?}"),
    };
    let spec = job(OpKind::Convert, &with_path(OpKind::Convert));
    assert_eq!(
        spec.op,
        MediaOp::Convert {
            preset: Preset::Mp3,
            sample_rate: None,
            channels: None
        }
    );
    assert_eq!(spec.out_dir, None, "empty = the default folder");
    let mut fm = with_path(OpKind::Convert);
    for (i, sel) in [(OPT, 4), (OPT + 1, 2), (OPT + 2, 1)] {
        if let FieldKind::Choice { selected, .. } = &mut fm.fields[i].kind {
            *selected = sel;
        }
    }
    assert_eq!(
        job(OpKind::Convert, &fm).op,
        MediaOp::Convert {
            preset: Preset::Flac,
            sample_rate: Some(48_000),
            channels: Some(Channels::Mono)
        }
    );
    assert_eq!(
        job(OpKind::Trim, &with_path(OpKind::Trim)).op,
        MediaOp::Trim {
            start: "00:00:00".into(),
            end: None
        }
    );
    assert_eq!(
        job(OpKind::Extract, &with_path(OpKind::Extract)).op,
        MediaOp::Extract(ExtractFormat::Mp3)
    );
    assert_eq!(
        job(OpKind::Resample, &with_path(OpKind::Resample)).op,
        MediaOp::Resample(48_000)
    );
    assert_eq!(
        job(OpKind::Channels, &with_path(OpKind::Channels)).op,
        MediaOp::Channels(Channels::Stereo)
    );
    assert_eq!(
        request(OpKind::Probe, &with_path(OpKind::Probe)),
        Ok(Request::Probe(PathBuf::from("song.wav")))
    );
    // The rate names are the rates.
    assert_eq!(rate_names().len(), SAMPLE_RATES.len());
    for (name, rate) in rate_names().iter().zip(SAMPLE_RATES) {
        assert_eq!(*name, format!("{rate} Hz"));
    }
    assert!(request(OpKind::Convert, &form(OpKind::Convert)).is_err());
}

/// A folder for trim is refused by the job (the UI thread never looks at the disk): the
/// form takes it, the job fails with the reason.
#[test]
fn trim_rejects_folder() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
    let out = tempfile::tempdir().unwrap();
    let r = runner();
    let mut scr = screen(ops(ffmpeg_ok, a_ok), dir.path(), out.path());
    scr.media_mut().set_kind(OpKind::Trim);
    let req = request(OpKind::Trim, scr.media().form());
    assert!(matches!(req, Ok(Request::Job(_))), "{req:?}");
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let n = wait_until(&mut scr, &r, |s| !s.busy()).unwrap();
    assert!(n.text.contains("single file"), "{n:?}");
    let JobState::Failed(e) = &scr.media().jobs[0].state else {
        panic!("{:?}", states(&scr));
    };
    assert!(e.contains("trim takes a single file, not a folder"), "{e}");
    assert_eq!(
        std::fs::read_dir(out.path()).unwrap().count(),
        0,
        "nothing ran"
    );
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(s.contains("single file"), "{s}");
}

#[test]
fn switching_operation_keeps_path_and_options() {
    let r = runner();
    let mut pane = MediaPane::default();
    set(&mut pane, PATH, "song.wav");
    let o = out_field(&pane);
    set(&mut pane, o, "D:\\Out");
    // Preset: FLAC (type-to-jump), then Trim.
    pane.form_mut().focus = OPT;
    pane.form_key(key(KeyCode::Char('f')), &mut cx(&r));
    pane.form_mut().focus = OP;
    for _ in 0..2 {
        pane.form_key(key(KeyCode::Right), &mut cx(&r));
    }
    assert_eq!(pane.kind(), OpKind::Trim);
    assert_eq!(pane.form().text(PATH), "song.wav");
    assert_eq!(pane.form().text(out_field(&pane)), "D:\\Out");
    assert_eq!(pane.form().focus, OP);
    // Back to Convert: FLAC is still chosen.
    pane.set_kind(OpKind::Convert);
    assert_eq!(pane.form().choice(OPT), 4);
    // Probe has no output folder.
    pane.set_kind(OpKind::Probe);
    assert!(
        pane.form()
            .fields
            .iter()
            .all(|f| f.label != "Output folder")
    );
}

// ---------------------------------------------------------------- jobs

#[test]
fn empty_folder_message() {
    let input = tempfile::tempdir().unwrap();
    std::fs::write(input.path().join("notes.txt"), b"x").unwrap();
    let out = tempfile::tempdir().unwrap();
    let r = runner();
    let mut scr = screen(ops(ffmpeg_ok, a_ok), input.path(), out.path());
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let n = wait_until(&mut scr, &r, |s| !s.busy()).unwrap();
    assert!(n.text.contains("no audio or video files found"), "{n:?}");
    let JobState::Failed(e) = &scr.media().jobs[0].state else {
        panic!("{:?}", states(&scr));
    };
    assert!(e.contains("no audio or video files found"), "{e}");
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(s.contains("no audio or video files"), "{s}");
}

#[test]
fn missing_ffmpeg_hint() {
    let input = tempfile::tempdir().unwrap();
    let file = input.path().join("a.wav");
    std::fs::write(&file, b"x").unwrap();
    let r = runner();
    let mut scr = screen(ops(ffmpeg_missing, a_ok), &file, input.path());
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let n = wait_until(&mut scr, &r, |s| !s.busy()).unwrap();
    assert!(n.text.contains("winget install Gyan.FFmpeg"), "{n:?}");
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(s.contains("winget install Gyan.FFmpeg"), "{s}");
    // ffprobe missing, for Probe.
    let pane = scr.media_mut();
    pane.ops.probe = |_| {
        Err(Error::MissingTool {
            tool: "ffprobe".into(),
            hint: "winget install Gyan.FFmpeg".into(),
        })
    };
    pane.set_kind(OpKind::Probe);
    assert_eq!(pane.submit(&mut cx(&r)), Submitted::Probing);
    let n = wait_until(&mut scr, &r, |s| !s.media().probe.is_running()).unwrap();
    assert!(n.text.contains("winget install Gyan.FFmpeg"), "{n:?}");
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(
        s.contains("PROBE") && s.contains("winget install Gyan.FFmpeg"),
        "{s}"
    );
}

#[test]
fn done_report_lists_failures() {
    let input = tempfile::tempdir().unwrap();
    for name in ["a.wav", "b.wav"] {
        std::fs::write(input.path().join(name), b"x").unwrap();
    }
    let out = tempfile::tempdir().unwrap();
    let r = runner();
    let mut scr = screen(ops(ffmpeg_ok, a_ok), input.path(), out.path());
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    let n = wait_until(&mut scr, &r, |s| !s.busy()).unwrap();
    let label = format!("Convert · {}", file_name(input.path()));
    let want = format!("{label}: Done: 1 ok, 1 failed → {}", out.path().display());
    assert_eq!(n.text, want);
    assert_eq!(n.level, Some(Level::Bad));
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    for want in [
        "Done: 1 ok, 1 failed",
        "b.wav",
        "Invalid data found",
        "a.wav.mp3",
        "1.5 MB",
    ] {
        assert!(s.contains(want), "missing {want:?}\n{s}");
    }
}

#[test]
fn queue_runs_one_at_a_time() {
    let input = tempfile::tempdir().unwrap();
    let file = input.path().join("a.wav");
    std::fs::write(&file, b"x").unwrap();
    let r = runner();
    let mut scr = screen(ops(ffmpeg_ok, blocks), &file, input.path());
    let mut c = cx(&r);
    scr.handle(key(KeyCode::Enter), &mut c);
    scr.handle(key(KeyCode::Enter), &mut c);
    assert_eq!(
        scr.focus(),
        ToolsFocus::Form,
        "the form stays, to queue more"
    );
    assert_eq!(scr.media().jobs.len(), 2);
    // The first job reaches its file; the second still waits.
    wait_until(&mut scr, &r, |s| {
        matches!(&s.media().jobs[0].state, JobState::Running { total: 1, .. })
    });
    for _ in 0..20 {
        scr.poll(&r);
        std::thread::sleep(Duration::from_millis(2));
    }
    let st = states(&scr);
    assert_eq!(st.iter().filter(|s| running(s)).count(), 1, "{st:?}");
    assert_eq!(st[1], &JobState::Queued);
    assert!(scr.busy());
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(
        s.contains("QUEUE · 2") && s.contains("waiting") && s.contains("0/1"),
        "{s}"
    );
    // Cancelling the first starts the second.
    scr.media_mut().sel.select(Some(0));
    scr.media_mut().cancel_selected();
    wait_until(&mut scr, &r, |s| running(&s.media().jobs[1].state));
    assert!(matches!(
        scr.media().jobs[0].state,
        JobState::Cancelled(Some(_))
    ));
}

#[test]
fn cancel_marks_job() {
    let input = tempfile::tempdir().unwrap();
    let file = input.path().join("a.wav");
    std::fs::write(&file, b"x").unwrap();
    let r = runner();
    let mut scr = screen(ops(ffmpeg_ok, blocks), &file, input.path());
    let mut c = cx(&r);
    scr.handle(key(KeyCode::Enter), &mut c);
    scr.handle(key(KeyCode::Enter), &mut c);
    // To the queue: Esc, Tab.
    scr.handle(key(KeyCode::Esc), &mut c);
    scr.handle(key(KeyCode::Tab), &mut c);
    assert_eq!(scr.focus(), ToolsFocus::Queue);
    assert!(!scr.text_focus());
    // `x` on the waiting job (selected: the last queued) cancels it at once.
    scr.handle(
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        &mut c,
    );
    assert_eq!(scr.media().jobs[1].state, JobState::Cancelled(None));
    // `x` on the running one: it stops, then it is cancelled and nothing is busy.
    scr.handle(key(KeyCode::Up), &mut c);
    // Once it is on its file (so the cancel kills "ffmpeg").
    wait_until(&mut scr, &r, |s| {
        matches!(&s.media().jobs[0].state, JobState::Running { total: 1, .. })
    });
    scr.handle(
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        &mut c,
    );
    assert!(
        c.notice
            .as_ref()
            .is_some_and(|n| n.text == "Convert · a.wav: Cancelling…")
    );
    assert!(scr.media().jobs[0].cancelling);
    let n = wait_until(&mut scr, &r, |s| !s.busy()).unwrap();
    assert!(
        n.text
            .starts_with("Convert · a.wav: Cancelled after 1/1 → "),
        "{n:?}"
    );
    assert!(matches!(
        scr.media().jobs[0].state,
        JobState::Cancelled(Some(_))
    ));
    assert!(!scr.busy());
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    assert!(s.contains("cancelled"), "{s}");
    // Nothing left to cancel.
    scr.handle(
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE),
        &mut c,
    );
    assert!(
        c.notice
            .as_ref()
            .is_some_and(|n| n.text.starts_with("Nothing"))
    );
}

static PARTIAL_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Counts its calls; blocks on the first file until cancelled.
fn counted(f: &Path, op: &MediaOp, input: &Path, dir: &Path, cancel: &AtomicBool) -> JobResult {
    PARTIAL_CALLS.fetch_add(1, Ordering::SeqCst);
    blocks(f, op, input, dir, cancel)
}

#[test]
fn cancel_keeps_partial_report() {
    let input = tempfile::tempdir().unwrap();
    for name in ["a.wav", "b.wav", "c.wav"] {
        std::fs::write(input.path().join(name), b"x").unwrap();
    }
    let out = tempfile::tempdir().unwrap();
    let r = runner();
    let mut scr = screen(ops(ffmpeg_ok, counted), input.path(), out.path());
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| {
        matches!(&s.media().jobs[0].state, JobState::Running { total: 3, .. })
    });
    scr.media_mut().cancel_selected();
    let n = wait_until(&mut scr, &r, |s| !s.busy()).unwrap();
    assert_eq!(
        PARTIAL_CALLS.load(Ordering::SeqCst),
        1,
        "files 2 and 3 never ran"
    );
    let label = format!("Convert · {}", file_name(input.path()));
    let head = format!("Cancelled after 1/3 → {}", out.path().display());
    assert_eq!(n.text, format!("{label}: {head}"));
    let JobState::Cancelled(Some(b)) = &scr.media().jobs[0].state else {
        panic!("{:?}", states(&scr));
    };
    assert_eq!((b.total, b.cancelled), (3, true));
    assert_eq!(b.report.files.len(), 1);
    assert_eq!(b.report.files[0].input, input.path().join("a.wav"));
    let s = draw_with(170, 48, |f| scr.render(f, f.area()));
    for want in [head.as_str(), "✗ a.wav", "cancelled after 1/3"] {
        assert!(s.contains(want), "missing {want:?}\n{s}");
    }
}

#[test]
fn clear_removes_only_ended_jobs() {
    let input = tempfile::tempdir().unwrap();
    let file = input.path().join("a.wav");
    std::fs::write(&file, b"x").unwrap();
    let r = runner();
    let mut scr = screen(ops(ffmpeg_ok, a_ok), &file, input.path());
    let mut c = cx(&r);
    // One done, then a running one and two waiting; the last waiting one cancelled.
    scr.handle(key(KeyCode::Enter), &mut c);
    wait_until(&mut scr, &r, |s| !s.busy());
    scr.media_mut().ops.run_job = blocks;
    for _ in 0..3 {
        scr.handle(key(KeyCode::Enter), &mut c);
    }
    scr.media_mut().cancel_selected();
    scr.handle(key(KeyCode::Esc), &mut c);
    scr.handle(key(KeyCode::Tab), &mut c);
    scr.handle(key(KeyCode::Char('c')), &mut c);
    assert_eq!(c.notice.as_ref().unwrap().text, "Cleared 2 ended jobs");
    let st = states(&scr);
    assert_eq!(st.len(), 2, "{st:?}");
    assert!(running(st[0]) && *st[1] == JobState::Queued, "{st:?}");
    assert!(scr.media().sel.selected().is_some_and(|i| i < 2));
    scr.handle(key(KeyCode::Char('c')), &mut c);
    assert_eq!(c.notice.as_ref().unwrap().text, "No ended jobs to clear");
    assert_eq!(scr.media().jobs.len(), 2);
}

#[test]
fn a_job_that_dies_is_failed() {
    let input = tempfile::tempdir().unwrap();
    let file = input.path().join("a.wav");
    std::fs::write(&file, b"x").unwrap();
    let r = runner();
    fn panics(_: &Path, _: &MediaOp, _: &Path, _: &Path, _: &AtomicBool) -> JobResult {
        panic!("ffmpeg double panicked")
    }
    let mut scr = screen(ops(ffmpeg_ok, panics), &file, input.path());
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| !s.busy());
    assert!(
        matches!(&scr.media().jobs[0].state, JobState::Failed(e) if e.contains("unexpectedly"))
    );
}

// ---------------------------------------------------------------- probe

fn probe_info(codec: bool) -> ProbeInfo {
    ProbeInfo {
        file: "Música 1.wav".into(),
        container: Some("wav".into()),
        duration_s: Some(61.259),
        size_bytes: Some(1_572_864),
        codec: codec.then(|| "pcm_s24le".into()),
        sample_rate_hz: Some(44_100),
        channels: Some(2),
        channel_layout: Some("stereo".into()),
        bit_rate_bps: Some(320_000),
        bits_per_sample: Some(24),
    }
}

#[test]
fn probe_rows_format_as_the_cli() {
    let rows = probe_rows(&probe_info(true));
    let value = |k: &str| {
        rows.iter()
            .find(|(key, _, _)| key == k)
            .map(|(_, v, _)| v.as_str())
    };
    assert_eq!(value("Duration"), Some("00:01:01.25"));
    assert_eq!(value("Size"), Some("1.5 MB"));
    assert_eq!(value("Sample rate"), Some("44.1 kHz"));
    assert_eq!(value("Channels"), Some("2  (stereo)"));
    assert_eq!(value("Bitrate"), Some("320 kbps"));
    assert_eq!(value("Bit depth"), Some("24-bit"));
    let rows = probe_rows(&probe_info(false));
    assert!(
        rows.iter()
            .any(|(_, v, l)| v == "no audio stream found" && *l == Some(Level::Warn))
    );
    assert!(!rows.iter().any(|(k, _, _)| k == "Sample rate"));
}

#[test]
fn probe_shows_its_result() {
    let input = tempfile::tempdir().unwrap();
    let file = input.path().join("a.wav");
    std::fs::write(&file, b"x").unwrap();
    let r = runner();
    let mut scr = screen(ops(ffmpeg_ok, a_ok), &file, input.path());
    let pane = scr.media_mut();
    pane.ops.probe = |_| Ok(probe_info(true));
    pane.set_kind(OpKind::Probe);
    assert_eq!(pane.submit(&mut cx(&r)), Submitted::Probing);
    assert!(pane.jobs.is_empty() && !pane.busy(), "probe is not queued");
    wait_until(&mut scr, &r, |s| !s.media().probe.is_running());
    assert!(matches!(&scr.media().probe.status, Status::Done(_)));
    let s = draw_with(100, 30, |f| scr.render(f, f.area()));
    assert!(s.contains("00:01:01.25") && s.contains("44.1 kHz"), "{s}");
}

// ---------------------------------------------------------------- keys and drawing

fn app() -> App {
    App::with_feeds(runner(), TuiConfig::default(), false, Feeds::default())
}

#[test]
fn media_keys_are_text() {
    let mut a = app();
    a.go_to(Target::Tool(Tool::Media), &mut Vec::new());
    assert_eq!(a.tools().focus(), ToolsFocus::Form);
    assert!(a.text_focus());
    // To the path field, then global keys type into it.
    a.handle(Event::Key(key(KeyCode::Down)));
    let mut fx = Vec::new();
    for c in "q8x?r".chars() {
        fx.extend(a.handle(Event::Key(key(KeyCode::Char(c)))));
    }
    assert!(fx.is_empty(), "{fx:?}");
    assert_eq!(a.tab(), Tab::Tools);
    assert_eq!(a.tools().media().form().text(PATH), "q8x?r");
    // The queue is not a text field: `1` changes tab there.
    a.handle(Event::Key(key(KeyCode::Esc)));
    a.handle(Event::Key(key(KeyCode::Tab)));
    assert_eq!(a.tools().focus(), ToolsFocus::Queue);
    assert!(!a.text_focus());
    a.handle(Event::Key(key(KeyCode::Char('1'))));
    assert_eq!(a.tab(), Tab::Home);
}

#[test]
fn queue_focus_keys() {
    let mut scr = ToolsScreen::default();
    let r = runner();
    let mut c = cx(&r);
    scr.open(Tool::Media);
    assert_eq!(scr.screen_keys()[0], ("Enter", "run"));
    scr.handle(key(KeyCode::Esc), &mut c);
    assert_eq!(scr.focus(), ToolsFocus::List);
    scr.handle(key(KeyCode::Tab), &mut c);
    assert_eq!(scr.focus(), ToolsFocus::Queue);
    assert!(scr.screen_keys().contains(&("x", "cancel")));
    scr.handle(key(KeyCode::Enter), &mut c);
    assert_eq!(scr.focus(), ToolsFocus::Form);
    scr.handle(key(KeyCode::Esc), &mut c);
    scr.handle(key(KeyCode::Enter), &mut c);
    assert_eq!(scr.focus(), ToolsFocus::Form);
}

#[test]
fn renders_media() {
    let mut a = app();
    a.go_to(Target::Tool(Tool::Media), &mut Vec::new());
    for (w, h) in [(100, 30), (170, 48), (140, 30)] {
        let s = draw(&mut a, w, h);
        for want in [
            "MEDIA",
            "QUEUE",
            "RESULT",
            "Operation",
            "Path",
            "Output folder",
        ] {
            assert!(s.contains(want), "{w}×{h} missing {want:?}\n{s}");
        }
        assert!(!s.contains("Coming soon"), "{s}");
    }
    let mut scr = ToolsScreen::default();
    scr.open(Tool::Media);
    for (w, h) in [(0, 0), (1, 1), (10, 3), (30, 8)] {
        draw_with(w, h, |f| scr.render(f, f.area()));
    }
}

#[test]
#[ignore = "prints Media: cargo test -p avlt show_media -- --ignored --nocapture"]
fn show_media() {
    let input = tempfile::tempdir().unwrap();
    for name in ["a.wav", "b.wav"] {
        std::fs::write(input.path().join(name), b"x").unwrap();
    }
    let file = input.path().join("a.wav");
    let r = runner();
    let mut scr = screen(ops(ffmpeg_ok, a_ok), input.path(), input.path());
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| !s.busy());
    scr.media_mut().ops.run_job = blocks;
    set(scr.media_mut(), PATH, &file.display().to_string());
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    wait_until(&mut scr, &r, |s| running(&s.media().jobs[1].state));
    scr.handle(key(KeyCode::Esc), &mut cx(&r));
    scr.handle(key(KeyCode::Tab), &mut cx(&r));
    scr.handle(key(KeyCode::Home), &mut cx(&r));
    for (w, h) in [(170, 48), (100, 30)] {
        println!("{}", draw_with(w, h, |f| scr.render(f, f.area())));
    }
    let pane = scr.media_mut();
    pane.ops.probe = |_| Ok(probe_info(true));
    pane.set_kind(OpKind::Probe);
    pane.submit(&mut cx(&r));
    wait_until(&mut scr, &r, |s| !s.media().probe.is_running());
    scr.handle(key(KeyCode::Enter), &mut cx(&r));
    for (w, h) in [(170, 48), (100, 30)] {
        println!("{}", draw_with(w, h, |f| scr.render(f, f.area())));
    }
    let mut a = app();
    a.go_to(Target::Tool(Tool::Media), &mut Vec::new());
    println!("{}", draw(&mut a, 170, 48));
    println!("{}", draw(&mut a, 100, 30));
}
