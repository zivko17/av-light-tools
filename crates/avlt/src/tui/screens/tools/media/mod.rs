//! Tools → Media: the audio toolkit of `avlt media` (convert, normalize, trim, extract,
//! resample, channels, probe) as a form, a job queue and the results.
//!
//! - The form: the operation, the path (a file, or a folder for every audio/video file
//!   under it; the quotes and blanks a dropped file brings are removed), the options of
//!   the operation and the output folder (empty: `<Music>\AVLT`, or
//!   `_OUTPUT` when portable). Each operation keeps its own options; the path and the
//!   output folder follow from one to the other.
//! - `Enter` validates (an error marks its field) and puts a job in the queue. The queue
//!   runs one job at a time, never two at once; each job shows its progress (files done,
//!   the file being processed). `x` cancels the selected job: a waiting one at once, the
//!   running one by killing ffmpeg (`run_job` discards its partial output), and the next
//!   job starts only once it has stopped.
//! - A finished job shows "Done: N ok, M failed → dir" and each failed file with its
//!   reason. Outputs never overwrite a file (`run_job` picks a new name).
//! - Probe runs at once (not queued) and shows the duration, kHz, kbps and bits, or
//!   "no audio stream found".
//!
//! [`MediaPane::busy`] is `true` while a job waits or runs, so quitting asks first. What
//! the pane calls on the system is in [`MediaOps`], so tests run the queue on doubles.

mod view;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

use avlt_core::media::{
    self, Channels, ExtractFormat, JobResult, MediaOp, MediaReport, Preset, ProbeInfo, SAMPLE_RATES,
};
use avlt_core::sys::format::Level;
use avlt_core::{Error, Result};
use avlt_platform::media as pmedia;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use crate::jobs::{Job, Msg, Runner, Sender, Task};
use crate::tui::app::{Cx, Notice};
use crate::tui::screens::system::{finished, run};
use crate::tui::widgets::{Field, FieldKind, Form, FormOutcome, ListState, ScrollText};

#[cfg(test)]
use view::probe_rows;

/// The operation field (every form).
pub const OP: usize = 0;
/// The path field (every form).
pub const PATH: usize = 1;
/// The first option field.
const OPT: usize = 2;

/// The operations, in the order the form offers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpKind {
    Convert,
    Normalize,
    Trim,
    Extract,
    Resample,
    Channels,
    Probe,
}

impl OpKind {
    pub const ALL: [OpKind; 7] = [
        OpKind::Convert,
        OpKind::Normalize,
        OpKind::Trim,
        OpKind::Extract,
        OpKind::Resample,
        OpKind::Channels,
        OpKind::Probe,
    ];

    pub fn title(self) -> &'static str {
        match self {
            OpKind::Convert => "Convert",
            OpKind::Normalize => "Normalize (-23 LUFS)",
            OpKind::Trim => "Trim",
            OpKind::Extract => "Extract audio",
            OpKind::Resample => "Resample",
            OpKind::Channels => "Mono / stereo",
            OpKind::Probe => "Probe",
        }
    }

    fn index(self) -> usize {
        OpKind::ALL.iter().position(|&k| k == self).unwrap_or(0)
    }
}

/// The names of the Rate choices: [`SAMPLE_RATES`] as `48000 Hz`.
fn rate_names() -> Vec<&'static str> {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES
        .get_or_init(|| SAMPLE_RATES.iter().map(|r| format!("{r} Hz")).collect())
        .iter()
        .map(String::as_str)
        .collect()
}

/// Option `i` of `all`; `None` past the end.
fn pick<T: Copy>(all: &[T], i: usize) -> Option<T> {
    all.get(i).copied()
}
const EXTRACT_FORMATS: [ExtractFormat; 4] = [
    ExtractFormat::Mp3,
    ExtractFormat::Flac,
    ExtractFormat::Wav,
    ExtractFormat::Copy,
];
const LAYOUTS: [Channels; 2] = [Channels::Mono, Channels::Stereo];

/// A choice field with option `selected` chosen.
fn choice(label: &'static str, options: Vec<&'static str>, selected: usize) -> Field {
    let mut f = Field::choice(label, options);
    if let FieldKind::Choice { selected: s, .. } = &mut f.kind {
        *s = selected;
    }
    f
}

