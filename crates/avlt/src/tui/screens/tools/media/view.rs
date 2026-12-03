//! Drawing the Media tool: the form (with its notes), the queue and the result.

use avlt_core::media::{MediaReport, Preset, ProbeInfo};
use avlt_core::sys::format::Level;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{
    Batch, JobState, MediaJob, MediaPane, OPT, OpKind, cancelled_text, done_text, file_name, pick,
};
use crate::cli::media::{format_duration, format_size};
use crate::jobs::Status;
use crate::tui::screens::network::edit::wrap;
use crate::tui::screens::{b, dim_line, focused, s};
use crate::tui::theme::{AMBER, CYAN, DIM, FG, GREEN, MAGENTA, RED};
use crate::tui::widgets::{Field, VALUE_W, panel, progress_line, rows_lines};

/// The narrowest form panel beside the queue.
const FORM_MIN_W: usize = 46;

/// The rows of a probe, as `avlt media probe` prints them: the duration `hh:mm:ss.cc`,
/// the sample rate in kHz, the bitrate in kbps and the bit depth; without an audio
/// stream, "no audio stream found".
pub fn probe_rows(p: &ProbeInfo) -> Vec<(String, String, Option<Level>)> {
    let row = |k: &str, v: String| (k.to_string(), v, None);
    let mut rows = vec![row("File", p.file.clone())];
    if let Some(c) = &p.container {
        rows.push(row("Container", c.clone()));
    }
    if let Some(d) = p.duration_s {
        rows.push(row("Duration", format_duration(d)));
    }
    if let Some(sz) = p.size_bytes {
        rows.push(row("Size", format_size(sz)));
    }
    rows.push((String::new(), String::new(), None));
    match &p.codec {
        None => rows.push((
            "Audio".to_string(),
            "no audio stream found".to_string(),
            Some(Level::Warn),
        )),
        Some(codec) => {
            rows.push(row("Codec", codec.clone()));
            if let Some(sr) = p.sample_rate_hz {
                rows.push(row(
                    "Sample rate",
                    format!("{:.1} kHz", f64::from(sr) / 1000.0),
                ));
            }
            if let Some(ch) = p.channels {
                let layout = p
                    .channel_layout
                    .as_ref()
                    .map_or_else(String::new, |l| format!("  ({l})"));
                rows.push(row("Channels", format!("{ch}{layout}")));
            }
            if let Some(br) = p.bit_rate_bps {
                rows.push(row("Bitrate", format!("{:.0} kbps", br as f64 / 1000.0)));
            }
            if let Some(bits) = p.bits_per_sample {
                rows.push(row("Bit depth", format!("{bits}-bit")));
            }
        }
    }
    rows
}

/// `text` wrapped to `width`, each line in `color`, after `indent` spaces.
fn wrapped(text: &str, width: u16, indent: usize, color: Color) -> Vec<Line<'static>> {
    let w = usize::from(width).saturating_sub(indent).max(8);
    text.lines()
        .flat_map(|l| wrap(l, w))
        .map(|l| Line::from(s(format!("{}{l}", " ".repeat(indent)), color)))
        .collect()
}

/// A finished job: "Done: N ok, M failed → dir", then each failed file with its reason,
/// then the files written.
pub fn report_lines(r: &MediaReport, width: u16) -> Vec<Line<'static>> {
    let color = if r.failed == 0 { GREEN } else { RED };
    files_lines(&done_text(r), color, r, width)
}

/// A cancelled job: "Cancelled after N/M → dir", then the files it ran, as
/// [`report_lines`].
pub fn cancelled_lines(b: &Batch, width: u16) -> Vec<Line<'static>> {
    files_lines(&cancelled_text(b), AMBER, &b.report, width)
}

