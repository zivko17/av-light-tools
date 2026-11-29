//! avlt: AV / lighting / IT field toolbox.
#![forbid(unsafe_code)]

mod cli;
mod gui;
mod jobs;
mod tui;

use std::io::IsTerminal;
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
            return finish(tui::run(), &out);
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
