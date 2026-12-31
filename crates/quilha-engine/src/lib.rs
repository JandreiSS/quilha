//! Quilha's engine: what a game implements ([`App`]) and the two ways of
//! driving it, in a window ([`run`]) or headless to an image ([`capture`]).
//! [`profile`](fn@profile) measures how long the headless frames take.

mod animation;
mod app;
mod audio;
mod bake;
mod camera;
mod capture;
mod character;
mod character2d;
mod error;
mod game;
mod gestures;
mod input;
mod locomotion;
mod model;
mod physics;
mod physics2d;
mod profile;
mod project;
#[cfg(test)]
#[path = "../../quilha-render/tests/common/rays.rs"]
mod rays;
pub mod scene;
mod script;
mod window;

pub use animation::rest_poses;
pub use app::{App, CursorMode, WindowMode, follow_choices};
pub use audio::{Audio, Play, Sound, SoundData, Voice};
pub use bake::bake;
pub use camera::FlyCamera;
pub use capture::{CaptureLight, CaptureOptions, capture, capture_after, simulate};
pub use character::{Eye, WalkerState};
pub use character2d::Walker2dState;
pub use error::EngineError;
pub use game::{
    AnimationReport, EntityReport, Game, GameApp, Report, SoundReport, Stage, Walker2dReport,
    WalkerReport,
};
pub use input::{Action, Input};
pub use model::upload_model;
pub use physics::{Impact, Physics, RayHit};
pub use physics2d::{Impact2d, Physics2d, RayHit2d};
pub use profile::{
    Device, PassProfile, Profile, ProfileOptions, Spread, Times, profile, profile_with,
};
pub use project::{Asset, AssetKind, Project, ProjectError};
pub use script::{InputScript, ScriptError};
pub use window::{RunOptions, run};

pub use bevy_ecs as ecs;
pub use glam;
pub use quilha_assets as assets;
pub use quilha_render as render;
