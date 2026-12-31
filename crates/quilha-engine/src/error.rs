use std::path::PathBuf;

use quilha_assets::{AdaptError, AssetError};
use quilha_render::RenderError;
use thiserror::Error;
use winit::error::{EventLoopError, OsError};

use crate::ScriptError;
use crate::scene::LightFileError;

/// Everything that can stop [`run`](crate::run), [`capture`](crate::capture) or
/// [`bake`](crate::bake).
#[derive(Debug, Error)]
pub enum EngineError {
    #[error(transparent)]
    Render(#[from] RenderError),

    #[error(transparent)]
    Asset(#[from] AssetError),

    /// A valid model that this GPU cannot take.
    #[error("model {}: {source}", path.display())]
    Model { path: PathBuf, source: RenderError },

    /// Clips that this model cannot play.
    #[error("{} cannot play on {}: {reason}", file.display(), model.display())]
    Clips {
        file: PathBuf,
        model: PathBuf,
        reason: AdaptError,
    },

    #[error("the window system failed: {0}. A graphical session is required to open a window")]
    EventLoop(#[from] EventLoopError),

    #[error("there are no frames to profile. Measure at least 1, as in --frames 1")]
    NoFramesToProfile,

    #[error("there is no scene file to keep the light next to. Save the scene and bake that file")]
    NoSceneFile,

    #[error(
        "there is nothing to bake in {}. Add a LightVolume (or a ReflectionProbe) to an entity, \
         with a Transform whose scale is the size of the room",
        path.display()
    )]
    NothingToBake { path: PathBuf },

    #[error(
        "{}: this material does not fit on the GPU along with the others, and the light \
         without it would be wrong. Use fewer pixels in the recipes or smaller images",
        path.display()
    )]
    HeavyMaterial { path: PathBuf },

    #[error(
        "{}: a 2D scene has no light to bake. Its sprites show the colors of their images, so \
         there is no need to bake it",
        path.display()
    )]
    FlatBake { path: PathBuf },

    /// The file where the light would go is something else.
    #[error(
        "{} is not a light file of Quilha, so it was not replaced. Move it away, or save the \
         scene under another name",
        path.display()
    )]
    NotOurLight { path: PathBuf },

    #[error(transparent)]
    Light(#[from] LightFileError),

    #[error(transparent)]
    Script(#[from] ScriptError),

    #[error(
        "the scene has no entity with the id {id:?}, which the game needs. Give that id to the \
         right entity, or add it"
    )]
    NoEntity { id: String },

    #[error("could not save the light in {}: {source}. Check the folder and its permissions", path.display())]
    SaveLight {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("could not create the window: {0}")]
    Window(#[from] OsError),
}
