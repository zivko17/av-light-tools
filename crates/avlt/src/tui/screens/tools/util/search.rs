//! Tools → Search (Search.ps1 / `avlt util search`): files and folders named like
//! `*pattern*` under a folder (the user's folder when none is typed). The results list
//! the path, the size and the date; `Enter` opens the selected one (`open_path`, on the
//! runner; a program or script is only shown in Explorer, never run: [`is_executable`])
//! and `c` copies its path. A new search cancels the one running, and `Esc`
//! while searching cancels it (the walk checks the job's cancel flag).

use std::path::{Path, PathBuf};

use avlt_core::sys::format::Level;
use avlt_core::sys::model::SearchHit;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{
    OneShot, UtilOps, form_click, form_hint, notice, render_form, size_text, split, typed_path,
    wrapped,
};
use crate::tui::app::{Cx, Effect, Notice};
use crate::tui::screens::system::run;
use crate::tui::screens::tools::ToolsFocus;
use crate::tui::screens::{b, focused, s};
use crate::tui::theme::{CYAN, DIM, FG, MAGENTA, RED, SEL};
use crate::tui::widgets::{Field, Form, FormOutcome, ListState, panel};

/// The pattern field.
pub const PATTERN: usize = 0;
/// The folder field.
pub const FOLDER: usize = 1;

const NOTES: &[&str] = &[
    "Names like *pattern*; * and ? work as wildcards. Folder empty: your user folder.",
    "↓ from the last field (or Tab from the list) goes to the results: Enter opens one, c copies its path.",
];

/// Width of the size column.
const SIZE_W: usize = 10;
/// Width of the date column (`2026-11-29 14:05`).
const DATE_W: usize = 16;

/// Where the search stands.
/// Extensions that run when opened: programs, scripts, installers, shortcuts and screen
/// savers (any case).
const EXECUTABLE: [&str; 9] = [
    "exe", "bat", "cmd", "com", "ps1", "vbs", "msi", "lnk", "scr",
];

/// `path` would run something if opened (by its extension, [`EXECUTABLE`]).
pub fn is_executable(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXECUTABLE.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

#[derive(Debug, Clone, PartialEq)]
pub enum SearchState {
    Idle,
    Searching(String),
    /// The folder searched, the pattern and what matched.
    Done {
        root: PathBuf,
        pattern: String,
        hits: Vec<SearchHit>,
    },
    Failed(String),
}

pub struct SearchPane {
    pub form: Form,
    pub state: SearchState,
    pub sel: ListState,
    job: OneShot<(PathBuf, Vec<SearchHit>)>,
    /// The path, and whether it was only shown in Explorer.
    open: OneShot<(PathBuf, bool)>,
    form_area: Rect,
    list_area: Rect,
    /// The rows of the results, under the header.
    rows_area: Rect,
}

impl Default for SearchPane {
    fn default() -> Self {
        SearchPane {
            form: Form::new(vec![Field::text("Pattern"), Field::text("Folder")]),
            state: SearchState::Idle,
            sel: ListState::default(),
            job: OneShot::default(),
            open: OneShot::default(),
            form_area: Rect::default(),
            list_area: Rect::default(),
            rows_area: Rect::default(),
        }
    }
}

/// `unix` as local `yyyy-MM-dd HH:mm`.
fn local_time(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0).map_or_else(
        || "-".to_string(),
        |t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        },
    )
}

/// `path` under `root` as shown in the list: relative to `root` when inside it.
fn shown_path(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(path)
        .display()
        .to_string()
}

/// `text` cut to `w` chars, keeping its end (`…` first) when longer.
fn keep_end(text: &str, w: usize) -> String {
    let n = text.chars().count();
    if n <= w {
        return text.to_string();
    }
    let tail: String = text.chars().skip(n + 1 - w.max(1)).collect();
    format!("…{tail}")
}

impl SearchPane {
    /// What matched, after a search.
    pub fn hits(&self) -> &[SearchHit] {
        match &self.state {
            SearchState::Done { hits, .. } => hits,
            _ => &[],
        }
    }

    fn selected_hit(&self) -> Option<&SearchHit> {
        self.sel.selected().and_then(|i| self.hits().get(i))
    }

