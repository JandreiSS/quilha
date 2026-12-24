//! The files that `Model` components refer to.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use bevy_ecs::world::World;
use quilha_assets::{AssetError, load_gltf};
use quilha_render::{Gpu, MeshInstance, Renderer};

use super::{ComponentData, Document, Model, Problem, SceneError, SceneErrors};
use crate::{EngineError, upload_model};

/// Models on the GPU by [`Model::path`], placed relative to their entity.
pub type Models = HashMap<String, Vec<MeshInstance>>;

/// Loads each model of `world` once. Paths are relative to `folder`.
pub(super) fn load_models(
    world: &mut World,
    folder: &Path,
    gpu: &Gpu,
    renderer: &mut Renderer,
) -> Result<Models, EngineError> {
    let mut query = world.query::<&Model>();
    let paths: BTreeSet<&str> = query.iter(world).map(|model| model.path.as_str()).collect();
    paths
        .into_iter()
        .map(|path| {
            let model = load_gltf(&folder.join(path))?;
            Ok((path.to_owned(), upload_model(&model, gpu, renderer)?))
        })
        .collect()
}

/// Reads every model file of the scene and reports all that do not load.
/// Needs no GPU.
pub fn check_models(document: &Document) -> Result<(), SceneErrors> {
    let folder = document.path().and_then(Path::parent);
    let folder = folder.unwrap_or(Path::new(""));
    let mut results: HashMap<&str, Option<String>> = HashMap::new();
    let mut errors = Vec::new();
    for entity in document.entities() {
        for data in &entity.components {
            let ComponentData::Model(model) = data else {
                continue;
            };
            let failure = results.entry(&model.path).or_insert_with(|| {
                let loaded = load_gltf(&folder.join(&model.path));
                loaded.err().map(|error: AssetError| error.to_string())
            });
            if let Some(message) = failure {
                errors.push(SceneError {
                    file: document.path().map(Path::to_owned),
                    entity: Some(entity.id.clone()),
                    ..Problem::BadModel(message.clone()).into()
                });
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(SceneErrors(errors))
    }
}