/// `head` in `color`, then the failed files with their reasons and the files written.
fn files_lines(head: &str, color: Color, r: &MediaReport, width: u16) -> Vec<Line<'static>> {
    let mut lines = wrapped(head, width, 0, color);
    let failed: Vec<_> = r.files.iter().filter(|f| !f.ok).collect();
    if !failed.is_empty() {
        lines.push(Line::default());
        for f in failed {
            lines.push(Line::from(vec![s("✗ ", RED), s(file_name(&f.input), FG)]));
            let reason = f.error.as_deref().unwrap_or("failed");
            lines.extend(wrapped(reason, width, 2, RED));
        }
    }
    let done: Vec<_> = r.files.iter().filter(|f| f.ok).collect();
    if !done.is_empty() {
        lines.push(Line::default());
        for f in done {
            let out = f.output.as_deref().map(file_name).unwrap_or_default();
            let size = f.size_bytes.map(format_size).unwrap_or_default();
            lines.push(Line::from(vec![
                s("✓ ", GREEN),
                s(file_name(&f.input), FG),
                s(format!(" → {out}  "), DIM),
                s(size, DIM),
            ]));
        }
    }
    lines
}

/// What the form panel says under the fields.
fn notes(kind: OpKind, preset: Preset) -> Vec<&'static str> {
    let mut out = match kind {
        OpKind::Convert => vec![preset.description()],
        OpKind::Normalize => vec!["Two-pass EBU R128 loudness to -23 LUFS."],
        OpKind::Trim => vec![
            "One file. Start and End: HH:MM:SS or seconds; End empty = to the end. No re-encoding.",
        ],
        OpKind::Extract => vec!["The audio track of video files; copy keeps it as is, in an .m4a."],
        OpKind::Resample | OpKind::Channels => vec![],
        OpKind::Probe => vec!["Codec, sample rate, channels and duration of a file."],
    };
    if kind != OpKind::Probe {
        if kind != OpKind::Trim {
            out.push("Path: a file, or a folder (every audio/video file under it).");
        }
        out.push("Output folder empty: <Music>\\AVLT. Existing files are never overwritten.");
    }
    out.push("Needs ffmpeg: winget install Gyan.FFmpeg");
    out
}

impl MediaPane {
    /// Draws the form beside the queue over the result, or (`stacked`) the form over the
    /// queue beside the result.
    pub fn render(
        &mut self,
        f: &mut Frame,
        area: Rect,
        form_focus: bool,
        queue_focus: bool,
        stacked: bool,
    ) {
        let (form_area, queue_area, result_area) = if stacked {
            let note_w = area.width.saturating_sub(4);
            let want = self.form_height(note_w).saturating_add(2);
            let max = area.height.saturating_mul(11) / 20;
            let [a, rest] =
                Layout::vertical([Constraint::Length(want.min(max)), Constraint::Fill(1)])
                    .areas(area);
            let [b, c] = Layout::horizontal([Constraint::Fill(1), Constraint::Fill(1)]).areas(rest);
            (a, b, c)
        } else {
            let w = self.form_width().min(area.width.saturating_mul(3) / 5);
            let [a, rest] =
                Layout::horizontal([Constraint::Length(w), Constraint::Fill(1)]).areas(area);
            let [b, c] =
                Layout::vertical([Constraint::Percentage(45), Constraint::Fill(1)]).areas(rest);
            (a, b, c)
        };
        self.render_form(f, form_area, form_focus);
        self.render_queue(f, queue_area, queue_focus);
        self.render_result(f, result_area);
    }

    /// Rows the fields (and their errors) and the notes take at `width`.
    fn form_height(&self, width: u16) -> u16 {
        let fields = self
            .form()
            .fields
            .iter()
            .map(|fl| 1 + usize::from(fl.error.is_some()))
            .sum::<usize>();
        let notes: usize = self
            .notes()
            .iter()
            .map(|n| wrap(n, usize::from(width).max(8)).len())
            .sum();
        u16::try_from(fields + 1 + notes).unwrap_or(u16::MAX)
    }

