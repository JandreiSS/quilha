//! The files of a scene that a package needs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use quilha_engine::assets::referenced_files;
use quilha_engine::scene::{
    ComponentData, Document, LightStatus, check_light, light_path, material_images,
};

use super::fail;
use crate::CliError;

/// Where `path` is below `root`, with the upper and lower case of the disk.
pub(super) fn inside(path: &Path, root: &Path) -> Result<PathBuf, CliError> {
    let missing = |e| {
        fail(format!(
            "{} cannot be read: {e}. Put the file there, or change what refers to it",
            path.display()
        ))
    };
    let real = path.canonicalize().map_err(missing)?;
    let root = root.canonicalize().map_err(missing)?;
    if !real.is_file() {
        return Err(fail(format!("{} is not a file", path.display())));
    }
    real.strip_prefix(&root).map(Path::to_owned).map_err(|_| {
        fail(format!(
            "{} is outside the folder of the project, so the package cannot keep its place \
             beside the scene. Move it into the project, or run the command from a folder that \
             has both",
            path.display()
        ))
    })
}

/// The scene, its baked light, its images, its models, its materials, its clips
/// and what those open, as paths from `root`.
pub(super) fn files_of(document: &Document, root: &Path) -> Result<BTreeSet<PathBuf>, CliError> {
    let Some(scene) = document.path() else {
        return Err(fail("there is no scene file to package"));
    };
    let folder = scene.parent().unwrap_or(Path::new(""));
    let mut files = BTreeSet::from([inside(scene, root)?]);
    // A light file that the scene does not use stays behind.
    let light = check_light(document).map_err(|source| CliError::Light {
        path: light_path(scene),
        source,
    })?;
    if light != LightStatus::NotUsed {
        files.insert(inside(&light_path(scene), root)?);
    }
    for data in document.entities().iter().flat_map(|e| &e.components) {
        match data {
            ComponentData::Sprite(sprite) => {
                files.insert(inside(&folder.join(&sprite.image), root)?);
            }
            ComponentData::Model(model) => {
                let model = folder.join(&model.path);
                files.insert(inside(&model, root)?);
                for other in referenced_files(&model).map_err(quilha_engine::EngineError::from)? {
                    files.insert(inside(&other, root)?);
                }
            }
            ComponentData::Animation(animation) if !animation.file.is_empty() => {
                let clips = folder.join(&animation.file);
                files.insert(inside(&clips, root)?);
                for other in referenced_files(&clips).map_err(quilha_engine::EngineError::from)? {
                    files.insert(inside(&other, root)?);
                }
            }
            ComponentData::Surface(surface) => {
                for material in surface.paths() {
                    let material = folder.join(material);
                    files.insert(inside(&material, root)?);
                    let images = material_images(&material).map_err(|e| fail(e.to_string()))?;
                    for image in images {
                        files.insert(inside(&image, root)?);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::TestFolder;

    const MODEL: &str = r#"{"asset": {"version": "2.0"},
        "buffers": [{"uri": "../shared/mesh.bin", "byteLength": 1}],
        "images": [{"uri": "my%20paint.png"}]}"#;

    /// Nothing here reads what a file is by its extension.
    const EMPTY: &str = r#"{"asset": {"version": "2.0"}}"#;

    #[test]
    fn images_models_and_what_they_open_are_listed() {
        let folder = TestFolder::new("files");
        let root = folder.0.join("repository");
        let scene = folder.file(
            "repository/a/scenes/s.ron",
            r#"(version: 1, entities: [
                (id: "boat", components: [Model(path: "../models/boat.gltf")]),
                (id: "twin", components: [Model(path: "../models/boat.gltf")]),
                (id: "ball", components: [Sprite(image: "../images/ball.png")]),
                (id: "box", components: [
                    Shape(Cube),
                    Surface(path: "../materials/box.material.ron"),
                ]),
                (id: "hero", components: [
                    Model(path: "../models/hero.glb"),
                    Animation(file: "../moves/walk.clip"),
                ]),
            ])"#,
        );
        folder.file("repository/a/models/boat.gltf", MODEL);
        folder.file("repository/a/models/hero.glb", EMPTY);
        folder.file("repository/a/models/hero.glb.bones", "x");
        folder.file("repository/a/moves/walk.clip", EMPTY);
        folder.file("repository/a/moves/run.clip", EMPTY);
        folder.file("repository/a/shared/mesh.bin", "x");
        folder.file("repository/a/models/my paint.png", "x");
        folder.file("repository/a/images/ball.png", "x");
        folder.file("repository/a/images/unused.png", "x");
        folder.file(
            "repository/a/materials/box.material.ron",
            r#"(version: 1, texture: Images(color: "../images/box.png"))"#,
        );
        folder.file("repository/a/images/box.png", "x");
        // Not used without a volume or a probe.
        folder.file("repository/a/scenes/s.light", "x");
        let open = || Document::open(&scene).unwrap();
        let found: Vec<_> = files_of(&open(), &root)
            .unwrap()
            .iter()
            .map(|file| super::super::slashed(file))
            .collect();
        assert_eq!(
            found,
            [
                "a/images/ball.png",
                "a/images/box.png",
                "a/materials/box.material.ron",
                "a/models/boat.gltf",
                "a/models/hero.glb",
                "a/models/hero.glb.bones",
                "a/models/my paint.png",
                "a/moves/walk.clip",
                "a/scenes/s.ron",
                "a/shared/mesh.bin",
            ]
        );

        std::fs::remove_file(folder.0.join("repository/a/shared/mesh.bin")).unwrap();
        let error = files_of(&open(), &root).unwrap_err().to_string();
        assert!(error.contains("mesh.bin"), "{error}");
        // A root that leaves a file out.
        let error = files_of(&open(), &root.join("a/scenes"))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("outside the folder of the project"),
            "{error}"
        );
    }
}
