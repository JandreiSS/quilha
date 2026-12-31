//! The subcommands that work on scene files without a window.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use quilha_engine::scene::{
    Document, SCENE_VERSION, SceneErrors, check_boxes, check_light, check_materials, check_models,
    check_sprites, light_path, parse_commands, schemas,
};
use serde::Serialize;

use crate::{CliError, print};

/// Everything wrong with the scene besides its light, whose age only warns.
pub fn validate(document: &Document) -> Result<(), CliError> {
    check_boxes(document)?;
    // Models, images and materials are reported together.
    let mut errors = check_models(document).err().map_or_else(Vec::new, |e| e.0);
    errors.extend(check_sprites(document));
    errors.extend(check_materials(document));
    if errors.is_empty() {
        Ok(())
    } else {
        Err(SceneErrors(errors).into())
    }
}

pub fn check(path: &Path) -> Result<(), CliError> {
    let document = Document::open(path)?;
    validate(&document)?;
    match check_light(&document) {
        Ok(status) => {
            if let Some(advice) = status.advice(path) {
                tracing::warn!("{advice}");
            }
        }
        Err(source) => {
            let path = light_path(path);
            return Err(CliError::Light { path, source });
        }
    }
    let count = document.entities().len();
    let noun = if count == 1 { "entity" } else { "entities" };
    print(&format!("{}: ok, {count} {noun}", path.display()))
}

pub fn bake(path: &Path) -> Result<(), CliError> {
    let document = Document::open(path)?;
    let saved = quilha_engine::bake(&document)?;
    print(&saved.display().to_string())
}

pub fn inspect(path: &Path, as_json: bool) -> Result<(), CliError> {
    let document = Document::open(path)?;
    let text = if as_json {
        json(&document)?
    } else {
        tree(&document)
    };
    print(&text)
}

pub fn schema() -> Result<(), CliError> {
    print(&serde_json::to_string_pretty(&schemas())?)
}

pub fn apply(path: &Path) -> Result<(), CliError> {
    let text = fs::read_to_string(path).map_err(|source| CliError::Read {
        path: path.to_owned(),
        source,
    })?;
    let mut document = Document::new();
    let list = parse_commands(&text, path)?;
    let outcomes = document
        .apply_all(list.commands)
        .map_err(|error| CliError::Batch {
            file: path.to_owned(),
            line: list.lines[error.index],
            error,
        })?;
    if document.is_modified() {
        tracing::warn!("the changes were not saved: add Save as the last command");
    }
    print(&serde_json::to_string_pretty(&outcomes)?)
}

/// One entity per line, indented under its parent.
fn tree(document: &Document) -> String {
    // Parents come before their children, so their depth is already known.
    let mut depths = HashMap::new();
    let lines: Vec<String> = document
        .entities()
        .iter()
        .map(|entity| {
            let depth = entity
                .parent
                .as_deref()
                .and_then(|parent| depths.get(parent))
                .map_or(0, |depth| depth + 1);
            depths.insert(entity.id.as_str(), depth);
            let components: Vec<String> = entity
                .components
                .iter()
                .map(|data| data.kind().to_string())
                .collect();
            format!(
                "{}{}  {}  [{}]",
                "  ".repeat(depth),
                entity.id,
                entity.name,
                components.join(", ")
            )
        })
        .collect();
    lines.join("\n")
}

/// Serialized straight from the structs: going through `serde_json::Value`
/// would widen every `f32` and print 0.1 as 0.10000000149011612.
fn json(document: &Document) -> Result<String, serde_json::Error> {
    #[derive(Serialize)]
    struct Scene<'a> {
        version: u32,
        path: Option<&'a Path>,
        entities: &'a [quilha_engine::scene::EntityRecord],
    }

    serde_json::to_string_pretty(&Scene {
        version: SCENE_VERSION,
        path: document.path(),
        entities: document.entities(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> Document {
        let text = r#"(version: 1, entities: [
            (id: "leaf", name: "Leaf", parent: "branch", components: []),
            (id: "trunk", name: "Trunk", components: [
                Material(roughness: 0.1),
                Shape(Cube),
            ]),
            (id: "branch", name: "A branch", parent: "trunk", components: []),
            (id: "rock", components: []),
        ])"#;
        Document::from_ron(text, Path::new("test.ron")).unwrap()
    }

    #[test]
    fn a_missing_image_fails_the_check() {
        let text = r#"(version: 1, entities: [
            (id: "a", components: [Sprite(image: "gone.png")]),
        ])"#;
        let document = Document::from_ron(text, Path::new("test.ron")).unwrap();
        let error = validate(&document).unwrap_err().to_string();
        assert!(error.contains("gone.png"), "{error}");
    }

    #[test]
    fn the_tree_is_indented_by_depth() {
        assert_eq!(
            tree(&document()),
            "trunk  Trunk  [Shape, Material]\n  \
             branch  A branch  []\n    \
             leaf  Leaf  []\n\
             rock  rock  []"
        );
    }

    #[test]
    fn json_keeps_the_shape_of_commands_and_the_precision() {
        let text = json(&document()).unwrap();
        assert!(text.starts_with("{\n  \"version\": 1,\n  \"path\": null,\n  \"entities\": ["));
        assert!(text.contains("\"Material\": {"), "{text}");
        assert!(text.contains("\"roughness\": 0.1,"), "{text}");
        assert!(text.contains("\"Shape\": \"Cube\""), "{text}");
        assert!(text.contains("\"parent\": \"branch\""), "{text}");
    }
}