    pub fn handle(&mut self, key: KeyEvent, focus: &mut ToolsFocus, ops: &UtilOps, cx: &mut Cx) {
        if *focus == ToolsFocus::Results {
            return self.results_key(key, focus, ops, cx);
        }
        match self.form.handle(key) {
            FormOutcome::Submit => self.submit(ops, cx),
            FormOutcome::Changed => {}
            FormOutcome::Ignored => match key.code {
                // `Esc` while searching cancels the search (a second one goes back).
                KeyCode::Esc if self.cancel() => {
                    cx.notice = Some(notice("Search cancelled", None));
                }
                KeyCode::Esc => *focus = ToolsFocus::List,
                KeyCode::Down if !self.hits().is_empty() => *focus = ToolsFocus::Results,
                KeyCode::PageUp | KeyCode::PageDown => self.page(key),
                _ => {}
            },
        }
    }

    fn page(&mut self, key: KeyEvent) {
        let rows = usize::from(self.rows_area.height);
        self.sel
            .select_page(self.hits().len(), rows, key.code == KeyCode::PageDown);
    }

    /// The results' keys: `↑↓`, `Home`/`End`, `PgUp`/`PgDn` the row (`↑` on the first
    /// goes to the form), `Enter` opens, `c` copies the path, `Esc`/`←` the list,
    /// `Tab`/`e` the form.
    fn results_key(&mut self, key: KeyEvent, focus: &mut ToolsFocus, ops: &UtilOps, cx: &mut Cx) {
        let n = self.hits().len();
        match key.code {
            KeyCode::Up if self.sel.selected().is_none_or(|i| i == 0) => {
                *focus = ToolsFocus::Form;
            }
            KeyCode::Up => self.sel.select_prev(n),
            KeyCode::Down => self.sel.select_next(n),
            KeyCode::Home => self.sel.select_home(n),
            KeyCode::End => self.sel.select_end(n),
            KeyCode::PageUp | KeyCode::PageDown => self.page(key),
            KeyCode::Enter => self.open_selected(ops, cx),
            KeyCode::Char('c') => {
                if let Some(h) = self.selected_hit() {
                    cx.effects.push(Effect::Copy(h.path.display().to_string()));
                }
            }
            KeyCode::Esc | KeyCode::Left => *focus = ToolsFocus::List,
            KeyCode::Tab | KeyCode::Char('e') => *focus = ToolsFocus::Form,
            _ => {}
        }
    }

    /// `Enter` in the form: the pattern is needed; the search runs on the runner.
    pub fn submit(&mut self, ops: &UtilOps, cx: &mut Cx) {
        self.form.set_error(PATTERN, None);
        let pattern = self.form.text(PATTERN).trim().to_string();
        if pattern.is_empty() {
            self.form
                .set_error(PATTERN, Some("type part of the name".to_string()));
            self.form.focus = PATTERN;
            return;
        }
        let folder = typed_path(self.form.text(FOLDER));
        let (search, user_dir) = (ops.search, ops.user_dir);
        let pat = pattern.clone();
        // A search still running is cancelled: its walk stops at the next entry.
        self.job.start(run(cx.runner, move |tx| {
            let root = match folder {
                Some(f) => f,
                None => user_dir()?,
            };
            let hits = search(&root, &pat, tx.cancel_flag())?;
            Ok((root, hits))
        }));
        self.state = SearchState::Searching(pattern);
        self.sel = ListState::default();
    }

    /// Cancels a running search; `true` when one ran.
    pub fn cancel(&mut self) -> bool {
        if !self.job.cancel() {
            return false;
        }
        self.state = SearchState::Idle;
        true
    }

    /// Opens the selected result on the runner; a program or script is shown in Explorer
    /// instead (a search hit is never run).
    pub fn open_selected(&mut self, ops: &UtilOps, cx: &mut Cx) {
        let Some(hit) = self.selected_hit() else {
            return;
        };
        let path = hit.path.clone();
        let reveal = !hit.is_dir && is_executable(&path);
        let act = if reveal {
            ops.reveal_path
        } else {
            ops.open_path
        };
        self.open.start(run(cx.runner, move |_| {
            act(&path)?;
            Ok((path, reveal))
        }));
    }

    pub fn poll(&mut self) -> Option<Notice> {
        let mut out = None;
        if let Some(r) = self.job.poll() {
            let pattern = match &self.state {
                SearchState::Searching(p) => p.clone(),
                _ => String::new(),
            };
            out = Some(match r {
                Ok((root, hits)) => {
                    let n = match hits.len() {
                        0 => notice("No files found", None),
                        1 => notice("1 match", None),
                        k => notice(format!("{k} matches"), None),
                    };
                    self.sel = ListState::default();
                    self.sel.clamp(hits.len());
                    self.state = SearchState::Done {
                        root,
                        pattern,
                        hits,
                    };
                    n
                }
                Err(e) => {
                    let n = notice(format!("Search: {e}"), Some(Level::Bad));
                    self.state = SearchState::Failed(e);
                    n
                }
            });
        }
        if let Some(r) = self.open.poll() {
            out = Some(match r {
                Ok((_, true)) => notice("Shown in Explorer (not run)", None),
                Ok((p, false)) => notice(format!("Opened {}", p.display()), None),
                Err(e) => notice(format!("Open: {e}"), Some(Level::Bad)),
            });
        }
        out
    }

