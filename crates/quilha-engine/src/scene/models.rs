//! The files that `Model` components refer to.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path};
use std::sync::Arc;

use bevy_ecs::world::World;
use quilha_assets::{
    Clip, ClipSet, HumanBone, Node, Skin, adapt, load_bones, load_clips, load_gltf,
};
use quilha_render::{Gpu, MeshInstance, Renderer};

use super::surfaces::missing_part;
use super::{
    Animation, ComponentData, ComponentKind, Document, Model, Problem, SceneError, SceneErrors,
};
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
    /// The name of the material of each part.
    pub(super) materials: Vec<String>,
}

/// A number for the content of each model and material file, by the path in the
/// scene. See [`fingerprint`](quilha_assets::Model::fingerprint).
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

/// The clips of each [`Animation::file`], made for the model that plays them.
pub(crate) type ClipFiles = BTreeMap<(String, String), Arc<[Clip]>>;

/// Reads the clips that the entities of `world` play on `models`: a file once,
/// and once for each model that it moves. The key has the model first.
pub(crate) fn read_moves(
    world: &mut World,
    folder: &Path,
    models: &ModelFiles,
) -> Result<ClipFiles, EngineError> {
    let mut query = world.query::<(&Model, &Animation)>();
    let mut files: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (model, animation) in query.iter(world) {
        // What has no skeleton does not move.
        let bends = models
            .get(&model.path)
            .is_some_and(|model| !model.skins.is_empty());
        if bends && !animation.file.is_empty() {
            let users = files.entry(&animation.file).or_default();
            users.insert(&model.path);
        }
    }
    let mut moves = ClipFiles::new();
    for (file, users) in files {
        let set = load_clips(&folder.join(file))?;
        for path in users {
            let model = &models[path];
            let clips = fit(
                &set,
                &folder.join(file),
                &model.nodes,
                &model.skins,
                &folder.join(path),
            )?;
            moves.insert((path.to_owned(), file.to_owned()), clips);
        }
    }
    Ok(moves)
}

/// `set`, read from `file`, for the skeleton of the model in `path`.
pub(super) fn fit(
    set: &ClipSet,
    file: &Path,
    nodes: &[Node],
    skins: &[Skin],
    path: &Path,
) -> Result<Arc<[Clip]>, EngineError> {
    let bones = load_bones(path, nodes)?;
    let adapted = adapt(set, nodes, skins, &bones).map_err(|reason| EngineError::Clips {
        file: file.to_owned(),
        model: path.to_owned(),
        reason,
    })?;
    if !adapted.unmatched.is_empty() {
        let names: Vec<_> = adapted
            .unmatched
            .iter()
            .map(|b: &HumanBone| b.name())
            .collect();
        tracing::warn!(
            "{} on {}: only one of them has these bones, which stay as they are: {}",
            file.display(),
            path.display(),
            names.join(", ")
        );
    }
    Ok(adapted.clips.into())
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
    let names = model.material_names();
    let instances = model.instances.iter();
    let materials = instances.map(|instance| names[instance.material].clone());
    Ok(GpuModel {
        parts,
        rig,
        materials: materials.collect(),
    })
}

/// What is wrong with [`Animation::clip`], if anything. `path` is the one of the
/// model.
pub(super) fn missing_clip(rig: &Rig, animation: &Animation, path: &str) -> Option<Problem> {
    let Animation { clip, file, .. } = animation;
    let known = rig.names_without(file, clip)?;
    let path = if file.is_empty() { path } else { file };
    Some(Problem::MissingClip {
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

/// Reads every model and clip file of the scene and reports all that do not load
/// or do not go together, and the clips and parts that they do not have. Needs no
/// GPU.
pub fn check_models(document: &Document) -> Result<(), SceneErrors> {
    let folder = document.path().and_then(Path::parent);
    let folder = folder.unwrap_or(Path::new(""));
    // Its skeleton and the names of its parts.
    type Read = Result<(Option<Rig>, Vec<String>), String>;
    let mut results: HashMap<&str, Read> = HashMap::new();
    let mut moves: HashMap<(&str, &str), Result<(), String>> = HashMap::new();
    let mut errors = Vec::new();
    for entity in document.entities() {
        for data in &entity.components {
            let ComponentData::Model(model) = data else {
                continue;
            };
            let result = results.entry(&model.path).or_insert_with(|| {
                let file = folder.join(&model.path);
                match load_gltf(&file) {
                    Ok(model) => wrong_case(&file)
                        .map_or_else(|| Ok((Rig::of(&model), model.material_names())), Err),
                    Err(error) => Err(error.to_string()),
                }
            });
            if let (Ok((_, names)), Some(ComponentData::Surface(surface))) =
                (&*result, entity.component(ComponentKind::Surface))
            {
                let parts = surface.parts.keys();
                let missing = parts.filter_map(|part| missing_part(part, &model.path, names));
                errors.extend(missing.map(|problem| SceneError {
                    file: document.path().map(Path::to_owned),
                    entity: Some(entity.id.clone()),
                    ..problem.into()
                }));
            }
            let problem = match (result, entity.component(ComponentKind::Animation)) {
                (Err(message), _) => Problem::BadModel(message.clone()),
                (Ok((Some(rig), _)), Some(ComponentData::Animation(animation))) => {
                    let key = (model.path.as_str(), animation.file.as_str());
                    let read = moves.entry(key).or_insert_with(|| {
                        if animation.file.is_empty() {
                            return Ok(());
                        }
                        let (path, file) = (folder.join(key.0), folder.join(key.1));
                        let clips = load_clips(&file)
                            .map_err(EngineError::from)
                            .and_then(|set| fit(&set, &file, &rig.nodes, &rig.skins, &path));
                        rig.add(key.1, clips.map_err(|error| error.to_string())?);
                        wrong_case(&file).map_or(Ok(()), Err)
                    });
                    match read {
                        Err(message) => Problem::BadClips(message.clone()),
                        Ok(()) => match missing_clip(rig, animation, &model.path) {
                            Some(problem) => problem,
                            None => continue,
                        },
                    }
                }
                (Ok((None, _)), Some(_)) => {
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
    fn clips_of_another_file_are_checked_with_the_model() {
        let folder = Folder::new("moves-check");
        folder.write_moves("nod");
        std::fs::write(folder.0.join("broken.clip"), "x").unwrap();
        let bytes = std::fs::read(folder.0.join("moves.clip")).unwrap();
        // Another skeleton, that is not of a person either.
        let at = bytes.windows(4).position(|part| part == b"base").unwrap();
        let mut strange = bytes;
        strange[at] = b'v';
        std::fs::write(folder.0.join("strange.clip"), strange).unwrap();
        let check = |animation: &str| {
            let scene = folder.scene(&format!(
                "(id: \"hero\", components: [Model(path: \"figure.glb\"), \
                 Animation({animation})]),"
            ));
            check_models(&scene).map_err(|errors| errors.to_string())
        };
        check(r#"file: "moves.clip", clip: "nod""#).unwrap();
        check(r#"file: "moves.clip""#).unwrap();
        for (animation, expected) in [
            (r#"file: "moves.clip", clip: "bend""#, "moves.clip"),
            (r#"file: "none.clip""#, "none.clip"),
            (r#"file: "broken.clip""#, "not a valid model"),
            (r#"file: "strange.clip""#, "were not found in the skeleton"),
        ] {
            let error = check(animation).unwrap_err();
            assert!(error.contains(expected), "{animation}: {error}");
        }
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
