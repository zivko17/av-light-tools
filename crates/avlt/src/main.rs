//! avlt: AV / lighting / IT field toolbox.
#![forbid(unsafe_code)]

mod cli;
mod gui;
mod jobs;
mod tui;

use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

use clap::{CommandFactory, Parser};

use cli::Cli;
use cli::output::Out;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let out = Out::new(cli.json);
    let Some(command) = cli.command else {
        // Double-click in Explorer (Windows made a console just for this process): try to
        // maximize the window, then open the TUI. From a terminal: the TUI too, unless
        // stdout is redirected, where the help is more useful.
        if avlt_platform::console::owns_console_alone() {
            avlt_platform::console::maximize_window();
            let result = tui::run();
            let failed = result.is_err();
            let code = finish(result, &out);
            if failed {
                // The console closes with avlt: keep the error readable.
                wait_for_enter(&mut std::io::stderr(), &mut std::io::stdin().lock());
            }
            return code;
        }
        if std::io::stdout().is_terminal() {
            return finish(tui::run(), &out);
        }
        return match Cli::command().print_help() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        };
    };
    finish(cli::run(command, &out), &out)
}

/// Asks for Enter and waits for it (or for the end of the input).
fn wait_for_enter(w: &mut impl Write, r: &mut impl BufRead) {
    let _ = write!(w, "Press Enter to close.");
    let _ = w.flush();
    let _ = r.read_line(&mut String::new());
}

/// The exit code of a command, printing its error.
fn finish(result: avlt_core::Result<()>, out: &Out) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            out.err(&e.to_string());
            ExitCode::from(u8::try_from(e.exit_code()).unwrap_or(1))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_for_enter_prompts_and_reads_a_line() {
        let mut shown = Vec::new();
        let mut input: &[u8] = b"\nleft";
        wait_for_enter(&mut shown, &mut input);
        assert_eq!(shown, b"Press Enter to close.");
        assert_eq!(input, b"left");
    }
}
