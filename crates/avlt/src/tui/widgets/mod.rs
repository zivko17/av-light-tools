//! Reusable pieces of the screens, one per file.
// Most of these serve the screens of Tasks 9-12; drop this allow once they use them.
#![allow(dead_code, unused_imports)]

mod bar;
mod dialog;
mod form;
mod history;
mod input;
mod line_graph;
mod list;
mod panel;
mod progress;
mod rows;
mod scroll_text;
mod tabs;

pub use bar::bar;
pub use dialog::Confirm;
pub use form::{Field, FieldKind, Form, FormOutcome, VALUE_W};
pub use history::{History, Stats};
pub use input::{InputOutcome, TextInput, is_altgr, types_text};
pub use line_graph::{LineGraph, Series, SeriesColor, latency_top, nice_ceil};
pub use list::ListState;
pub use panel::panel;
pub use progress::progress_line;
pub use rows::{render_rows, rows_lines};
pub use scroll_text::ScrollText;
pub use tabs::SubTabs;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::test_util::draw_with;
    use crate::tui::theme::{CYAN, FAINT, GREEN};
    use avlt_core::sys::format::Level;
    use ratatui::crossterm::event::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    use ratatui::layout::Rect;
    use ratatui::text::Line;

    #[test]
    fn bar_clamps() {
        for (ratio, want) in [(-0.5, 0), (0.0, 0), (0.5, 5), (1.7, 10)] {
            let spans = bar(ratio, 10, GREEN);
            let colored: usize = spans
                .iter()
                .filter(|s| s.style.fg != Some(FAINT))
                .map(|s| s.content.chars().filter(|&c| c == '━').count())
                .sum();
            let total: usize = spans.iter().map(|s| s.content.chars().count()).sum();
            assert_eq!(colored, want, "ratio {ratio}");
            assert_eq!(total, 10, "ratio {ratio}");
        }
    }

    #[test]
    fn history_caps() {
        let mut h = History::new(3);
        for v in [1.0, 2.0, 3.0, 4.0] {
            h.push(v);
        }
        assert_eq!(h.points(), vec![(0.0, 2.0), (1.0, 3.0), (2.0, 4.0)]);
        assert_eq!(h.as_u64(), vec![2, 3, 4]);
    }

    #[test]
    fn history_newest_at_the_right() {
        let mut h = History::new(60);
        assert!(h.points().is_empty());
        h.push(1.0);
        assert_eq!(h.points(), vec![(59.0, 1.0)]);
        h.push(2.0);
        assert_eq!(h.points(), vec![(58.0, 1.0), (59.0, 2.0)]);
        // Sparklines: the right edge of the area, at most its width.
        let area = Rect::new(10, 3, 8, 2);
        assert_eq!(h.spark(area), (vec![1, 2], Rect::new(16, 3, 2, 2)));
        for v in 3..=20 {
            h.push(f64::from(v));
        }
        let (data, at) = h.spark(area);
        assert_eq!(data, (13..=20).collect::<Vec<u64>>());
        assert_eq!(at, area);
        assert_eq!(History::new(5).spark(area).1.width, 0);
    }

    #[test]
    fn list_clamp() {
        let mut l = ListState::default();
        l.clamp(0);
        assert_eq!(l.selected(), None);
        l.select(Some(9));
        l.clamp(3);
        assert_eq!(l.selected(), Some(2));
    }

    #[test]
    fn list_moves_and_clicks() {
        let mut l = ListState::default();
        l.select_end(10);
        assert_eq!(l.selected(), Some(9));
        l.select_next(10);
        assert_eq!(l.selected(), Some(9));
        l.select_page(10, 4, false);
        assert_eq!(l.selected(), Some(5));
        l.select_home(10);
        l.select_prev(10);
        assert_eq!(l.selected(), Some(0));
        l.select_end(10);
        l.scroll_into_view(4);
        assert_eq!(l.offset(), 6);
        let body = ratatui::layout::Rect::new(0, 5, 20, 4);
        assert_eq!(l.row_at(body, 5, 10), Some(6));
        assert_eq!(l.row_at(body, 8, 10), Some(9));
        assert_eq!(l.row_at(body, 4, 10), None);
        assert_eq!(l.row_at(body, 9, 10), None);
    }

    #[test]
    fn list_move_without_selection() {
        let mut l = ListState::default();
        l.select_next(5);
        assert_eq!(
            l.selected(),
            Some(0),
            "forward from nothing selects the first row"
        );
        let mut l = ListState::default();
        l.select_prev(5);
        assert_eq!(
            l.selected(),
            Some(4),
            "backward from nothing selects the last row"
        );
        let mut l = ListState::default();
        l.select_page(5, 3, true);
        assert_eq!(l.selected(), Some(0));
        l.select_next(0);
        assert_eq!(l.selected(), None);
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn input_edits() {
        let mut i = TextInput::default();
        assert_eq!(i.handle(key(KeyCode::Char('a'))), InputOutcome::Changed);
        i.handle(key(KeyCode::Char('b')));
        i.handle(key(KeyCode::Backspace));
        i.handle(key(KeyCode::Char('c')));
        assert_eq!(i.value(), "ac");
        assert_eq!(i.cursor(), 2);
        assert_eq!(i.handle(key(KeyCode::Enter)), InputOutcome::Submit);
        assert_eq!(i.handle(key(KeyCode::Esc)), InputOutcome::Cancel);
    }

    const ALTGR: KeyModifiers = KeyModifiers::CONTROL.union(KeyModifiers::ALT);

    /// Windows reports AltGr as `Ctrl+Alt`: those chars type; `Ctrl` or `Alt` alone do not.
    #[test]
    fn altgr_types_in_inputs_and_forms() {
        let mut i = TextInput::default();
        for c in ['\\', '@', '€', '#', '|', '[', ']', '{', '}', '~'] {
            assert_eq!(
                i.handle(KeyEvent::new(KeyCode::Char(c), ALTGR)),
                InputOutcome::Changed,
                "{c:?}"
            );
        }
        assert_eq!(i.value(), "\\@€#|[]{}~");
        for m in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            assert_eq!(
                i.handle(KeyEvent::new(KeyCode::Char('a'), m)),
                InputOutcome::Ignored
            );
        }
        assert_eq!(i.value(), "\\@€#|[]{}~");
        // Shift is plain typing.
        i.handle(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT));
        assert!(i.value().ends_with('A'));

        let mut f = Form::new(vec![
            Field::text("Path"),
            Field::choice("P", vec!["a", "b"]),
        ]);
        for c in ['\\', '@', '€'] {
            assert_eq!(
                f.handle(KeyEvent::new(KeyCode::Char(c), ALTGR)),
                FormOutcome::Changed
            );
        }
        for m in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            assert_eq!(
                f.handle(KeyEvent::new(KeyCode::Char('a'), m)),
                FormOutcome::Ignored
            );
        }
        assert_eq!(f.text(0), "\\@€");
        // A choice jumps on an AltGr letter, but not on Ctrl+letter or Ctrl+Alt+arrow.
        f.handle(key(KeyCode::Tab));
        assert_eq!(
            f.handle(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL)),
            FormOutcome::Ignored
        );
        assert_eq!(
            f.handle(KeyEvent::new(KeyCode::Right, ALTGR)),
            FormOutcome::Ignored
        );
        assert_eq!(
            f.handle(KeyEvent::new(KeyCode::Char('b'), ALTGR)),
            FormOutcome::Changed
        );
        assert_eq!(f.choice(1), 1);
    }

    /// `[`/`]` need AltGr on a Spanish keyboard; Ctrl or Alt alone, or with an arrow, do
    /// not switch.
    #[test]
    fn subtabs_take_altgr_brackets() {
        let mut t = SubTabs::new(TITLES);
        assert!(t.handle(KeyEvent::new(KeyCode::Char(']'), ALTGR)));
        assert_eq!(t.selected, 1);
        assert!(!t.handle(KeyEvent::new(KeyCode::Char(']'), KeyModifiers::CONTROL)));
        assert!(!t.handle(KeyEvent::new(KeyCode::Char(']'), KeyModifiers::ALT)));
        assert!(!t.handle(KeyEvent::new(KeyCode::Right, ALTGR)));
        assert_eq!(t.selected, 1);
    }

    fn mouse(kind: MouseEventKind, x: u16, y: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn click(x: u16, y: u16) -> MouseEvent {
        mouse(MouseEventKind::Down(MouseButton::Left), x, y)
    }

    /// Where `text` was drawn on `screen` (column, row).
    fn find(screen: &str, text: &str) -> Option<(u16, u16)> {
        screen.lines().enumerate().find_map(|(y, line)| {
            let b = line.find(text)?;
            let x = line[..b].chars().count();
            Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
        })
    }

    const TITLES: &[&str] = &["Ping", "Trace", "Ports"];

    #[test]
    fn subtabs_cycle() {
        let mut t = SubTabs::new(TITLES);
        assert_eq!(t.selected, 0);
        assert!(t.handle(key(KeyCode::Right)));
        assert!(t.handle(key(KeyCode::Char(']'))));
        assert_eq!(t.selected, 2);
        assert!(t.handle(key(KeyCode::Right)), "→ from the last wraps");
        assert_eq!(t.selected, 0);
        assert!(t.handle(key(KeyCode::Char('['))));
        assert_eq!(t.selected, 2, "[ goes back, wrapping");
        assert!(t.handle(key(KeyCode::Left)));
        assert_eq!(t.selected, 1);
        assert!(!t.handle(key(KeyCode::Char('x'))));
        assert_eq!(t.selected, 1);
        // One tab: nothing to change to.
        let mut one = SubTabs::new(&["Only"]);
        assert!(!one.handle(key(KeyCode::Right)));
    }

    #[test]
    fn subtabs_click() {
        let mut t = SubTabs::new(TITLES);
        let s = draw_with(60, 1, |f| t.render(f, f.area(), CYAN));
        assert!(s.contains("Ping") && s.contains("Ports"), "{s}");
        let (x, y) = find(&s, "Ports").unwrap();
        assert!(t.on_mouse(click(x, y)));
        assert_eq!(t.selected, 2);
        assert!(!t.on_mouse(click(x, y)), "already selected");
        assert!(!t.on_mouse(click(59, 0)));
        assert_eq!(t.selected, 2);
    }

    /// Host (text), Count (int, ≥ 1), Interval (number, ≥ 0), Mode (choice), Resolve (toggle).
    fn form() -> Form {
        Form::new(vec![
            Field::text("Host"),
            Field::int("Count", "", Some(1)).with_value("4"),
            Field::number("Interval", "s", Some(0.0)),
            Field::choice("Mode", vec!["ICMP", "TCP", "UDP"]),
            Field::toggle("Resolve", false),
        ])
    }

    #[test]
    fn choice_jumps_by_letter_and_pages() {
        let opts: Vec<&'static str> = (0..25)
            .map(|i| &*Box::leak(format!("opt{i:02}").into_boxed_str()))
            .chain(["alpha", "Beta", "bravo", "7up"])
            .collect();
        let mut f = Form::new(vec![Field::choice("Pick", opts)]);
        let ch = |c| key(KeyCode::Char(c));
        // A letter: the next option starting with it, any case, wrapping.
        assert_eq!(f.handle(ch('b')), FormOutcome::Changed);
        assert_eq!(f.choice(0), 26, "Beta");
        assert_eq!(f.handle(ch('B')), FormOutcome::Changed);
        assert_eq!(f.choice(0), 27, "bravo");
        assert_eq!(f.handle(ch('b')), FormOutcome::Changed);
        assert_eq!(f.choice(0), 26, "wraps to Beta");
        assert_eq!(f.handle(ch('o')), FormOutcome::Changed);
        assert_eq!(f.choice(0), 0, "wraps past the end");
        assert_eq!(f.handle(ch('7')), FormOutcome::Changed);
        assert_eq!(f.choice(0), 28, "a digit too");
        assert_eq!(f.handle(ch('z')), FormOutcome::Ignored, "no option with z");
        assert_eq!(f.choice(0), 28);
        // PgUp/PgDn: 10 options, stopping at the ends.
        assert_eq!(f.handle(key(KeyCode::PageUp)), FormOutcome::Changed);
        assert_eq!(f.choice(0), 18);
        f.handle(key(KeyCode::PageUp));
        f.handle(key(KeyCode::PageUp));
        assert_eq!(f.choice(0), 0);
        assert_eq!(f.handle(key(KeyCode::PageUp)), FormOutcome::Ignored);
        f.handle(key(KeyCode::PageDown));
        assert_eq!(f.choice(0), 10);
        for _ in 0..5 {
            f.handle(key(KeyCode::PageDown));
        }
        assert_eq!(f.choice(0), 28);
        assert_eq!(f.handle(key(KeyCode::PageDown)), FormOutcome::Ignored);
        // Ctrl+letter is not a jump.
        let ctrl_b = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL);
        assert_eq!(f.handle(ctrl_b), FormOutcome::Ignored);
    }

    #[test]
    fn long_choice_is_ellipsized() {
        let draw = |name: &'static str| {
            let mut f = Form::new(vec![Field::choice("P", vec![name])]);
            draw_with(60, 2, |fr| f.render(fr, fr.area()))
        };
        // Fits with the arrows; fits the 24-column box only without them; too long.
        assert!(draw("in-p2.6").contains("‹ in-p2.6 ›"));
        let s = draw("unilumin-urm-out-3.9-510");
        assert!(
            s.contains("unilumin-urm-out-3.9-510") && !s.contains('‹'),
            "{s}"
        );
        let long = "a-very-long-preset-key-that-does-not-fit";
        let s = draw(long);
        assert!(!s.contains(long), "{s}");
        assert!(s.contains("a-very-long-preset-key-…"), "{s}");
    }

    #[test]
    fn field_at_finds_drawn_rows() {
        let mut f = form();
        draw_with(60, 10, |fr| f.render(fr, fr.area()));
        assert_eq!(f.field_at(1, 0), Some(0));
        assert_eq!(f.field_at(1, 3), Some(3));
        assert_eq!(f.field_at(1, 9), None);
    }

    #[test]
    fn form_keys_are_text() {
        let mut f = form();
        assert!(f.text_focus());
        for c in ['q', '1', '?', 'r'] {
            assert_eq!(f.handle(key(KeyCode::Char(c))), FormOutcome::Changed);
        }
        assert_eq!(f.text(0), "q1?r");
        assert_eq!(f.handle(key(KeyCode::Enter)), FormOutcome::Submit);
        assert_eq!(f.handle(key(KeyCode::Esc)), FormOutcome::Ignored);
        // Focus: Tab / Shift+Tab wrap, ↑↓ stop at the ends.
        assert_eq!(f.handle(key(KeyCode::Up)), FormOutcome::Ignored);
        assert_eq!(f.handle(key(KeyCode::BackTab)), FormOutcome::Changed);
        assert_eq!(f.focus, 4);
        assert_eq!(f.handle(key(KeyCode::Tab)), FormOutcome::Changed);
        assert_eq!(f.focus, 0);
        assert_eq!(f.handle(key(KeyCode::Down)), FormOutcome::Changed);
        assert_eq!(f.focus, 1);
        // Number and int fields edit too.
        f.handle(key(KeyCode::Backspace));
        f.handle(key(KeyCode::Char('9')));
        assert_eq!(f.int(1), Ok(9));
    }

    #[test]
    fn form_number_validation() {
        let mut f = form();
        assert_eq!(f.number(2), Err("required".to_string()));
        f.focus = 2;
        for c in "abc".chars() {
            f.handle(key(KeyCode::Char(c)));
        }
        assert_eq!(f.number(2), Err("not a number".to_string()));
        let set = |v: &str| {
            let mut f = form();
            f.focus = 2;
            for c in v.chars() {
                f.handle(key(KeyCode::Char(c)));
            }
            f.number(2)
        };
        assert_eq!(set("-1"), Err("must be at least 0".to_string()));
        assert_eq!(set("2,5"), Ok(2.5));
        assert_eq!(set(" 3 "), Ok(3.0));
        assert_eq!(set("inf"), Err("not a number".to_string()));
        assert_eq!(set("NaN"), Err("not a number".to_string()));
        // Whole numbers.
        let f = form();
        assert_eq!(f.int(1), Ok(4));
        let int = |v: &str| {
            let mut f = form();
            if let FieldKind::Int { input, .. } = &mut f.fields[1].kind {
                input.set_value(v);
            }
            f.int(1)
        };
        assert_eq!(int(""), Err("required".to_string()));
        assert_eq!(int("abc"), Err("not a number".to_string()));
        assert_eq!(int("0"), Err("must be at least 1".to_string()));
        assert_eq!(int("-1"), Err("must be at least 1".to_string()));
        assert_eq!(int("2.5"), Err("not a whole number".to_string()));
        assert_eq!(int("99999999999"), Err("too large".to_string()));
        // No thousands separators or exponents: never silently 1.
        for v in ["1,000", "1.000", "1e3"] {
            assert_eq!(int(v), Err("not a whole number".to_string()), "{v}");
        }
        assert_eq!(int("-0"), Err("must be at least 1".to_string()));
        assert_eq!(int("4294967296"), Err("too large".to_string()));
        assert_eq!(int("4294967295"), Ok(u32::MAX));
        assert_eq!(int(" 7 "), Ok(7));
        let no_min = |v: &str| Form::new(vec![Field::int("N", "", None).with_value(v)]).int(0);
        assert_eq!(no_min("-3"), Err("not a whole number".to_string()));
        assert_eq!(no_min("0"), Ok(0));
        // Numbers: one decimal mark at most.
        for v in ["1,000.5", "1.000,5", "1,2,3"] {
            assert_eq!(set(v), Err("not a number".to_string()), "{v}");
        }
        // Wrong kind or index: an error, no panic.
        assert!(f.number(0).is_err() && f.int(9).is_err());
        assert_eq!(f.text(9), "");
    }

    #[test]
    fn form_choice_and_toggle() {
        let mut f = form();
        f.focus = 3;
        assert_eq!(f.choice(3), 0);
        assert_eq!(f.handle(key(KeyCode::Right)), FormOutcome::Changed);
        assert_eq!(f.handle(key(KeyCode::Right)), FormOutcome::Changed);
        assert_eq!(f.choice(3), 2);
        f.handle(key(KeyCode::Right));
        assert_eq!(f.choice(3), 0, "→ wraps");
        f.handle(key(KeyCode::Left));
        assert_eq!(f.choice(3), 2, "← wraps");
        assert_eq!(f.handle(key(KeyCode::Char('x'))), FormOutcome::Ignored);
        f.focus = 4;
        assert!(!f.toggle(4));
        assert_eq!(f.handle(key(KeyCode::Char(' '))), FormOutcome::Changed);
        assert!(f.toggle(4));
        f.handle(key(KeyCode::Char(' ')));
        assert!(!f.toggle(4));
        assert_eq!(f.choice(4), 0);
    }

    #[test]
    fn form_error_renders() {
        let mut f = form();
        f.set_error(2, Some("must be positive".to_string()));
        let s = draw_with(60, 12, |fr| f.render(fr, fr.area()));
        assert!(s.contains("must be positive"), "{s}");
        assert!(s.contains("Interval") && s.contains("Resolve"), "{s}");
        // Editing the field clears its error.
        f.focus = 2;
        f.handle(key(KeyCode::Char('1')));
        assert_eq!(f.fields[2].error, None);
        let s = draw_with(60, 12, |fr| f.render(fr, fr.area()));
        assert!(!s.contains("must be positive"), "{s}");
    }

    #[test]
    fn form_choice_clamps() {
        let mut f = Form::new(vec![
            Field::choice("Mode", vec!["A", "B"]),
            Field::choice("Empty", vec![]),
        ]);
        if let FieldKind::Choice { selected, .. } = &mut f.fields[0].kind {
            *selected = 9;
        }
        assert_eq!(f.choice(0), 1);
        assert_eq!(f.choice(1), 0);
    }

    #[test]
    fn form_scrolls_to_focus() {
        const LABELS: [&str; 25] = [
            "F00", "F01", "F02", "F03", "F04", "F05", "F06", "F07", "F08", "F09", "F10", "F11",
            "F12", "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23",
            "F24",
        ];
        let mut f = Form::new(LABELS.iter().map(|l| Field::text(l)).collect());
        f.set_error(24, Some("required".to_string()));
        let s = draw_with(40, 10, |fr| f.render(fr, fr.area()));
        assert!(
            s.contains("F00") && s.contains("↓ more") && !s.contains("↑ more"),
            "{s}"
        );
        assert!(!s.contains("F24"), "{s}");
        // Tab back from the first: the last field, its error included.
        assert_eq!(f.handle(key(KeyCode::BackTab)), FormOutcome::Changed);
        assert_eq!(f.focus, 24);
        let s = draw_with(40, 10, |fr| f.render(fr, fr.area()));
        assert!(s.contains("▸ F24") && s.contains("required"), "{s}");
        assert!(s.contains("↑ more") && !s.contains("↓ more"), "{s}");
        assert!(!s.contains("F00"), "{s}");
        // Clicks follow the scroll.
        let (x, y) = find(&s, "F20").unwrap();
        assert!(f.on_mouse(click(x, y)));
        assert_eq!(f.focus, 20);
        // Back to the top with Tab: the first field shows again.
        f.handle(key(KeyCode::Tab));
        f.handle(key(KeyCode::Tab));
        f.handle(key(KeyCode::Tab));
        f.handle(key(KeyCode::Tab));
        f.handle(key(KeyCode::Tab));
        assert_eq!(f.focus, 0);
        let s = draw_with(40, 10, |fr| f.render(fr, fr.area()));
        assert!(s.contains("▸ F00") && !s.contains("↑ more"), "{s}");
    }

    #[test]
    fn form_click_focuses() {
        let mut f = form();
        let s = draw_with(60, 12, |fr| f.render(fr, fr.area()));
        let (x, y) = find(&s, "Mode").unwrap();
        assert!(f.on_mouse(click(x, y)));
        assert_eq!(f.focus, 3);
        assert!(!f.on_mouse(click(x, y)), "already focused");
        assert!(!f.on_mouse(click(0, 11)));
        assert_eq!(f.focus, 3);
    }

    #[test]
    fn rows_render() {
        let headline = [("Avg".to_string(), "12 ms".to_string())];
        let rows = [
            ("Loss".to_string(), "0 %".to_string(), Some(Level::Good)),
            ("Jitter".to_string(), "3 ms".to_string(), None),
        ];
        let s = draw_with(40, 5, |f| render_rows(f, f.area(), &headline, &rows));
        assert!(
            s.contains("12 ms") && s.contains("Loss") && s.contains("3 ms"),
            "{s}"
        );
    }

    #[test]
    fn progress_line_parts() {
        let text = |l: &ratatui::text::Line| -> String {
            l.spans.iter().map(|s| s.content.as_ref()).collect()
        };
        let l = progress_line(3, 10, "scanning", 40);
        let t = text(&l);
        assert!(t.contains("3/10") && t.ends_with("scanning"), "{t}");
        assert_eq!(l.width(), 40);
        // No total yet, or too narrow: no panic.
        assert!(text(&progress_line(0, 0, "", 10)).contains("0/0"));
        progress_line(5, 3, "a long note that does not fit", 4);
    }

    #[test]
    fn scroll_text_clamps() {
        let lines: Vec<Line<'static>> = (0..5).map(|i| Line::from(format!("line {i}"))).collect();
        let mut st = ScrollText::new(lines);
        let s = draw_with(20, 3, |f| st.render(f, f.area()));
        assert!(s.contains("line 0"), "{s}");
        assert!(st.handle(key(KeyCode::End)));
        assert_eq!(st.offset, 2);
        assert!(!st.handle(key(KeyCode::Down)), "already at the end");
        assert_eq!(st.offset, 2);
        assert!(st.handle(key(KeyCode::Up)));
        assert!(st.handle(key(KeyCode::Home)));
        assert_eq!(st.offset, 0);
        assert!(st.handle(key(KeyCode::PageDown)));
        assert_eq!(st.offset, 2);
        assert!(st.handle(key(KeyCode::PageUp)));
        assert_eq!(st.offset, 0);
        // The wheel, over the text only.
        assert!(st.on_mouse(mouse(MouseEventKind::ScrollDown, 1, 1)));
        assert_eq!(st.offset, 2);
        assert!(!st.on_mouse(mouse(MouseEventKind::ScrollUp, 1, 7)));
        assert!(st.on_mouse(mouse(MouseEventKind::ScrollUp, 1, 1)));
        assert_eq!(st.offset, 0);
        // Fewer lines than rows: never scrolls; a shorter text pulls the offset back.
        st.offset = 4;
        st.set_lines(vec![Line::from("only")]);
        assert_eq!(st.offset, 0);
        assert!(!st.handle(key(KeyCode::End)));
    }

    #[test]
    fn renders_tiny() {
        let headline = [("Avg".to_string(), "12 ms".to_string())];
        let rows = [("Loss".to_string(), "0 %".to_string(), Some(Level::Bad))];
        for (w, h) in [(0, 0), (1, 1), (10, 3)] {
            let mut t = SubTabs::new(TITLES);
            let mut f = form();
            f.set_error(0, Some("required".to_string()));
            let mut st = ScrollText::new(vec![Line::from("a"), Line::from("b")]);
            draw_with(w, h, |fr| {
                let a = fr.area();
                t.render(fr, a, CYAN);
                f.render(fr, a);
                render_rows(fr, a, &headline, &rows);
                fr.render_widget(
                    ratatui::widgets::Paragraph::new(progress_line(1, 2, "x", w)),
                    a,
                );
                st.render(fr, a);
            });
            st.handle(key(KeyCode::End));
            st.handle(key(KeyCode::PageDown));
            f.on_mouse(click(0, 0));
            t.on_mouse(click(0, 0));
        }
    }
}