/// The form of `kind` with its defaults: the operation, the path, the options and
/// (but for Probe) the output folder.
pub fn form(kind: OpKind) -> Form {
    let mut fields = vec![
        choice(
            "Operation",
            OpKind::ALL.map(OpKind::title).to_vec(),
            kind.index(),
        ),
        Field::text("Path"),
    ];
    match kind {
        OpKind::Convert => {
            fields.push(choice("Preset", Preset::ALL.map(Preset::label).to_vec(), 0));
            let mut rates = vec!["keep"];
            rates.extend(rate_names());
            fields.push(choice("Sample rate", rates, 0));
            fields.push(choice("Channels", vec!["keep", "mono", "stereo"], 0));
        }
        OpKind::Trim => {
            fields.push(Field::text("Start").with_value("00:00:00"));
            fields.push(Field::text("End"));
        }
        OpKind::Extract => {
            fields.push(choice(
                "Format",
                EXTRACT_FORMATS.map(|f| f.name()).to_vec(),
                0,
            ));
        }
        OpKind::Resample => {
            let at = SAMPLE_RATES.iter().position(|&r| r == 48_000).unwrap_or(0);
            fields.push(choice("Rate", rate_names(), at));
        }
        OpKind::Channels => {
            fields.push(choice("Layout", LAYOUTS.map(Channels::name).to_vec(), 1));
        }
        OpKind::Normalize | OpKind::Probe => {}
    }
    if kind != OpKind::Probe {
        fields.push(Field::text("Output folder"));
    }
    Form::new(fields)
}

/// A typed path as a path: blanks and the double quotes around it removed (Windows
/// Terminal quotes a dropped file).
pub fn clean_path(text: &str) -> PathBuf {
    media::strip_quotes(Path::new(text))
}

/// A queued operation: what to run on which input, and where to write.
#[derive(Debug, Clone, PartialEq)]
pub struct JobSpec {
    pub op: MediaOp,
    pub input: PathBuf,
    /// `None`: the default folder, looked up on the runner.
    pub out_dir: Option<PathBuf>,
}

/// What `Enter` asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Job(JobSpec),
    Probe(PathBuf),
}

/// The form of `kind` read as a request, validated as the CLI does; an error names the
/// field it belongs to.
pub fn request(kind: OpKind, form: &Form) -> std::result::Result<Request, (usize, String)> {
    let raw = form.text(PATH);
    if raw.trim().trim_matches('"').trim().is_empty() {
        return Err((PATH, "choose an input file or folder".to_string()));
    }
    let input = clean_path(raw);
    let bad = |i: usize| move || (i, "not one of the options".to_string());
    let op = match kind {
        OpKind::Probe => return Ok(Request::Probe(input)),
        OpKind::Convert => MediaOp::Convert {
            preset: pick(&Preset::ALL, form.choice(OPT)).ok_or_else(bad(OPT))?,
            sample_rate: form
                .choice(OPT + 1)
                .checked_sub(1)
                .and_then(|i| SAMPLE_RATES.get(i).copied()),
            channels: form
                .choice(OPT + 2)
                .checked_sub(1)
                .and_then(|i| LAYOUTS.get(i).copied()),
        },
        OpKind::Normalize => MediaOp::Normalize,
        OpKind::Trim => {
            // A folder is refused by the job (`run_batch`): no disk access on the UI thread,
            // where an unreachable network path would freeze it.
            let start = form.text(OPT).trim();
            let end = form.text(OPT + 1).trim();
            MediaOp::Trim {
                start: if start.is_empty() { "00:00:00" } else { start }.to_string(),
                end: (!end.is_empty()).then(|| end.to_string()),
            }
        }
        OpKind::Extract => {
            MediaOp::Extract(pick(&EXTRACT_FORMATS, form.choice(OPT)).ok_or_else(bad(OPT))?)
        }
        OpKind::Resample => {
            MediaOp::Resample(pick(&SAMPLE_RATES, form.choice(OPT)).ok_or_else(bad(OPT))?)
        }
        OpKind::Channels => {
            MediaOp::Channels(pick(&LAYOUTS, form.choice(OPT)).ok_or_else(bad(OPT))?)
        }
    };
    let out = form.text(form.fields.len().saturating_sub(1));
    let out_dir = (!out.trim().trim_matches('"').trim().is_empty()).then(|| clean_path(out));
    Ok(Request::Job(JobSpec { op, input, out_dir }))
}

