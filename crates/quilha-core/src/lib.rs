//! Foundations shared by every Quilha crate: logging and time.

mod time;

pub use time::{FIXED_DT, FrameClock};

use std::fs::File;
use std::io::IsTerminal;
use std::sync::Mutex;

use tracing_subscriber::EnvFilter;

/// The Vulkan loader warns about harmless registry lookups on Windows, so only
/// its errors are shown. Validation problems arrive as errors.
const DEFAULT_LOG: &str =
    "info,wgpu_core=warn,wgpu_hal=warn,wgpu_hal::vulkan::instance=error,naga=warn,winit=warn";

/// Starts logging to stderr, keeping stdout free for command output.
///
/// The level comes from `QUILHA_LOG` (for example `QUILHA_LOG=debug`) and
/// defaults to `info`, with the graphics libraries limited to warnings.
pub fn init_logging() {
    let (filter, choice) = filter();
    // Fails only if logging was already started, which is harmless.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .without_time()
        .try_init();
    warn_about(choice);
}

/// [`init_logging`] to `file`, for a program that has no console.
pub fn init_logging_to(file: File) {
    let (filter, choice) = filter();
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(Mutex::new(file))
        .with_ansi(false)
        .without_time()
        .try_init();
    warn_about(choice);
}

/// The filter of `QUILHA_LOG`, and what to say if it cannot be read.
fn filter() -> (EnvFilter, Option<String>) {
    let choice = std::env::var("QUILHA_LOG").unwrap_or_default();
    match choice.trim() {
        "" => (EnvFilter::new(DEFAULT_LOG), None),
        text => match EnvFilter::try_new(text) {
            Ok(filter) => (filter, None),
            Err(error) => (
                EnvFilter::new(DEFAULT_LOG),
                Some(format!(
                    "ignoring QUILHA_LOG={choice}: {error}. Example: QUILHA_LOG=debug"
                )),
            ),
        },
    }
}

/// Said only once logging has started.
fn warn_about(problem: Option<String>) {
    if let Some(problem) = problem {
        tracing::warn!("{problem}");
    }
}
