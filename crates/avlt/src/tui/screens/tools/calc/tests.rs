use std::sync::Arc;

use avlt_core::config::TuiConfig;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use super::*;
use crate::jobs::{NoWake, Runner};
use crate::tui::app::{App, Cx, Effect, Tab};
use crate::tui::event::Event;
use crate::tui::feeds::Feeds;
use crate::tui::palette::Target;
use crate::tui::screen::Screen;
use crate::tui::screens::tools::{Tool, ToolsFocus, ToolsScreen};
use crate::tui::test_util::{draw, draw_with};
use crate::tui::widgets::FieldKind;

fn runner() -> Runner {
    Runner::new(Arc::new(NoWake), "t").unwrap()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ch(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

/// An app whose feeds read nothing.
fn app() -> App {
    App::with_feeds(
        runner(),
        crate::tui::test_util::all_on(),
        false,
        Feeds::default(),
    )
}

fn press(scr: &mut ToolsScreen, keys: &[KeyEvent]) -> Vec<Effect> {
    let runner = runner();
    let mut cx = Cx {
        runner: &runner,
        admin: false,
        effects: Vec::new(),
        notice: None,
    };
    for &k in keys {
        scr.handle(k, &mut cx);
    }
    cx.effects
}

/// Sets field `i` of the pane's form to `v` and recomputes, as typing would.
fn set(pane: &mut CalcPane, i: usize, v: &str) {
    pane.form.fields[i] = pane.form.fields[i].clone().with_value(v);
    pane.recompute();
}

fn field_error(pane: &CalcPane, i: usize) -> Option<&str> {
    pane.form.fields[i].error.as_deref()
}

fn render_pane(pane: &mut CalcPane, w: u16, h: u16) -> String {
    draw_with(w, h, |f| pane.render(f, f.area(), true, w < 140))
}

#[test]
fn every_default_form_computes() {
    for kind in CalcKind::ALL {
        let r = compute(kind, &form(kind));
        let view = r.unwrap_or_else(|e| panic!("{kind:?}: {e:?}"));
        assert!(!view.headline.is_empty(), "{kind:?}: empty headline");
        assert!(view.headline.len() <= 4, "{kind:?}: {:?}", view.headline);
        assert!(!view.rows.is_empty(), "{kind:?}: no rows");
        // No JSON dumps.
        let text = view.to_text(kind.title());
        assert!(
            !text.contains('{') && !text.contains("\":"),
            "{kind:?}: {text}"
        );
    }
}

#[test]
fn calc_kinds_match_the_cli() {
    use clap::CommandFactory;
    let cli = crate::cli::Cli::command();
    let calc = cli.find_subcommand("calc").unwrap();
    let names: Vec<&str> = calc
        .get_subcommands()
        .map(|s| s.get_name())
        .filter(|n| *n != "help")
        .collect();
    let ours: Vec<&str> = CalcKind::ALL.iter().map(|k| k.cli_name()).collect();
    assert_eq!(names, ours, "same calculators, same order");
    for k in CalcKind::ALL {
        let about = calc.find_subcommand(k.cli_name()).unwrap().get_about();
        assert_eq!(about.map(ToString::to_string).as_deref(), Some(k.help()));
        assert_eq!(CalcKind::from_cli_name(k.cli_name()), Some(k));
    }
    assert_eq!(CalcKind::from_cli_name("nope"), None);
}

#[test]
fn defaults_compute_the_examples() {
    let view = |k| compute(k, &form(k)).unwrap();
    let subnet = view(CalcKind::Subnet);
    assert_eq!(
        subnet.headline,
        vec![
            (
                "Range".to_string(),
                "192.168.1.1 – 192.168.1.254".to_string()
            ),
            ("Hosts".to_string(), "254".to_string()),
        ]
    );
    let led = view(CalcKind::Ledwall);
    let heads: Vec<&str> = led.headline.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(heads, ["Resolution", "Size", "Power"]);
    assert!(led.rows.iter().any(|(k, _, _)| k == "Data ports"));
    assert_eq!(led.maps.len(), 2, "signal and power maps");
    assert_eq!(led.maps[0].cells.len(), 5, "5 rows of cabinets");
    assert_eq!(led.maps[0].cells[0].len(), 10);
    let screen = view(CalcKind::Screen);
    assert_eq!(screen.headline[0].0, "Min diagonal");
    assert!(view(CalcKind::Dsp).headline[0].1.contains("Vrms"));
}

#[test]
fn invalid_inputs_never_show_stale_result() {
    let mut pane = CalcPane::new(CalcKind::Subnet);
    let s = render_pane(&mut pane, 120, 30);
    assert!(s.contains("192.168.1.254"), "{s}");
    set(&mut pane, 0, "192.168.1.0/33");
    assert!(pane.result.is_err());
    assert!(
        field_error(&pane, 0).is_some_and(|e| e.contains("/33")),
        "{:?}",
        pane.form.fields[0]
    );
    assert!(pane.copy_text().is_none());
    for (w, h) in [(120, 30), (170, 48)] {
        let s = render_pane(&mut pane, w, h);
        assert!(!s.contains("192.168.1.254"), "stale result shown:\n{s}");
        assert!(!s.contains("Hosts"), "{s}");
        assert!(s.contains("CIDR:"), "the error in the result panel:\n{s}");
    }
    // Fixed: the result is back and the error gone.
    set(&mut pane, 0, "10.0.0.0/30");
    assert!(field_error(&pane, 0).is_none());
    let s = render_pane(&mut pane, 170, 48);
    assert!(s.contains("10.0.0.1") && s.contains("10.0.0.2"), "{s}");

    let mut pane = CalcPane::new(CalcKind::Screen);
    set(&mut pane, 3, "16:0");
    assert!(pane.result.is_err());
    assert!(
        field_error(&pane, 3).is_some_and(|e| e.contains("invalid aspect")),
        "{:?}",
        pane.form.fields[3]
    );
    let s = render_pane(&mut pane, 170, 48);
    assert!(!s.contains("Min diagonal  "), "{s}");
}

#[test]
fn bad_numbers_marked() {
    // A required distance (viewangle) and one that is "0 = not given" unless nothing
    // else is (screen: then the core asks for it).
    for (kind, field) in [(CalcKind::Viewangle, 0), (CalcKind::Screen, 0)] {
        for (bad, want) in [
            ("abc", "not a number"),
            ("", ""),
            ("-5", "must be at least 0"),
            ("1,000.5", "not a number"),
        ] {
            let mut pane = CalcPane::new(kind);
            set(&mut pane, field, bad);
            assert!(pane.result.is_err(), "{kind:?} {bad:?}");
            let err = field_error(&pane, field).unwrap_or_else(|| panic!("{kind:?} {bad:?}"));
            assert!(err.contains(want), "{kind:?} {bad:?}: {err}");
            render_pane(&mut pane, 100, 30);
        }
    }
    // A value the core refuses lands on its field, without the field's name.
    let mut pane = CalcPane::new(CalcKind::Viewangle);
    set(&mut pane, 1, "95");
    assert_eq!(
        field_error(&pane, 1),
        Some("must be below 90 degrees (got 95)")
    );
    // Several bad fields are all marked at once.
    let mut pane = CalcPane::new(CalcKind::Bitrate);
    set(&mut pane, 0, "x");
    set(&mut pane, 2, "");
    assert!(field_error(&pane, 0).is_some() && field_error(&pane, 2).is_some());
    // An error that is no field's goes to the result panel.
    let mut pane = CalcPane::new(CalcKind::Dsp);
    set(&mut pane, 0, "");
    let e = pane.result.as_ref().unwrap_err();
    assert!(e.fields.is_empty(), "{e:?}");
    assert!(
        e.general
            .as_deref()
            .is_some_and(|g| g.starts_with("enter a level"))
    );
    let s = render_pane(&mut pane, 170, 48);
    assert!(s.contains("enter a level"), "{s}");
    // Latencies are parsed; a bad one is marked.
    set(&mut pane, 1, "1.5, 2 0.5");
    assert!(
        pane.result.as_ref().unwrap().headline[0]
            .1
            .contains("4.00 ms")
    );
    set(&mut pane, 1, "1.5, loud");
    assert_eq!(field_error(&pane, 1), Some("'loud' is not a number"));
}

#[test]
fn ledwall_core_errors_on_their_field() {
    let mut pane = CalcPane::new(CalcKind::Ledwall);
    set(&mut pane, 10, "0");
    assert_eq!(
        field_error(&pane, 10),
        Some("must be greater than 0 (got 0)")
    );
    set(&mut pane, 10, "0.33");
    set(&mut pane, 0, "20000");
    assert!(field_error(&pane, 0).is_some_and(|e| e.contains("at most")));
    set(&mut pane, 0, "10");
    // No preset and no cabinet resolution.
    if let FieldKind::Choice { selected, .. } = &mut pane.form.fields[2].kind {
        *selected = 0;
    }
    pane.recompute();
    assert!(field_error(&pane, 2).is_some_and(|e| e.starts_with("choose a preset")));
}

#[test]
fn ledwall_shows_its_maps() {
    let mut pane = CalcPane::new(CalcKind::Ledwall);
    let text = pane.copy_text().unwrap();
    for want in [
        "LED wall",
        "Resolution: ",
        "Signal map",
        "Power map",
        "P 1",
        "┌",
        "Data ports",
    ] {
        assert!(text.contains(want), "missing {want:?}\n{text}");
    }
    let s = render_pane(&mut pane, 170, 48);
    assert!(
        s.contains("Resolution") && s.contains("Size") && s.contains("Power"),
        "{s}"
    );
    // The map is below: scroll to the end.
    for _ in 0..10 {
        pane.scroll_key(key(KeyCode::PageDown));
    }
    let s = render_pane(&mut pane, 170, 48);
    assert!(s.contains("P 1") || s.contains("C 1"), "{s}");
    // A wall too large to draw lists each group's cabinets.
    set(&mut pane, 0, "40");
    let led = pane.result.as_ref().unwrap();
    assert!(led.maps[0].cells.is_empty());
    assert!(!led.maps[0].counts.is_empty());
    assert!(pane.copy_text().unwrap().contains("cabinets"));
}

#[test]
fn blank_start_host_is_the_first_host() {
    let mut pane = CalcPane::new(CalcKind::Subnet);
    set(&mut pane, 1, "3");
    set(&mut pane, 2, "");
    let rows = &pane.result.as_ref().unwrap().rows;
    let dev = |n: &str| {
        rows.iter()
            .find(|(k, _, _)| k == n)
            .map(|(_, v, _)| v.clone())
    };
    assert_eq!(dev("Device 1").as_deref(), Some("192.168.1.1"), "{rows:?}");
    assert_eq!(dev("Device 3").as_deref(), Some("192.168.1.3"));
    // An explicit 0 is kept (as `--start-host 0`).
    set(&mut pane, 2, "0");
    let rows = &pane.result.as_ref().unwrap().rows;
    assert!(
        rows.iter()
            .any(|(k, v, _)| k == "Device 1" && v == "192.168.1.0"),
        "{rows:?}"
    );
}

#[test]
fn ledwall_preset_fallbacks_say_so() {
    let f = form(CalcKind::Ledwall);
    let unit = |label: &str| {
        f.fields
            .iter()
            .find(|fl| fl.label == label)
            .map(|fl| fl.unit)
    };
    for label in [
        "Cabinet px W",
        "Cabinet px H",
        "Cabinet W (mm)",
        "Cabinet H (mm)",
        "Peak / cabinet (W)",
        "Peak density (W/m2)",
        "Weight (kg)",
        "Brightness (nits)",
        "Recv cards / cabinet",
    ] {
        assert!(
            unit(label).is_some_and(|u| u.contains("0 = preset")),
            "{label}"
        );
    }
    assert_eq!(unit("Environment"), Some("empty = preset"));
    assert_eq!(unit("Max chain"), Some("0 = no limit"));
    // The hints fit beside the result from 140 columns (the body is beside the
    // 24-column list), Max chain being the lowest.
    let mut pane = CalcPane::new(CalcKind::Ledwall);
    for w in [140, 170] {
        let s = draw_with(w - 24, 48, |f| pane.render(f, f.area(), true, false));
        assert!(
            s.contains("empty = preset │") && s.contains("0 = no limit") && s.contains("RESULT"),
            "{w}\n{s}"
        );
    }
}

#[test]
fn cabinet_preset_jumps_by_letter() {
    use avlt_core::calc::led_cabinets::led_cabinets;
    let mut scr = ToolsScreen::default();
    scr.open(Tool::Calc(CalcKind::Ledwall));
    press(&mut scr, &[key(KeyCode::Down), key(KeyCode::Down)]);
    assert_eq!(scr.calc().unwrap().form.focus, 2, "the cabinet preset");
    let preset = |scr: &ToolsScreen| scr.calc().unwrap().form.choice(2);
    let start = preset(&scr);
    press(&mut scr, &[key(KeyCode::PageDown)]);
    assert_eq!(preset(&scr), start + 10);
    press(&mut scr, &[key(KeyCode::PageUp)]);
    assert_eq!(preset(&scr), start);
    // A letter jumps to the next key starting with it; the result follows.
    let target = led_cabinets()
        .iter()
        .position(|c| {
            !c.key
                .starts_with(led_cabinets()[0].key.chars().next().unwrap())
        })
        .unwrap();
    let letter = led_cabinets()[target].key.chars().next().unwrap();
    press(&mut scr, &[ch(letter.to_ascii_uppercase())]);
    assert_eq!(preset(&scr), target + 1, "after (none)");
    assert_eq!(scr.focus(), ToolsFocus::Form);
    let text = scr.calc().unwrap().copy_text().unwrap();
    assert!(text.contains(&led_cabinets()[target].key), "{text}");
    // Every preset key fits the value box, or is cut with an ellipsis.
    let longest = led_cabinets()
        .iter()
        .map(|c| c.key.chars().count())
        .max()
        .unwrap();
    let pane = scr.calc_of(CalcKind::Ledwall);
    if let FieldKind::Choice { selected, options } = &mut pane.form.fields[2].kind {
        let i = options
            .iter()
            .position(|o| o.chars().count() == longest)
            .unwrap();
        *selected = i;
        let key = options[i];
        let s = render_pane(pane, 170, 48);
        // Shown whole: the box is 24 columns, the arrows go when they do not fit.
        assert!(
            longest <= usize::from(crate::tui::widgets::VALUE_W),
            "{longest}"
        );
        assert!(s.contains(key), "{key}\n{s}");
    }
}

#[test]
fn form_keys_are_text_in_tools() {
    let mut a = app();
    a.handle(Event::Key(ch('8')));
    assert_eq!(a.tab(), Tab::Tools);
    assert!(!a.text_focus(), "the list has the focus");
    a.handle(Event::Key(key(KeyCode::Enter)));
    assert!(a.text_focus(), "the form has the focus");
    // CIDR is the first field: type at its end.
    for c in ['q', '1', '?'] {
        assert!(
            a.handle(Event::Key(ch(c))).is_empty(),
            "{c:?} quits nothing"
        );
    }
    assert_eq!(a.tab(), Tab::Tools);
    let s = draw(&mut a, 170, 48);
    assert!(s.contains("192.168.1.0/24q1?"), "{s}");
    assert!(!s.contains("HELP"), "? typed, no help:\n{s}");
    // Esc back to the list: then digits switch tabs again.
    a.handle(Event::Key(key(KeyCode::Esc)));
    assert!(!a.text_focus());
    a.handle(Event::Key(ch('1')));
    assert_eq!(a.tab(), Tab::Home);
}

#[test]
fn palette_opens_calculator() {
    let mut a = app();
    let mut cfg = TuiConfig::default();
    for k in avlt_core::config::ToolSet::KEYS {
        cfg.tools.set(k, true);
    }
    a.apply_config(cfg);
    a.handle(Event::Key(KeyEvent::new(
        KeyCode::Char('p'),
        KeyModifiers::CONTROL,
    )));
    for c in "calc subnet".chars() {
        a.handle(Event::Key(ch(c)));
    }
    a.handle(Event::Key(key(KeyCode::Enter)));
    assert_eq!(a.tab(), Tab::Tools);
    assert_eq!(a.tools().tool(), Tool::Calc(CalcKind::Subnet));
    assert_eq!(a.tools().focus(), ToolsFocus::Form);
    let s = draw(&mut a, 170, 48);
    assert!(
        s.contains("IPv4 subnet") && s.contains("192.168.1.254"),
        "{s}"
    );
    // Another calculator, and a media command.
    let p = &a.palette;
    let target = |title: &str| p.base.iter().find(|e| e.title == title).map(|e| e.target);
    assert_eq!(
        target("calc ledwall"),
        Some(Target::Tool(Tool::Calc(CalcKind::Ledwall)))
    );
    assert_eq!(target("media convert"), Some(Target::Tool(Tool::Media)));
    assert_eq!(target("util timer"), Some(Target::Tool(Tool::Timer)));
    assert_eq!(
        target("ndi check"),
        Some(Target::Video(
            crate::tui::screens::video::VideoPane::NdiCheck
        ))
    );
    a.handle(Event::Key(key(KeyCode::Esc)));
    a.handle(Event::Key(KeyEvent::new(
        KeyCode::Char('p'),
        KeyModifiers::CONTROL,
    )));
    for c in "media convert".chars() {
        a.handle(Event::Key(ch(c)));
    }
    a.handle(Event::Key(key(KeyCode::Enter)));
    assert_eq!(a.tools().tool(), Tool::Media);
    assert_eq!(a.tools().focus(), ToolsFocus::Form, "ready to type");
    let s = draw(&mut a, 170, 48);
    assert!(s.contains("MEDIA") && s.contains("QUEUE"), "{s}");
}

#[test]
fn list_moves_and_copies() {
    let mut scr = ToolsScreen::default();
    assert_eq!(scr.tool(), Tool::Calc(CalcKind::Subnet));
    let fx = press(&mut scr, &[ch('c')]);
    assert!(
        matches!(fx.as_slice(), [Effect::Copy(t)] if t.contains("192.168.1.254") && t.contains("Hosts")),
        "{fx:?}"
    );
    press(&mut scr, &[key(KeyCode::Down), key(KeyCode::Down)]);
    assert_eq!(scr.tool(), Tool::Calc(CalcKind::Ledwall));
    press(&mut scr, &[key(KeyCode::End)]);
    assert_eq!(scr.tool(), Tool::Timer);
    press(&mut scr, &[key(KeyCode::Down), key(KeyCode::Enter)]);
    assert_eq!(scr.tool(), Tool::Timer);
    assert_eq!(scr.focus(), ToolsFocus::Form);
    assert!(press(&mut scr, &[ch('c')]).is_empty());
    press(&mut scr, &[key(KeyCode::Esc)]);
    assert_eq!(scr.focus(), ToolsFocus::List);
    press(&mut scr, &[key(KeyCode::Home), key(KeyCode::Up)]);
    assert_eq!(scr.tool(), Tool::Calc(CalcKind::Subnet));
    // An error: nothing copied.
    scr.calc_of(CalcKind::Subnet).form.fields[0] = scr.calc_of(CalcKind::Subnet).form.fields[0]
        .clone()
        .with_value("x");
    scr.calc_of(CalcKind::Subnet).recompute();
    assert!(press(&mut scr, &[ch('c')]).is_empty());
}

#[test]
fn typing_recomputes_and_values_persist() {
    let mut scr = ToolsScreen::default();
    scr.open(Tool::Calc(CalcKind::Subnet));
    // `/24` → `/2`: a /2 network.
    press(&mut scr, &[key(KeyCode::Backspace)]);
    assert_eq!(
        scr.calc().unwrap().result.as_ref().unwrap().headline[1].1,
        "1,073,741,822"
    );
    // Enter moves to the next field; Tab wraps; Esc goes to the list.
    press(&mut scr, &[key(KeyCode::Enter)]);
    assert_eq!(scr.calc().unwrap().form.focus, 1);
    press(&mut scr, &[key(KeyCode::Esc)]);
    assert_eq!(scr.focus(), ToolsFocus::List);
    assert!(!scr.text_focus());
    // Another calculator and back: the value stayed.
    press(
        &mut scr,
        &[key(KeyCode::Down), key(KeyCode::Up), key(KeyCode::Enter)],
    );
    assert_eq!(scr.focus(), ToolsFocus::Form);
    assert_eq!(scr.calc().unwrap().form.text(0), "192.168.1.0/2");
    // A choice changes with ←→ and recomputes.
    scr.open(Tool::Calc(CalcKind::Cable));
    press(&mut scr, &[key(KeyCode::Right)]);
    let e = scr.calc().unwrap().result.as_ref().unwrap_err();
    assert_eq!(e.fields[0].0, 4, "coax needs its attenuation: {e:?}");
}

#[test]
fn mouse_selects_and_focuses() {
    let mut scr = ToolsScreen::default();
    let s = draw_with(170, 40, |f| scr.render(f, f.area()));
    let (x, y) = s
        .lines()
        .enumerate()
        .find_map(|(y, l)| l.find("LED wall").map(|x| (l[..x].chars().count(), y)))
        .unwrap();
    let click = |x: usize, y: usize| MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: u16::try_from(x).unwrap(),
        row: u16::try_from(y).unwrap(),
        modifiers: KeyModifiers::NONE,
    };
    scr.on_mouse(click(x, y));
    assert_eq!(scr.tool(), Tool::Calc(CalcKind::Ledwall));
    assert_eq!(scr.focus(), ToolsFocus::List);
    // A click on the field the form already has focused (the first) still focuses the
    // form; then another field.
    draw_with(170, 40, |f| scr.render(f, f.area()));
    let (fx, fy) = draw_with(170, 40, |f| scr.render(f, f.area()))
        .lines()
        .enumerate()
        .find_map(|(y, l)| l.find("Cabinets wide").map(|x| (l[..x].chars().count(), y)))
        .unwrap();
    assert_eq!(scr.calc().unwrap().form.focus, 0);
    scr.on_mouse(click(fx, fy));
    assert_eq!(scr.focus(), ToolsFocus::Form);
    press(&mut scr, &[key(KeyCode::Esc)]);
    assert_eq!(scr.focus(), ToolsFocus::List);
    scr.on_mouse(click(fx, fy + 1));
    assert_eq!(scr.focus(), ToolsFocus::Form);
    assert_eq!(scr.calc().unwrap().form.focus, 1);
    // A click on the result panel does not.
    press(&mut scr, &[key(KeyCode::Esc)]);
    scr.on_mouse(click(150, 20));
    assert_eq!(scr.focus(), ToolsFocus::List);
}

#[test]
fn renders_each_calc() {
    for (w, h) in [(100, 30), (170, 48), (140, 30)] {
        let mut scr = ToolsScreen::default();
        for tool in Tool::ALL {
            scr.open(tool);
            let s = draw_with(w, h, |f| scr.render(f, f.area()));
            assert!(
                s.contains("TOOLS") && s.contains("CALC"),
                "{w}×{h} {tool:?}\n{s}"
            );
            if let Tool::Calc(k) = tool {
                assert!(s.contains(k.title()), "{w}×{h} {k:?}\n{s}");
                assert!(s.contains("RESULT"), "{w}×{h} {k:?}\n{s}");
            } else if tool == Tool::Media {
                assert!(s.contains("QUEUE"), "{w}×{h} {tool:?}\n{s}");
            } else if tool == Tool::Ndi {
                assert!(s.contains("NDI TOOLS"), "{w}×{h} {tool:?}\n{s}");
            } else {
                let title = tool.title().to_uppercase();
                assert!(s.contains(&title), "{w}×{h} {tool:?}\n{s}");
            }
        }
    }
    // The whole app, and tiny areas.
    let mut a = app();
    a.go_to(Target::Tool(Tool::Calc(CalcKind::Ledwall)), &mut Vec::new());
    for (w, h) in [(100, 30), (170, 48)] {
        let s = draw(&mut a, w, h);
        assert!(s.contains("8 Tools") && s.contains("Esc"), "{s}");
    }
    let mut scr = ToolsScreen::default();
    for (w, h) in [(0, 0), (1, 1), (10, 3), (30, 8)] {
        draw_with(w, h, |f| scr.render(f, f.area()));
    }
}

#[test]
#[ignore = "prints calculators: cargo test -p avlt show_tools -- --ignored --nocapture"]
fn show_tools() {
    let mut a = app();
    for kind in [
        CalcKind::Subnet,
        CalcKind::Ledwall,
        CalcKind::Screen,
        CalcKind::Dsp,
    ] {
        a.go_to(Target::Tool(Tool::Calc(kind)), &mut Vec::new());
        println!("{}", draw(&mut a, 170, 48));
        println!("{}", draw(&mut a, 100, 30));
    }
    a.handle(Event::Key(key(KeyCode::Backspace)));
    a.handle(Event::Key(ch('x')));
    println!("{}", draw(&mut a, 170, 48));
    a.go_to(Target::Tool(Tool::Media), &mut Vec::new());
    println!("{}", draw(&mut a, 100, 30));
}
