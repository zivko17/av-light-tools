//! CLI contract: command tree, help and exit codes.

use std::process::{Command, Output};

fn avlt(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_avlt"))
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("cannot run avlt: {e}"))
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// Groups whose subcommands are still stubs: none left (every group has its own `cli_*.rs`).
const GROUPS: [(&str, &[&str]); 0] = [];

#[test]
fn help_lists_all_groups() {
    let o = avlt(&["--help"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let out = stdout(&o);
    for group in ["calc", "edid", "net", "sys", "media", "ndi", "util", "tui"] {
        assert!(out.contains(group), "help is missing '{group}':\n{out}");
    }
    // `gui` is a hidden alias of `tui`: it still works but is not listed.
    assert!(
        !out.lines().any(|l| l.trim_start().starts_with("gui ")),
        "help lists the hidden 'gui':\n{out}"
    );
    assert!(out.contains("--json"), "help is missing --json:\n{out}");
}

#[test]
fn no_args_prints_help_and_exits_0() {
    let o = avlt(&[]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(stdout(&o).contains("Usage:"), "{}", stdout(&o));
}

#[test]
fn every_subcommand_exists_and_is_a_stub() {
    for (group, leaves) in GROUPS {
        for leaf in leaves {
            let o = avlt(&[group, leaf]);
            assert_eq!(
                o.status.code(),
                Some(1),
                "avlt {group} {leaf}: {}",
                stderr(&o)
            );
            assert!(
                stderr(&o).contains("not implemented"),
                "avlt {group} {leaf}: {}",
                stderr(&o)
            );
        }
    }
}

#[test]
fn json_flag_is_global() {
    for args in [
        ["--json", "edid", "info", "no_such_edid.bin"],
        ["edid", "info", "no_such_edid.bin", "--json"],
    ] {
        let o = avlt(&args);
        // Accepted in both positions: the command runs and fails on the missing file.
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", stderr(&o));
        assert!(
            stderr(&o).contains("File not found"),
            "{args:?}: {}",
            stderr(&o)
        );
    }
}

#[test]
fn gui_alias_is_hidden_and_opens_tui() {
    // `avlt gui` itself opens the terminal UI, which a test cannot drive; its help must work.
    let o = avlt(&["gui", "--help"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    assert!(stdout(&o).contains("terminal UI"), "{}", stdout(&o));
}

#[test]
fn unknown_subcommand_is_usage_error() {
    let o = avlt(&["calc", "nope"]);
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    let o = avlt(&["frobnicate"]);
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
}

#[test]
fn piped_output_has_no_colour_and_json_stdout_stays_clean() {
    let o = avlt(&["--json", "edid", "info", "no_such_edid.bin"]);
    assert!(!stderr(&o).contains('\x1b'), "{:?}", stderr(&o));
    assert!(stderr(&o).starts_with("error: "), "{:?}", stderr(&o));
    assert!(stdout(&o).is_empty(), "{:?}", stdout(&o));
}