/// What the pane calls on the system. [`MediaOps::system`] in the app; tests swap in
/// doubles (and [`Default`] is inert in tests, so none runs ffmpeg).
#[derive(Clone, Copy)]
pub struct MediaOps {
    pub ffmpeg: fn() -> Result<PathBuf>,
    /// The default output folder.
    pub out_dir: fn() -> Result<PathBuf>,
    /// One file: ffmpeg, the operation, the input, the output folder, the cancel flag.
    pub run_job: fn(&Path, &MediaOp, &Path, &Path, &AtomicBool) -> JobResult,
    pub probe: fn(&Path) -> Result<ProbeInfo>,
}

impl MediaOps {
    /// The real ones: ffmpeg / ffprobe and the Music known folder.
    #[cfg_attr(test, allow(dead_code))]
    pub fn system() -> MediaOps {
        MediaOps {
            ffmpeg: pmedia::ffmpeg,
            out_dir: || crate::cli::env::output_dir(avlt_platform::paths::KnownFolder::Music),
            run_job: |ffmpeg, op, input, dir, cancel| {
                pmedia::run_job(ffmpeg, op, input, dir, cancel, &mut |_| {})
            },
            probe: pmedia::probe,
        }
    }
}

impl Default for MediaOps {
    #[cfg(not(test))]
    fn default() -> Self {
        MediaOps::system()
    }

    /// Nothing reaches ffmpeg from a test that forgot its doubles.
    #[cfg(test)]
    fn default() -> Self {
        fn no<T>() -> Result<T> {
            Err(Error::Other("not in tests".into()))
        }
        MediaOps {
            ffmpeg: no,
            out_dir: no,
            run_job: |_, _, input, _, _| JobResult {
                input: input.to_path_buf(),
                output: None,
                ok: false,
                size_bytes: None,
                error: Some("not in tests".into()),
            },
            probe: |_| no(),
        }
    }
}

/// The file name of `path`, for progress and the report.
pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// What a job ends with: the report of the files it ran, out of `total`, and whether
/// it was cancelled (then the files after the cancel never ran).
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub report: MediaReport,
    pub total: usize,
    pub cancelled: bool,
}

/// One job, on the runner: refuse a folder for trim, find ffmpeg, expand the input, pick and
/// create the output folder, then each file in turn (checking the cancel flag before
/// each), posting the progress. A cancel stops before the next file and keeps the
/// results so far; one before the first file (or a setup error) is an error.
pub fn run_batch(ops: MediaOps, spec: &JobSpec, tx: &Sender<Msg<Batch>>) -> Result<Batch> {
    if matches!(spec.op, MediaOp::Trim { .. }) && spec.input.is_dir() {
        return Err(Error::Other(
            "trim takes a single file, not a folder".into(),
        ));
    }
    let ffmpeg = (ops.ffmpeg)()?;
    let inputs = media::collect_inputs(&spec.input)?;
    let dir = match &spec.out_dir {
        Some(d) => d.clone(),
        None => (ops.out_dir)()?,
    };
    std::fs::create_dir_all(&dir)?;
    let total = u64::try_from(inputs.len()).unwrap_or(u64::MAX);
    let mut results = Vec::with_capacity(inputs.len());
    for (i, file) in inputs.iter().enumerate() {
        if tx.cancelled() {
            break;
        }
        tx.send(Msg::Progress {
            done: u64::try_from(i).unwrap_or(u64::MAX),
            total,
            note: file_name(file),
        });
        results.push((ops.run_job)(
            &ffmpeg,
            &spec.op,
            file,
            &dir,
            tx.cancel_flag(),
        ));
    }
    let cancelled = tx.cancelled();
    if cancelled && results.is_empty() {
        return Err(Error::Other("cancelled".into()));
    }
    Ok(Batch {
        report: MediaReport::new(spec.op.operation(), &dir, results),
        total: inputs.len(),
        cancelled,
    })
}

