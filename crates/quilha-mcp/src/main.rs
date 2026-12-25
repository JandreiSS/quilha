//! `quilha-mcp`: serves a project over stdin and stdout.

#![deny(clippy::print_stdout)]

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use quilha_engine::Project;
use quilha_mcp::{ServeError, serve};

/// Serves the scenes of a project to an AI, over the Model Context Protocol
///
/// It talks over stdin and stdout, so it is started by an MCP client and not by
/// hand. It opens no window, no network port and no sound, and touches nothing
/// outside of the project folder.
#[derive(Parser)]
#[command(name = "quilha-mcp", version)]
struct Cli {
    /// Folder that holds the scenes and models
    #[arg(long, value_name = "FOLDER", default_value = ".")]
    project: PathBuf,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    quilha_core::init_logging();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), ServeError> {
    // From inside of it every path is relative, so that no message shows where
    // the project is in the computer.
    std::env::set_current_dir(&cli.project).map_err(|source| ServeError::Folder {
        path: cli.project,
        source,
    })?;
    serve(Project::open(".".as_ref())?)
}
