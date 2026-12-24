use std::path::PathBuf;

use quilha_assets::AssetError;
use quilha_render::RenderError;
use thiserror::Error;
use winit::error::{EventLoopError, OsError};

/// Everything that can stop [`run`](crate::run) or [`capture`](crate::capture).
#[derive(Debug, Error)]
pub enum EngineError {
    #[error(transparent)]
    Render(#[from] RenderError),

    #[error(transparent)]
    Asset(#[from] AssetError),

    /// A valid model that this GPU cannot take.
    #[error("model {}: {source}", path.display())]
    Model { path: PathBuf, source: RenderError },

    #[error("the window system failed: {0}. A graphical session is required to open a window")]
    EventLoop(#[from] EventLoopError),

    #[error("there are no frames to profile. Measure at least 1, as in --frames 1")]
    NoFramesToProfile,

    #[error("could not create the window: {0}")]
    Window(#[from] OsError),
}