/// Where a job stands.
#[derive(Debug, Clone, PartialEq)]
pub enum JobState {
    Queued,
    /// `done` files of `total`, `note` the one being processed.
    Running {
        done: u64,
        total: u64,
        note: String,
    },
    Done(MediaReport),
    Failed(String),
    /// With the files it ran before the cancel, if any.
    Cancelled(Option<Batch>),
}

/// A job of the queue.
pub struct MediaJob {
    /// `Convert · song.wav`.
    pub label: String,
    pub spec: JobSpec,
    pub state: JobState,
    /// `x` was pressed while it ran: it is stopping.
    pub cancelling: bool,
    job: Option<Job<Msg<Batch>>>,
}

impl MediaJob {
    /// Waiting or running: quitting would cut it short.
    pub fn active(&self) -> bool {
        matches!(self.state, JobState::Queued | JobState::Running { .. })
    }
}

/// What `Enter` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Submitted {
    Queued,
    Probing,
    /// A field has an error (it is focused).
    Invalid,
}

/// The Media tool: a form per operation, the queue, the probe and the result panel.
pub struct MediaPane {
    kind: OpKind,
    forms: Vec<Form>,
    pub ops: MediaOps,
    pub jobs: Vec<MediaJob>,
    pub sel: ListState,
    pub probe: Task<ProbeInfo>,
    /// The result panel (rebuilt on every draw).
    result: ScrollText,
    /// Where the form, the queue rows and the result were drawn, for the mouse.
    form_area: Rect,
    queue_area: Rect,
    queue_rows: Vec<(Rect, usize)>,
}

impl Default for MediaPane {
    fn default() -> Self {
        MediaPane {
            kind: OpKind::Convert,
            forms: OpKind::ALL.into_iter().map(form).collect(),
            ops: MediaOps::default(),
            jobs: Vec::new(),
            sel: ListState::default(),
            probe: Task::default(),
            result: ScrollText::default(),
            form_area: Rect::default(),
            queue_area: Rect::default(),
            queue_rows: Vec::new(),
        }
    }
}

/// A notice in `level`.
fn notice(text: impl Into<String>, level: Option<Level>) -> Notice {
    Notice {
        text: text.into(),
        level,
    }
}

/// The line a finished job leaves: `Done: 2 ok, 1 failed → D:\Out`.
pub fn done_text(r: &MediaReport) -> String {
    format!(
        "Done: {} ok, {} failed → {}",
        r.ok,
        r.failed,
        r.output_dir.display()
    )
}

/// The line a cancelled job leaves: `Cancelled after 1/3 → D:\Out`.
pub fn cancelled_text(b: &Batch) -> String {
    format!(
        "Cancelled after {}/{} → {}",
        b.report.files.len(),
        b.total,
        b.report.output_dir.display()
    )
}

impl MediaPane {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn kind(&self) -> OpKind {
        self.kind
    }

    /// The form of the operation shown.
    pub fn form(&self) -> &Form {
        &self.forms[self.kind.index()]
    }

    pub fn form_mut(&mut self) -> &mut Form {
        &mut self.forms[self.kind.index()]
    }

    /// Shows `kind`'s form; the path and the output folder come along, and the focus
    /// stays on the operation.
    pub fn set_kind(&mut self, kind: OpKind) {
        if kind == self.kind {
            return;
        }
        let path = self.form().text(PATH).to_string();
        let out = self.out_text().map(str::to_string);
        self.kind = kind;
        let fm = self.form_mut();
        fm.fields[PATH] = fm.fields[PATH].clone().with_value(&path);
        if let (Some(out), Some(last)) = (out, kind_out(kind, fm.fields.len())) {
            fm.fields[last] = fm.fields[last].clone().with_value(&out);
        }
        if let Some(FieldKind::Choice { selected, .. }) = fm.fields.get_mut(OP).map(|f| &mut f.kind)
        {
            *selected = kind.index();
        }
        fm.focus = OP;
    }

    /// The output folder typed, when the form has one.
    fn out_text(&self) -> Option<&str> {
        kind_out(self.kind, self.form().fields.len()).map(|i| self.form().text(i))
    }

    /// A job waits or runs.
    pub fn busy(&self) -> bool {
        self.jobs.iter().any(MediaJob::active)
    }

