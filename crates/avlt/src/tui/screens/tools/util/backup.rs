//! Tools → Backup (Backup.ps1 / `avlt util backup`): a file or folder copied into
//! `<Destination>/<name>_backup_<yyyy-MM-dd_HH-mm>`. The copy never overwrites
//! (`fsops::backup` picks a new folder name when that one exists).

use std::path::PathBuf;

use avlt_core::sys::format::Level;
use avlt_core::sys::model::BackupReport;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::layout::{Margin, Rect};
use ratatui::text::Line;

use super::{
    OneShot, UtilOps, form_click, form_hint, notice, render_form, size_text, split, typed_path,
    wrapped,
};
use crate::tui::app::{Cx, Notice};
use crate::tui::screens::system::run;
use crate::tui::screens::tools::ToolsFocus;
use crate::tui::screens::{b, dim_line, s};
use crate::tui::theme::{AMBER, CYAN, DIM, FG, GREEN, MAGENTA, RED};
use crate::tui::widgets::{Field, Form, FormOutcome, ScrollText, panel, rows_lines};

/// The source field.
pub const SOURCE: usize = 0;
/// The destination field.
pub const DEST: usize = 1;

const NOTES: &[&str] = &[
    "Copies the source into a new <name>_backup_<yyyy-MM-dd_HH-mm> folder in the destination (created if missing).",
    "Nothing is ever overwritten. The quotes around a dropped path are removed.",
];

/// Where the backup stands.
#[derive(Debug, Clone, PartialEq)]
pub enum BackupState {
    Idle,
    Copying { source: PathBuf, dest: PathBuf },
    Done(BackupReport),
    Failed(String),
}

pub struct BackupPane {
    pub form: Form,
    pub state: BackupState,
    job: OneShot<BackupReport>,
    result: ScrollText,
    form_area: Rect,
}

impl Default for BackupPane {
    fn default() -> Self {
        BackupPane {
            form: Form::new(vec![Field::text("Source"), Field::text("Destination")]),
            state: BackupState::Idle,
            job: OneShot::default(),
            result: ScrollText::default(),
            form_area: Rect::default(),
        }
    }
}

impl BackupPane {
    pub fn busy(&self) -> bool {
        matches!(self.state, BackupState::Copying { .. })
    }

    pub fn handle(&mut self, key: KeyEvent, focus: &mut ToolsFocus, ops: &UtilOps, cx: &mut Cx) {
        match self.form.handle(key) {
            FormOutcome::Submit => self.submit(ops, cx),
            FormOutcome::Changed => {}
            FormOutcome::Ignored => match key.code {
                KeyCode::Esc => *focus = ToolsFocus::List,
                KeyCode::PageUp | KeyCode::PageDown => {
                    self.result.handle(key);
                }
                _ => {}
            },
        }
    }

    /// `Enter`: both paths are needed; the copy runs on the runner.
    pub fn submit(&mut self, ops: &UtilOps, cx: &mut Cx) {
        if self.busy() {
            cx.notice = Some(notice("A backup is already copying", None));
            return;
        }
        self.form.set_error(SOURCE, None);
        self.form.set_error(DEST, None);
        let Some(source) = typed_path(self.form.text(SOURCE)) else {
            return self.invalid(SOURCE, "choose a file or folder to back up");
        };
        let Some(dest) = typed_path(self.form.text(DEST)) else {
            return self.invalid(DEST, "choose a destination folder");
        };
        let backup = ops.backup;
        let (src, dst) = (source.clone(), dest.clone());
        self.job.start(run(cx.runner, move |_| {
            let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M").to_string();
            backup(&src, &dst, &stamp)
        }));
        self.state = BackupState::Copying { source, dest };
        self.result.offset = 0;
    }

    fn invalid(&mut self, i: usize, msg: &str) {
        self.form.set_error(i, Some(msg.to_string()));
        self.form.focus = i;
    }

