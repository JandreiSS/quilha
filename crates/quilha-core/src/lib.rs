//! Foundations shared by every Quilha crate: logging and time.

mod time;

pub use time::{FIXED_DT, FrameClock};

use std::io::IsTerminal;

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
    let choice = std::env::var("QUILHA_LOG").unwrap_or_default();
    let (filter, invalid) = match choice.trim() {
        "" => (EnvFilter::new(DEFAULT_LOG), None),
        text => match EnvFilter::try_new(text) {
            Ok(filter) => (filter, None),
            Err(error) => (EnvFilter::new(DEFAULT_LOG), Some(error)),
        },
    };
    // Fails only if logging was already started, which is harmless.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .without_time()
        .try_init();
    if let Some(error) = invalid {
        tracing::warn!("ignoring QUILHA_LOG={choice}: {error}. Example: QUILHA_LOG=debug");
    }
}