    pub fn on_mouse(&mut self, m: MouseEvent) -> Option<ToolsFocus> {
        if form_click(&mut self.form, self.form_area, m) {
            return Some(ToolsFocus::Form);
        }
        let at = Position::new(m.column, m.row);
        if !self.list_area.contains(at) {
            return None;
        }
        let n = self.hits().len();
        match m.kind {
            MouseEventKind::ScrollDown => self.sel.select_next(n),
            MouseEventKind::ScrollUp => self.sel.select_prev(n),
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(i) = self.sel.row_at(self.rows_area, m.row, n) {
                    self.sel.select(Some(i));
                }
                return Some(ToolsFocus::Results);
            }
            _ => {}
        }
        None
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect, focus: ToolsFocus, stacked: bool) {
        let (form_area, list_area) = split(area, &self.form, NOTES, stacked);
        self.form_area = form_area;
        render_form(
            f,
            form_area,
            &mut self.form,
            (
                "SEARCH",
                MAGENTA,
                form_hint(focus == ToolsFocus::Form, "Enter search · Esc list"),
            ),
            NOTES,
            focus == ToolsFocus::Form,
        );
        self.render_results(f, list_area, focus == ToolsFocus::Results);
    }

    fn render_results(&mut self, f: &mut Frame, area: Rect, focus: bool) {
        let hint = focus.then_some("Enter open · c copy path");
        let title = match self.hits().len() {
            0 => "RESULTS".to_string(),
            n => format!("RESULTS · {n}"),
        };
        let blk = focused(panel(&title, CYAN, hint), focus);
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.list_area = area;
        self.rows_area = Rect::default();
        let w = inner.width;
        let (root, pattern) = match &self.state {
            SearchState::Idle => {
                let lines = wrapped("Enter in the form searches.", w, 0, DIM);
                return f.render_widget(Paragraph::new(lines), inner);
            }
            SearchState::Searching(p) => {
                let lines = vec![Line::from(b(format!("Searching '{p}'…"), CYAN))];
                return f.render_widget(Paragraph::new(lines), inner);
            }
            SearchState::Failed(e) => {
                return f.render_widget(Paragraph::new(wrapped(e, w, 0, RED)), inner);
            }
            SearchState::Done { root, pattern, .. } => (root.clone(), pattern.clone()),
        };
        let [head, rows] =
            Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(inner);
        let n = self.hits().len();
        let headline = if n == 0 {
            format!("No files named like '{pattern}' under {}", root.display())
        } else {
            format!("'{pattern}' under {}", root.display())
        };
        f.render_widget(
            Paragraph::new(Line::from(s(
                keep_end(&headline, usize::from(w)),
                if n == 0 { DIM } else { FG },
            ))),
            head,
        );
        if n == 0 {
            return;
        }
        self.rows_area = rows;
        self.sel.clamp(n);
        let height = usize::from(rows.height);
        self.sel.scroll_into_view(height);
        let path_w = usize::from(w).saturating_sub(2 + 2 + SIZE_W + 2 + DATE_W);
        let sel = self.sel.selected();
        let lines: Vec<Line<'static>> = self
            .hits()
            .iter()
            .enumerate()
            .skip(self.sel.offset())
            .take(height)
            .map(|(i, h)| {
                let here = sel == Some(i);
                let size = if h.is_dir {
                    "folder".to_string()
                } else {
                    size_text(h.size_bytes)
                };
                let date = h.modified_unix.map_or_else(|| "-".to_string(), local_time);
                let path = keep_end(&shown_path(&h.path, &root), path_w);
                let style = match (here, focus) {
                    (true, true) => Style::new().fg(FG).bg(SEL).bold(),
                    (true, false) => Style::new().fg(FG).bold(),
                    _ => Style::new().fg(if h.is_dir { CYAN } else { FG }),
                };
                Line::from(vec![
                    s(if here && focus { "▸ " } else { "  " }, CYAN),
                    Span::styled(format!("{path:<path_w$}"), style),
                    s(format!("  {size:>SIZE_W$}  "), DIM),
                    s(format!("{date:<DATE_W$}"), DIM),
                ])
            })
            .collect();
        f.render_widget(Paragraph::new(lines), rows);
    }
}
