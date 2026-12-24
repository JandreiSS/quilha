//! The files that `Model` components refer to.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path};

use bevy_ecs::world::World;
use quilha_assets::load_gltf;
use quilha_render::{Gpu, MeshInstance, Renderer};

use super::{ComponentData, Document, Model, Problem, SceneError, SceneErrors};
use crate::{EngineError, upload_model};

/// Models on the GPU by [`Model::path`], placed relative to their entity.
pub type Models = HashMap<String, Vec<MeshInstance>>;

/// The [`fingerprint`](quilha_assets::Model::fingerprint) of models by
/// [`Model::path`].
pub(crate) type Fingerprints = HashMap<String, u64>;

/// Models on the CPU by [`Model::path`]: what physics needs of them.
pub(crate) type ModelFiles = BTreeMap<String, quilha_assets::Model>;

/// Reads each model of `world` once. Paths are relative to `folder`.
pub(crate) fn read_models(world: &mut World, folder: &Path) -> Result<ModelFiles, EngineError> {
    let mut query = world.query::<&Model>();
    let paths: BTreeSet<&str> = query.iter(world).map(|model| model.path.as_str()).collect();
    let mut files = ModelFiles::new();
    for path in paths {
        files.insert(path.to_owned(), load_gltf(&folder.join(path))?);
    }
    Ok(files)
}

/// Sends the models to the GPU and drops their images, which nothing else uses:
/// `files` cannot be sent again. `folder` is only for errors.
pub(crate) fn upload_models(
    files: &mut ModelFiles,
    folder: &Path,
    gpu: &Gpu,
    renderer: &mut Renderer,
) -> Result<(Models, Fingerprints), EngineError> {
    let (mut models, mut fingerprints) = (Models::new(), Fingerprints::new());
    for (path, model) in files {
        let parts = upload_model(model, gpu, renderer).map_err(|source| EngineError::Model {
            path: folder.join(path),
            source,
        })?;
        models.insert(path.clone(), parts);
        fingerprints.insert(path.clone(), model.fingerprint());
        model.images = Vec::new();
    }
    Ok((models, fingerprints))
}

/// Windows finds `Boat.glb` when asked for `boat.glb`, but Linux does not.
fn wrong_case(file: &Path) -> Option<String> {
    let real = file.canonicalize().ok()?;
    // Up to the first `..`, both paths end with the same folders.
    let written = file.components().rev();
    for (written, real) in written.zip(real.components().rev()) {
        let (Component::Normal(written), Component::Normal(real)) = (written, real) else {
            break;
        };
        if written != real && written.eq_ignore_ascii_case(real) {
            return Some(format!(
                "{}: the name on disk is {real:?}, not {written:?}. Write it with the same upper \
                 and lower case, or the scene will not open on Linux",
                file.display()
            ));
        }
    }
    None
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
                let file = folder.join(&model.path);
                match load_gltf(&file) {
                    Ok(_) => wrong_case(&file),
                    Err(error) => Some(error.to_string()),
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_case_of_file_names_matters() {
        let folder = std::env::temp_dir().join(format!("quilha-case-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Boat.glb"), "").unwrap();
        let right = wrong_case(&folder.join("Boat.glb"));
        let wrong = wrong_case(&folder.join("boat.glb"));
        // Where case matters, the wrong name is simply not found.
        let found = folder.join("boat.glb").exists();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(right, None);
        assert_eq!(wrong.is_some(), found);
    }
}