    fn notes(&self) -> Vec<&'static str> {
        let preset = pick(&Preset::ALL, self.form().choice(OPT)).unwrap_or(Preset::Mp3);
        notes(self.kind, preset)
    }

    /// The width the form needs: the marker, the longest label, the value box, the
    /// margins and the border.
    fn form_width(&self) -> u16 {
        let label = self
            .form()
            .fields
            .iter()
            .map(|fl: &Field| fl.label.chars().count())
            .max()
            .unwrap_or(0);
        let need = 4 + 2 + label + 2 + usize::from(VALUE_W);
        u16::try_from(need.max(FORM_MIN_W)).unwrap_or(u16::MAX)
    }

    fn render_form(&mut self, f: &mut Frame, area: Rect, focus: bool) {
        let hint = if focus {
            "Enter run · Esc list"
        } else {
            "Enter edit"
        };
        let blk = focused(panel("MEDIA", MAGENTA, Some(hint)), focus);
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.form_area = area;
        let fields = self
            .form()
            .fields
            .iter()
            .map(|fl| 1 + u16::from(fl.error.is_some()))
            .sum::<u16>();
        let [body, notes_area] =
            Layout::vertical([Constraint::Length(fields), Constraint::Fill(1)]).areas(inner);
        self.form_mut().render_focused(f, body, focus);
        let mut lines = vec![Line::default()];
        for n in self.notes() {
            lines.extend(wrapped(n, notes_area.width, 0, DIM));
        }
        f.render_widget(Paragraph::new(lines), notes_area);
    }

    fn render_queue(&mut self, f: &mut Frame, area: Rect, focus: bool) {
        let hint = focus.then_some("x cancel · c clear · Enter form");
        let active = self.jobs.iter().filter(|j| j.active()).count();
        let title = if active > 0 {
            format!("QUEUE · {active}")
        } else {
            "QUEUE".to_string()
        };
        let blk = focused(panel(&title, CYAN, hint), focus);
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.queue_area = area;
        self.queue_rows.clear();
        if self.jobs.is_empty() {
            let lines = wrapped(
                "No jobs. Enter in the form queues one; they run one at a time.",
                inner.width,
                0,
                DIM,
            );
            f.render_widget(Paragraph::new(lines), inner);
            return;
        }
        self.sel.clamp(self.jobs.len());
        let rows = usize::from(inner.height / 2).max(1);
        self.sel.scroll_into_view(rows);
        let sel = self.sel.selected();
        for (row, (i, job)) in self
            .jobs
            .iter()
            .enumerate()
            .skip(self.sel.offset())
            .take(rows)
            .enumerate()
        {
            let y = inner.y + u16::try_from(row * 2).unwrap_or(0);
            if y >= inner.bottom() {
                break;
            }
            let h = (inner.bottom() - y).min(2);
            let at = Rect::new(inner.x, y, inner.width, h);
            self.queue_rows.push((at, i));
            let lines = job_lines(job, sel == Some(i) && focus, sel == Some(i), inner.width);
            f.render_widget(Paragraph::new(lines), at);
        }
    }

    fn render_result(&mut self, f: &mut Frame, area: Rect) {
        let probe = self.kind == OpKind::Probe;
        let blk = panel(
            if probe { "PROBE" } else { "RESULT" },
            MAGENTA,
            Some("PgUp/PgDn scroll"),
        );
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        let lines = if probe {
            self.probe_lines(inner.width)
        } else {
            self.job_result_lines(inner.width)
        };
        self.result.set_lines(lines);
        self.result.render(f, inner);
    }

    fn probe_lines(&self, width: u16) -> Vec<Line<'static>> {
        match &self.probe.status {
            Status::Idle => vec![dim_line("Enter probes the file.")],
            Status::Running { .. } => vec![Line::from(s("Probing…", CYAN))],
            Status::Done(p) => rows_lines(&[], &probe_rows(p), width),
            Status::Failed(e) => wrapped(e, width, 0, RED),
        }
    }

    fn job_result_lines(&self, width: u16) -> Vec<Line<'static>> {
        let Some(job) = self.sel.selected().and_then(|i| self.jobs.get(i)) else {
            return wrapped("The result of the selected job shows here.", width, 0, DIM);
        };
        let mut lines = vec![Line::from(b(job.label.clone(), FG)), Line::default()];
        match &job.state {
            JobState::Queued => lines.push(dim_line("Waiting for the jobs before it.")),
            JobState::Running { done, total, note } => {
                lines.push(progress_line(
                    usize::try_from(*done).unwrap_or(usize::MAX),
                    usize::try_from(*total).unwrap_or(usize::MAX),
                    note,
                    width,
                ));
                if job.cancelling {
                    lines.push(Line::from(s("Cancelling…", AMBER)));
                }
            }
            JobState::Done(r) => lines.extend(report_lines(r, width)),
            JobState::Failed(e) => lines.extend(wrapped(e, width, 0, RED)),
            JobState::Cancelled(Some(b)) => {
                lines.extend(cancelled_lines(b, width));
                lines.push(Line::default());
                lines.extend(wrapped(
                    "The files after the cancel never ran; a partial output is removed.",
                    width,
                    0,
                    DIM,
                ));
            }
            JobState::Cancelled(None) => {
                lines.extend(wrapped("Cancelled before any file ran.", width, 0, DIM))
            }
        }
        lines
    }
}