    pub fn poll(&mut self) -> Option<Notice> {
        let r = self.job.poll()?;
        let (state, n) = match r {
            Ok(rep) if rep.failed.is_empty() => {
                let n = notice(
                    format!("Backup saved to {}", rep.destination.display()),
                    Some(Level::Good),
                );
                (BackupState::Done(rep), n)
            }
            Ok(rep) => {
                let n = notice(incomplete_text(rep.failed.len()), Some(Level::Bad));
                (BackupState::Done(rep), n)
            }
            Err(e) => {
                let n = notice(format!("Backup: {e}"), Some(Level::Bad));
                (BackupState::Failed(e), n)
            }
        };
        self.state = state;
        Some(n)
    }

    pub fn on_mouse(&mut self, m: MouseEvent) -> Option<ToolsFocus> {
        self.result.on_mouse(m);
        form_click(&mut self.form, self.form_area, m).then_some(ToolsFocus::Form)
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect, focus: bool, stacked: bool) {
        let (form_area, result_area) = split(area, &self.form, NOTES, stacked);
        self.form_area = form_area;
        render_form(
            f,
            form_area,
            &mut self.form,
            ("BACKUP", MAGENTA, form_hint(focus, "Enter copy · Esc list")),
            NOTES,
            focus,
        );
        let blk = panel("RESULT", MAGENTA, Some("PgUp/PgDn scroll"));
        let inner = blk.inner(result_area).inner(Margin::new(1, 0));
        f.render_widget(blk, result_area);
        let lines = self.result_lines(inner.width);
        self.result.set_lines(lines);
        self.result.render(f, inner);
    }

    fn result_lines(&self, width: u16) -> Vec<Line<'static>> {
        match &self.state {
            BackupState::Idle => wrapped(
                "Enter copies the source into a new dated folder in the destination.",
                width,
                0,
                DIM,
            ),
            BackupState::Copying { source, dest } => {
                let mut lines = vec![Line::from(b("Copying…", CYAN)), Line::default()];
                lines.extend(wrapped(&source.display().to_string(), width, 0, FG));
                lines.extend(wrapped(&format!("→ {}", dest.display()), width, 0, DIM));
                lines
            }
            BackupState::Done(r) => report_lines(r, width),
            BackupState::Failed(e) => wrapped(e, width, 0, RED),
        }
    }
}

/// `Backup incomplete: 2 files could not be copied`.
fn incomplete_text(failed: usize) -> String {
    let files = if failed == 1 { "file" } else { "files" };
    format!("Backup incomplete: {failed} {files} could not be copied")
}

/// A finished backup: the headline, the folder created, the files, the size, then each
/// file that could not be copied.
pub fn report_lines(r: &BackupReport, width: u16) -> Vec<Line<'static>> {
    let mut lines = if r.failed.is_empty() {
        vec![Line::from(vec![s("✓ ", GREEN), b("Backup saved", GREEN)])]
    } else {
        vec![Line::from(vec![
            s("! ", AMBER),
            b(incomplete_text(r.failed.len()), AMBER),
        ])]
    };
    lines.push(Line::default());
    let files = if r.files == 1 { "file" } else { "files" };
    let rows = vec![
        ("Source".to_string(), r.source.display().to_string(), None),
        (
            "Folder created".to_string(),
            r.destination.display().to_string(),
            Some(Level::Good),
        ),
        (
            "Copied".to_string(),
            format!("{} {files} · {}", r.files, size_text(r.bytes)),
            None,
        ),
        (
            "Failed".to_string(),
            r.failed.len().to_string(),
            Some(if r.failed.is_empty() {
                Level::Good
            } else {
                Level::Bad
            }),
        ),
    ];
    lines.extend(rows_lines(&[], &rows, width));
    if !r.failed.is_empty() {
        lines.push(Line::default());
        lines.push(dim_line("Not copied:"));
        for f in &r.failed {
            lines.extend(wrapped(&format!("✗ {f}"), width, 0, RED));
        }
    }
    lines
}
