//! Works out the light of a scene ahead of time and keeps it next to its file.

use std::path::{Path, PathBuf};

use bevy_ecs::world::World;
use quilha_render::{Gpu, OffscreenTarget, Renderer};

use crate::EngineError;
use crate::scene::{
    ComponentKind, Document, EntityRecord, LightFile, MATERIAL_BUDGET, bake_settings, extract,
    is_replaceable_light, light_path, load_materials, read_models, scene_key, spawn,
    static_entities, upload_models, wanted_materials, write_atomic,
};

/// Bakes the light of the `LightVolume` and of the `ReflectionProbe`s of the
/// document, leaving out what moves, and saves it next to its file, whose path
/// it returns. A file there that is not of a bake is never replaced. The scene
/// is the one in the document, which should be saved: that is what gets played.
pub fn bake(document: &Document) -> Result<PathBuf, EngineError> {
    let scene_file = document.path().ok_or(EngineError::NoSceneFile)?;
    let flat = |entity: &EntityRecord| entity.component(ComponentKind::Camera2d).is_some();
    if document.entities().iter().any(flat) {
        let path = scene_file.to_owned();
        return Err(EngineError::FlatBake { path });
    }
    let mut world = World::new();
    // What moves would leave its shadow behind.
    spawn(&mut world, &static_entities(document));
    let settings = bake_settings(&mut world);
    if settings.volume.is_none() && settings.probes.is_empty() {
        let path = scene_file.to_owned();
        return Err(EngineError::NothingToBake { path });
    }
    // Before the slow part.
    settings.check()?;
    let path = light_path(scene_file);
    require_replaceable(&path)?;

    let gpu = Gpu::headless()?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    let folder = scene_file.parent().unwrap_or(Path::new(""));
    let (models, fingerprints) = {
        let mut files = read_models(&mut world, folder)?;
        upload_models(&mut files, folder, &gpu, &mut renderer)?
    };
    let budget = MATERIAL_BUDGET;
    let (materials, more) = load_materials(&mut world, folder, budget, &gpu, &mut renderer)?;
    // The light without a material would be another.
    let missing = wanted_materials(&mut world);
    let missing = missing.into_iter().find(|path| !more.contains_key(path));
    let fingerprints = fingerprints.into_iter().chain(more).collect();
    // Also fails if a material cannot be read, and says why.
    let key = scene_key(document, fingerprints)?;
    if let Some(path) = missing {
        return Err(EngineError::HeavyMaterial {
            path: folder.join(path),
        });
    }
    // Without baked light: the bake starts from the sky and the lamps.
    let scene = extract(&mut world, &models, &materials, 1.0);
    tracing::info!("baking the light of {}", scene_file.display());
    let light = renderer.bake(&gpu, &scene, &settings)?;

    // It took long enough for someone to have put a file there.
    require_replaceable(&path)?;
    let bytes = LightFile { key, light }.to_bytes();
    match write_atomic(&path, &bytes) {
        Ok(()) => Ok(path),
        Err(source) => Err(EngineError::SaveLight { path, source }),
    }
}