/// A job in the queue: its state and label, then its progress or outcome.
fn job_lines(job: &MediaJob, marked: bool, selected: bool, width: u16) -> Vec<Line<'static>> {
    let (glyph, color) = match &job.state {
        JobState::Queued => ("·", DIM),
        JobState::Running { .. } if job.cancelling => ("■", AMBER),
        JobState::Running { .. } => ("▶", CYAN),
        JobState::Done(r) if r.failed == 0 => ("✓", GREEN),
        JobState::Done(_) => ("!", AMBER),
        JobState::Failed(_) => ("✗", RED),
        JobState::Cancelled(_) => ("–", DIM),
    };
    let label_style = if selected {
        Style::new().fg(FG).bold()
    } else {
        Style::new().fg(DIM)
    };
    let first = Line::from(vec![
        s(if marked { "▸ " } else { "  " }, CYAN),
        s(format!("{glyph} "), color),
        Span::styled(job.label.clone(), label_style),
    ]);
    let pad = "    ";
    let w = width.saturating_sub(4);
    let second = match &job.state {
        JobState::Queued => Line::from(vec![s(pad, DIM), s("waiting", DIM)]),
        JobState::Running { done, total, note } => {
            let note = if job.cancelling {
                "cancelling…"
            } else if *total == 0 {
                "starting…"
            } else {
                note.as_str()
            };
            let mut l = progress_line(
                usize::try_from(*done).unwrap_or(usize::MAX),
                usize::try_from(*total).unwrap_or(usize::MAX),
                note,
                w,
            );
            l.spans.insert(0, s(pad, DIM));
            l
        }
        JobState::Done(r) => Line::from(vec![
            s(pad, DIM),
            s(format!("{} ok, {} failed", r.ok, r.failed), color),
        ]),
        JobState::Failed(e) => {
            let first = e.lines().next().unwrap_or_default().to_string();
            Line::from(vec![s(pad, DIM), s(first, RED)])
        }
        JobState::Cancelled(None) => Line::from(vec![s(pad, DIM), s("cancelled", DIM)]),
        JobState::Cancelled(Some(b)) => Line::from(vec![
            s(pad, DIM),
            s(
                format!("cancelled after {}/{}", b.report.files.len(), b.total),
                DIM,
            ),
        ]),
    };
    vec![first, second]
}