    /// A key for the form; `Ignored` when the form had no use for it. Changing the
    /// operation shows its form; `Enter` submits.
    pub fn form_key(&mut self, key: KeyEvent, cx: &mut Cx) -> FormOutcome {
        match self.form_mut().handle(key) {
            FormOutcome::Changed => {
                if let Some(picked) = pick(&OpKind::ALL, self.form().choice(OP)) {
                    self.set_kind(picked);
                }
                FormOutcome::Changed
            }
            FormOutcome::Submit => {
                self.submit(cx);
                FormOutcome::Submit
            }
            FormOutcome::Ignored => FormOutcome::Ignored,
        }
    }

    /// `Enter`: validates, then queues a job (started at once when the queue is idle)
    /// or runs the probe.
    pub fn submit(&mut self, cx: &mut Cx) -> Submitted {
        for i in 0..self.form().fields.len() {
            self.form_mut().set_error(i, None);
        }
        match request(self.kind, self.form()) {
            Err((i, msg)) => {
                let fm = self.form_mut();
                fm.set_error(i, Some(msg));
                fm.focus = i;
                Submitted::Invalid
            }
            Ok(Request::Probe(path)) => {
                let probe = self.ops.probe;
                self.probe.start(run(cx.runner, move |_| probe(&path)));
                Submitted::Probing
            }
            Ok(Request::Job(spec)) => {
                let target = if spec.input.as_os_str().is_empty() {
                    String::new()
                } else {
                    file_name(&spec.input)
                };
                self.jobs.push(MediaJob {
                    label: format!("{} · {target}", self.kind.title()),
                    spec,
                    state: JobState::Queued,
                    cancelling: false,
                    job: None,
                });
                self.sel.select(Some(self.jobs.len() - 1));
                self.start_next(cx.runner);
                cx.notice = Some(notice(
                    format!(
                        "Queued: {}",
                        self.jobs.last().map_or("", |j| j.label.as_str())
                    ),
                    None,
                ));
                Submitted::Queued
            }
        }
    }

    /// Starts the first waiting job unless one runs.
    fn start_next(&mut self, runner: &Runner) {
        if self
            .jobs
            .iter()
            .any(|j| matches!(j.state, JobState::Running { .. }))
        {
            return;
        }
        let Some(job) = self.jobs.iter_mut().find(|j| j.state == JobState::Queued) else {
            return;
        };
        let ops = self.ops;
        let spec = job.spec.clone();
        job.job = Some(run(runner, move |tx| run_batch(ops, &spec, tx)));
        job.state = JobState::Running {
            done: 0,
            total: 0,
            note: String::new(),
        };
    }

    /// Brings the jobs' messages in and starts the next job when one ended; the notice
    /// of a job that ended (or of a failed probe).
    pub fn poll(&mut self, runner: &Runner) -> Option<Notice> {
        let mut out = None;
        for job in &mut self.jobs {
            let Some(handle) = &job.job else {
                continue;
            };
            let (msgs, ended) = handle.drain_ended();
            let mut result = None;
            for m in msgs {
                match m {
                    Msg::Progress { done, total, note } => {
                        job.state = JobState::Running { done, total, note };
                    }
                    Msg::Finished(r) => result = Some(r),
                }
            }
            let result = match (result, ended) {
                (Some(r), _) => r,
                (None, true) => Err("the job stopped unexpectedly".to_string()),
                (None, false) => continue,
            };
            job.job = None;
            let label = &job.label;
            let (state, n) = match result {
                Err(_) if job.cancelling => (
                    JobState::Cancelled(None),
                    notice(format!("{label}: Cancelled"), None),
                ),
                Ok(b) if b.cancelled => {
                    let n = notice(format!("{label}: {}", cancelled_text(&b)), None);
                    (JobState::Cancelled(Some(b)), n)
                }
                Ok(Batch { report: r, .. }) => {
                    let level = if r.failed == 0 {
                        Level::Good
                    } else {
                        Level::Bad
                    };
                    let n = notice(format!("{label}: {}", done_text(&r)), Some(level));
                    (JobState::Done(r), n)
                }
                Err(e) => {
                    let n = notice(format!("{label}: {e}"), Some(Level::Bad));
                    (JobState::Failed(e), n)
                }
            };
            job.state = state;
            out = Some(n);
        }
        self.start_next(runner);
        if let Some(Err(e)) = finished(&mut self.probe) {
            out = Some(notice(format!("Probe: {e}"), Some(Level::Bad)));
        }
        out
    }

