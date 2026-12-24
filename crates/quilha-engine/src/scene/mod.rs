//! Scenes as data: components, entity records, their schema and their errors.

mod command;
mod component;
mod document;
mod entity;
mod error;
mod format;
mod light_file;
mod models;
mod player;
mod schema;
mod validate;
mod world;

pub use component::*;
pub use entity::*;
pub use error::*;
pub use light_file::*;
pub use schema::*;
// Some of these have nothing public to re-export at times.
#[allow(unused_imports)]
pub use {command::*, document::*, format::*, models::*, player::*, validate::*, world::*};

// What baking and physics take from here.
pub(crate) use format::write_atomic;
pub(crate) use light_file::{scene_key, static_entities};
pub(crate) use models::{ModelFiles, read_models, upload_models};
#[cfg(test)]
pub(crate) use world::remember_places;
pub(crate) use world::{Motion, bake_settings, descend};

/// The one RON dialect of scenes and command lists: `Material(color: ...)`
/// without doubled parentheses and `parent: "lamp"` without `Some`.
pub(crate) fn ron_options() -> ron::Options {
    use ron::extensions::Extensions;
    ron::Options::default()
        .with_default_extension(Extensions::UNWRAP_VARIANT_NEWTYPES | Extensions::IMPLICIT_SOME)
}