fn require_replaceable(path: &Path) -> Result<(), EngineError> {
    if is_replaceable_light(path)? {
        return Ok(());
    }
    let path = path.to_owned();
    Err(EngineError::NotOurLight { path })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::tests::{Folder, gpu};
    use crate::scene::{LightStatus, check_light};

    #[test]
    fn a_scene_without_boxes_has_nothing_to_bake() {
        let text = "(version: 1, entities: [(id: \"box\", components: [Shape(Cube)])])";
        let embedded = Document::from_ron(text, Path::new("test.ron")).unwrap();
        assert!(matches!(bake(&embedded), Err(EngineError::NoSceneFile)));

        let path = std::env::temp_dir().join(format!("quilha-empty-{}.ron", std::process::id()));
        std::fs::write(&path, text).unwrap();
        let result = bake(&Document::open(&path).unwrap());
        std::fs::remove_file(&path).unwrap();
        let error = result.unwrap_err().to_string();
        assert!(error.contains("LightVolume"), "{error}");
    }

    #[test]
    fn a_2d_scene_is_not_baked_and_asks_for_no_light() {
        let folder = Folder::new("flat-bake");
        let document = folder.scene(r#"(id: "eye", components: [Camera2d()]),"#);
        assert_eq!(check_light(&document).unwrap(), LightStatus::NotUsed);
        // Refused before the GPU is asked for.
        let error = bake(&document).unwrap_err().to_string();
        assert!(error.contains("2D scene has no light to bake"), "{error}");
    }

    #[test]
    fn a_baked_scene_is_current_until_something_that_lights_it_changes() {
        match Gpu::headless() {
            Ok(_) => {}
            Err(quilha_render::RenderError::NoAdapter { .. })
                if std::env::var("QUILHA_REQUIRE_GPU").is_err() =>
            {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        }
        let folder = std::env::temp_dir().join(format!("quilha-bake-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("room.ron");
        let text = r#"(version: 1, entities: [
            (id: "camera", components: [Camera()]),
            (id: "floor", components: [Shape(Plane)]),
            (id: "volume", components: [Transform(scale: (2.0, 2.0, 2.0)), LightVolume()]),
        ])"#;
        std::fs::write(&path, text).unwrap();
        let saved = bake(&Document::open(&path).unwrap()).unwrap();
        assert_eq!(saved, light_path(&path));
        let status = |from: &str, to: &str| {
            std::fs::write(&path, text.replace(from, to)).unwrap();
            check_light(&Document::open(&path).unwrap()).unwrap()
        };
        let baked = std::fs::read(&saved).unwrap();
        let crated = text.replace(
            "(id: \"volume\"",
            "(id: \"crate\", components: [Shape(Cube), Body(Dynamic), BoxCollider()]),
            (id: \"volume\"",
        );
        assert_ne!(crated, text);
        std::fs::write(&path, crated).unwrap();
        bake(&Document::open(&path).unwrap()).unwrap();
        // A cube in the middle of the volume would change the light.
        assert_eq!(std::fs::read(&saved).unwrap(), baked);

        let camera = status("Camera()", "Camera(fov_y: 40.0)");
        let floor = status("Shape(Plane)", "Shape(Cube)");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            [camera, floor],
            [LightStatus::Current, LightStatus::Outdated]
        );
    }

    #[test]
    fn only_a_light_file_is_replaced() {
        let folder = Folder::new("foreign-light");
        let document = folder.scene(
            r#"(id: "volume", components: [Transform(scale: (2.0, 2.0, 2.0)), LightVolume()]),"#,
        );
        let light = light_path(document.path().unwrap());
        // Refused before the GPU is asked for.
        for content in ["my notes, which are long", "", "QLH"] {
            std::fs::write(&light, content).unwrap();
            let error = bake(&document).unwrap_err();
            assert!(matches!(error, EngineError::NotOurLight { .. }), "{error}");
            assert_eq!(std::fs::read_to_string(&light).unwrap(), content);
        }
        if gpu().is_none() {
            return;
        }
        // Of another version, and broken after the header.
        for content in ["QLHLIGHT\u{9}\0\0\0", "QLHLIGHT"] {
            std::fs::write(&light, content).unwrap();
            assert_eq!(bake(&document).unwrap(), light);
            assert_eq!(check_light(&document).unwrap(), LightStatus::Current);
        }
    }

    #[test]
    fn a_figure_neither_enters_the_bake_nor_outdates_it() {
        if gpu().is_none() {
            return;
        }
        let folder = Folder::new("baked-figure");
        let room = r#"
            (id: "floor", components: [Shape(Plane)]),
            (id: "volume", components: [Transform(scale: (2.0, 2.0, 2.0)), LightVolume()]),
        "#;
        let figure = |components: &str| {
            let model = "Model(path: \"figure.glb\")";
            format!("{room} (id: \"figure\", components: [{model}{components}]),")
        };
        let light = |scene: &str| std::fs::read(bake(&folder.scene(scene)).unwrap()).unwrap();
        let resting = light(&figure(""));
        let empty = light(room);
        // In the middle of the volume, one that stays there does count.
        assert_ne!(resting, empty);
        let status = |scene: &str| check_light(&folder.scene(scene)).unwrap();
        for clip in ["stand", "bend"] {
            let playing = figure(&format!(", Animation(clip: \"{clip}\")"));
            assert_eq!(status(&playing), LightStatus::Current);
            assert_eq!(light(&playing), empty);
        }
        assert_eq!(status(room), LightStatus::Current);
        assert_eq!(status(&figure("")), LightStatus::Outdated);
    }
}