    /// `x`: cancels the selected job. A waiting one is cancelled at once; the running
    /// one is told to stop (ffmpeg is killed) and is cancelled once it has.
    pub fn cancel_selected(&mut self) -> Option<Notice> {
        let job = self.sel.selected().and_then(|i| self.jobs.get_mut(i))?;
        match job.state {
            JobState::Queued => {
                job.state = JobState::Cancelled(None);
                Some(notice(format!("{}: Cancelled", job.label), None))
            }
            JobState::Running { .. } if !job.cancelling => {
                job.cancelling = true;
                if let Some(h) = &job.job {
                    h.cancel();
                }
                Some(notice(format!("{}: Cancelling…", job.label), None))
            }
            _ => Some(notice("Nothing to cancel: the job has ended", None)),
        }
    }

    /// `c`: removes the jobs that have ended (done, failed, cancelled); waiting and
    /// running ones stay.
    pub fn clear_ended(&mut self) -> Notice {
        let sel = self.sel.selected().filter(|&i| i < self.jobs.len());
        let kept_before = |end: usize| self.jobs[..end].iter().filter(|j| j.active()).count();
        // The selection follows its job when it stays, else the next one kept.
        let new_sel = sel.map(kept_before);
        let before = self.jobs.len();
        self.jobs.retain(MediaJob::active);
        let removed = before - self.jobs.len();
        self.sel.select(new_sel);
        self.sel.clamp(self.jobs.len());
        let text = match removed {
            0 => "No ended jobs to clear".to_string(),
            1 => "Cleared 1 ended job".to_string(),
            n => format!("Cleared {n} ended jobs"),
        };
        notice(text, None)
    }

    /// The queue's keys: `↑↓` (and `Home`/`End`) the job, `x` cancel, `c` clear the
    /// ended jobs, `PgUp`/`PgDn` scroll the result; `true` when used.
    pub fn queue_key(&mut self, key: KeyEvent, cx: &mut Cx) -> bool {
        let n = self.jobs.len();
        match key.code {
            KeyCode::Up => self.sel.select_prev(n),
            KeyCode::Down => self.sel.select_next(n),
            KeyCode::Home => self.sel.select_home(n),
            KeyCode::End => self.sel.select_end(n),
            KeyCode::Char('x') => cx.notice = self.cancel_selected(),
            KeyCode::Char('c') => cx.notice = Some(self.clear_ended()),
            KeyCode::PageUp | KeyCode::PageDown => {
                self.result.handle(key);
            }
            _ => return false,
        }
        true
    }

    /// `PgUp`/`PgDn` scroll the result.
    pub fn scroll_key(&mut self, key: KeyEvent) -> bool {
        self.result.handle(key)
    }

    /// Where a click landed.
    pub fn on_mouse(&mut self, m: MouseEvent) -> Option<MediaClick> {
        self.result.on_mouse(m);
        let at = Position::new(m.column, m.row);
        let click = m.kind == MouseEventKind::Down(MouseButton::Left);
        if self.form_area.contains(at) {
            self.form_mut().on_mouse(m);
            return click.then_some(MediaClick::Form);
        }
        if self.queue_area.contains(at) {
            match m.kind {
                MouseEventKind::ScrollDown => self.sel.select_next(self.jobs.len()),
                MouseEventKind::ScrollUp => self.sel.select_prev(self.jobs.len()),
                _ => {}
            }
            if click {
                if let Some(&(_, i)) = self.queue_rows.iter().find(|(r, _)| r.contains(at)) {
                    self.sel.select(Some(i));
                }
                return Some(MediaClick::Queue);
            }
        }
        None
    }
}

/// What a click on the pane focuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaClick {
    Form,
    Queue,
}

/// The output folder field of `kind`'s form of `len` fields (none for Probe).
fn kind_out(kind: OpKind, len: usize) -> Option<usize> {
    (kind != OpKind::Probe).then(|| len.saturating_sub(1))
}

#[cfg(test)]
mod tests;
