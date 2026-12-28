//! The files that `Model` components refer to.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path};

use bevy_ecs::world::World;
use quilha_assets::load_gltf;
use quilha_render::{Gpu, MeshInstance, Renderer};

use super::{ComponentData, ComponentKind, Document, Model, Problem, SceneError, SceneErrors};
use crate::animation::Rig;
use crate::{EngineError, upload_model};

/// Models on the GPU by [`Model::path`].
pub type Models = HashMap<String, GpuModel>;

/// What to draw for a model.
#[derive(Debug, Clone, Default)]
pub struct GpuModel {
    /// Placed relative to the entity. `pose` is an index to the skins of `rig`.
    pub(super) parts: Vec<MeshInstance>,
    pub(super) rig: Option<Rig>,
}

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
        fingerprints.insert(path.clone(), model.fingerprint());
        let sent = send(model, &folder.join(path), gpu, renderer)?;
        models.insert(path.clone(), sent);
    }
    Ok((models, fingerprints))
}

/// Sends one model to the GPU and drops its images. `file` is only for errors.
pub(super) fn send(
    model: &mut quilha_assets::Model,
    file: &Path,
    gpu: &Gpu,
    renderer: &mut Renderer,
) -> Result<GpuModel, EngineError> {
    let parts = upload_model(model, gpu, renderer).map_err(|source| EngineError::Model {
        path: file.to_owned(),
        source,
    })?;
    model.images = Vec::new();
    let rig = Rig::of(model);
    Ok(GpuModel { parts, rig })
}

/// What is wrong with [`Animation::clip`](super::Animation::clip), if anything.
pub(super) fn missing_clip(rig: &Rig, clip: &str, path: &str) -> Option<Problem> {
    rig.names_without(clip).map(|known| Problem::MissingClip {
        clip: clip.to_owned(),
        path: path.to_owned(),
        known,
    })
}

/// Windows finds `Boat.glb` when asked for `boat.glb`, but Linux does not.
pub(super) fn wrong_case(file: &Path) -> Option<String> {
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

/// Reads every model file of the scene and reports all that do not load, and the
/// clips that they do not have. Needs no GPU.
pub fn check_models(document: &Document) -> Result<(), SceneErrors> {
    let folder = document.path().and_then(Path::parent);
    let folder = folder.unwrap_or(Path::new(""));
    let mut results: HashMap<&str, Result<Option<Rig>, String>> = HashMap::new();
    let mut errors = Vec::new();
    for entity in document.entities() {
        for data in &entity.components {
            let ComponentData::Model(model) = data else {
                continue;
            };
            let result = results.entry(&model.path).or_insert_with(|| {
                let file = folder.join(&model.path);
                match load_gltf(&file) {
                    Ok(model) => wrong_case(&file).map_or_else(|| Ok(Rig::of(&model)), Err),
                    Err(error) => Err(error.to_string()),
                }
            });
            let problem = match (result, entity.component(ComponentKind::Animation)) {
                (Err(message), _) => Problem::BadModel(message.clone()),
                (Ok(Some(rig)), Some(ComponentData::Animation(animation))) => {
                    let Some(problem) = missing_clip(rig, &animation.clip, &model.path) else {
                        continue;
                    };
                    problem
                }
                (Ok(None), Some(_)) => {
                    tracing::warn!(
                        "entity \"{}\": its Animation does nothing, as {:?} has no skin. Export \
                         the model with its skeleton, or remove the Animation",
                        entity.id,
                        model.path
                    );
                    continue;
                }
                (Ok(_), _) => continue,
            };
            errors.push(SceneError {
                file: document.path().map(Path::to_owned),
                entity: Some(entity.id.clone()),
                ..problem.into()
            });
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
    use crate::animation::tests::{Folder, figure};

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

    #[test]
    fn clips_are_looked_for_in_the_model() {
        let folder = Folder::new("clips");
        std::fs::write(folder.0.join("rigid.glb"), figure(Some(0.0))).unwrap();
        let check = |model: &str, animation: &str| {
            check_models(&folder.scene(&format!(
                "(id: \"hero\", components: [Model(path: \"{model}.glb\"), {animation}]),"
            )))
        };
        check("figure", "Animation(clip: \"bend\")").unwrap();
        check("figure", "Animation()").unwrap();
        // Only a warning.
        check("rigid", "Animation(clip: \"bend\")").unwrap();
        for (clip, expected) in [
            ("bned", "Did you mean \"bend\"?"),
            ("swim", "Use one of its clips: stand, bend"),
        ] {
            let errors = check("figure", &format!("Animation(clip: \"{clip}\")")).unwrap_err();
            assert_eq!(errors.0[0].entity.as_deref(), Some("hero"));
            let error = errors.to_string();
            assert!(error.contains(expected), "{error}");
            assert!(
                error.contains(clip) && error.contains("figure.glb"),
                "{error}"
            );
        }
    }
}
