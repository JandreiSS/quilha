//! Works out the light of a scene ahead of time and keeps it next to its file.

use std::path::{Path, PathBuf};

use bevy_ecs::world::World;
use quilha_render::{Gpu, OffscreenTarget, Renderer};

use crate::EngineError;
use crate::scene::{
    Document, LightFile, bake_settings, extract, light_path, load_models, scene_key, spawn,
    write_atomic,
};

/// Bakes the light of the `LightVolume` and of the `ReflectionProbe`s of the
/// document and saves it next to its file, whose path it returns. The scene is
/// the one in the document, which should be saved: that is what gets played.
pub fn bake(document: &Document) -> Result<PathBuf, EngineError> {
    let scene_file = document.path().ok_or(EngineError::NoSceneFile)?;
    let mut world = World::new();
    spawn(&mut world, document.entities());
    let settings = bake_settings(&mut world);
    if settings.volume.is_none() && settings.probes.is_empty() {
        let path = scene_file.to_owned();
        return Err(EngineError::NothingToBake { path });
    }
    // Before the slow part.
    settings.check()?;

    let gpu = Gpu::headless()?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    let folder = scene_file.parent().unwrap_or(Path::new(""));
    let (models, fingerprints) = load_models(&mut world, folder, &gpu, &mut renderer)?;
    let key = scene_key(document, fingerprints)?;
    // Without baked light: the bake starts from the sky and the lamps.
    let scene = extract(&mut world, &models);
    tracing::info!("baking the light of {}", scene_file.display());
    let light = renderer.bake(&gpu, &scene, &settings)?;

    let path = light_path(scene_file);
    let bytes = LightFile { key, light }.to_bytes();
    match write_atomic(&path, &bytes) {
        Ok(()) => Ok(path),
        Err(source) => Err(EngineError::SaveLight { path, source }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let camera = status("Camera()", "Camera(fov_y: 40.0)");
        let floor = status("Shape(Plane)", "Shape(Cube)");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            [camera, floor],
            [LightStatus::Current, LightStatus::Outdated]
        );
    }
}
