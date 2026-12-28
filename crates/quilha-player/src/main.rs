//! Opens a packaged game: the one described by the `game.ron` beside this program.
//!
//! A release build has no console. What goes wrong is written to `erro.txt`,
//! which is opened for the player.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::IsTerminal;
use std::panic;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;

use quilha_player::{execute, open_with_notepad, report_fatal};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    // Without a window there is nobody to open a file for.
    let headless = args.iter().any(|arg| arg == "--play");
    let console = std::io::stderr().is_terminal();
    let program = std::env::current_exe();
    let folder = program
        .ok()
        .and_then(|program| program.parent().map(PathBuf::from))
        .unwrap_or_default();

    let default_hook = panic::take_hook();
    let panics = folder.clone();
    panic::set_hook(Box::new(move |info| {
        // A thread of the audio or of the driver that dies leaves the game running.
        if thread::current().name() != Some("main") {
            tracing::error!("{info}");
            default_hook(info);
            return;
        }
        let cause = format!("o programa parou por um erro interno: {info}");
        let advice = "Abra o jogo de novo. Se repetir, envie este arquivo e o log.txt a quem \
                      entregou o jogo.";
        let mut open = open_with_notepad;
        report_fatal(&panics, &cause, advice, headless, console, &mut open);
        std::process::exit(1);
    }));

    ExitCode::from(execute(args, &folder, console, &mut open_with_notepad))
}
