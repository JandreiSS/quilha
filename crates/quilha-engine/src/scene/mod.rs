//! Scenes as data: components, entity records, their schema and their errors.

mod command;
mod component;
mod document;
mod entity;
mod error;
mod format;
mod history;
mod light_file;
mod material_file;
mod models;
mod pick;
mod player;
mod preview;
mod schema;
mod sprites;
mod surfaces;
mod validate;
mod world;

pub use component::*;
pub use entity::*;
pub use error::*;
pub use light_file::*;
pub use material_file::*;
pub use pick::Ray;
pub use preview::Preview;
pub use schema::*;
pub use sprites::{SpriteImages, check_sprites, extract_sprites};
pub use surfaces::{Materials, check_material, check_materials, material_images};
// Some of these have nothing public to re-export at times.
#[allow(unused_imports)]
pub use {command::*, document::*, format::*, models::*, player::*, validate::*, world::*};

// What baking and physics take from here.
pub(crate) use format::write_atomic;
pub(crate) use light_file::{is_replaceable_light, scene_key, static_entities};
pub(crate) use models::{ClipFiles, ModelFiles, read_models, upload_models};
pub(crate) use sprites::advance_sprites;
pub(crate) use surfaces::{MATERIAL_BUDGET, load_materials, wanted_materials};
pub(crate) use world::{Motion, bake_settings, descend, remember_places};

/// The one RON dialect of scenes and command lists: `Material(color: ...)`
/// without doubled parentheses and `parent: "lamp"` without `Some`.
pub(crate) fn ron_options() -> ron::Options {
    use ron::extensions::Extensions;
    ron::Options::default()
        .with_default_extension(Extensions::UNWRAP_VARIANT_NEWTYPES | Extensions::IMPLICIT_SOME)
}
