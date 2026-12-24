//! The only way to change a scene, as data that can be written in a RON list.

use std::path::{Path, PathBuf};

use ron::value::RawValue;
use serde::{Deserialize, Serialize};

use super::format::Source;
use super::{ComponentData, ComponentKind, SceneErrors};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub enum Command {
    /// Adds an entity as the last child of `parent`, or as the last root.
    Create {
        /// Made from the name when omitted. A taken id is an error.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(default)]
        components: Vec<ComponentData>,
    },
    /// Removes an entity and everything below it.
    Delete {
        entity: String,
    },
    /// Changes the name. The id stays.
    Rename {
        entity: String,
        name: String,
    },
    /// Moves an entity, keeping its local transform. Without `parent` it
    /// becomes a root.
    Reparent {
        entity: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
    },
    /// Adds or replaces a whole component: omitted fields take their defaults,
    /// not the previous values.
    SetComponent {
        entity: String,
        component: ComponentData,
    },
    RemoveComponent {
        entity: String,
        component: ComponentKind,
    },
    /// Replaces the document with a file. Clears the history.
    Load {
        path: PathBuf,
        #[serde(default)]
        discard_changes: bool,
    },
    /// Writes the document to `path`, or to the file it came from.
    Save {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<PathBuf>,
    },
    Undo,
    Redo,
}

impl Command {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Create { .. } => "Create",
            Self::Delete { .. } => "Delete",
            Self::Rename { .. } => "Rename",
            Self::Reparent { .. } => "Reparent",
            Self::SetComponent { .. } => "SetComponent",
            Self::RemoveComponent { .. } => "RemoveComponent",
            Self::Load { .. } => "Load",
            Self::Save { .. } => "Save",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
        }
    }
}

/// What a command did.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Outcome {
    pub command: &'static str,
    /// Ids of the entities added, removed or edited.
    pub changed: Vec<String>,
    /// The file read or written.
    pub path: Option<PathBuf>,
}

/// Reads a RON list of commands, reporting every command that is wrong.
pub fn parse_commands(text: &str, origin: &Path) -> Result<Vec<Command>, SceneErrors> {
    let source = Source::new(text, origin);
    let pieces: Vec<&RawValue> = source.decode(source.text, "command list", None)?;
    let mut commands = Vec::new();
    let mut errors = Vec::new();
    for piece in pieces {
        let piece = piece.trim().get_ron();
        let name = piece
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .next()
            .unwrap_or_default();
        match source.decode(piece, name, None) {
            Ok(command) => commands.push(command),
            Err(error) => errors.extend(error.0),
        }
    }
    if errors.is_empty() {
        Ok(commands)
    } else {
        Err(SceneErrors(errors))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Material, Shape, ron_options};

    fn parse(text: &str) -> Result<Vec<Command>, SceneErrors> {
        parse_commands(text, Path::new("c.ron"))
    }

    fn errors(text: &str) -> String {
        parse(text).unwrap_err().to_string()
    }

    #[test]
    fn every_command_round_trips() {
        let entity = || "a".to_owned();
        let commands = vec![
            Command::Create {
                id: None,
                name: "Lamp".to_owned(),
                parent: Some(entity()),
                components: vec![ComponentData::Shape(Shape::Sphere)],
            },
            Command::Delete { entity: entity() },
            Command::Rename {
                entity: entity(),
                name: "B".to_owned(),
            },
            Command::Reparent {
                entity: entity(),
                parent: None,
            },
            Command::SetComponent {
                entity: entity(),
                component: ComponentData::Material(Material::default()),
            },
            Command::RemoveComponent {
                entity: entity(),
                component: ComponentKind::Material,
            },
            Command::Load {
                path: "a.ron".into(),
                discard_changes: true,
            },
            Command::Save { path: None },
            Command::Undo,
            Command::Redo,
        ];
        let text = ron_options().to_string(&commands).unwrap();
        assert_eq!(parse(&text).unwrap(), commands, "{text}");
        for command in &commands {
            let text = ron_options().to_string(command).unwrap();
            assert!(text.starts_with(command.name()), "{text}");
        }
    }

    #[test]
    fn omitted_fields_are_optional() {
        let text = "\u{feff}[\r\n    // A lamp.\r\n    Create(name: \"Lamp\"),\r\n    Load(path: \"a.ron\"),\r\n    Save(),\r\n]";
        let commands = parse(text).unwrap();
        assert_eq!(
            commands[0],
            Command::Create {
                id: None,
                name: "Lamp".to_owned(),
                parent: None,
                components: Vec::new(),
            }
        );
        assert_eq!(commands[2], Command::Save { path: None });
    }

    #[test]
    fn every_wrong_command_is_located_and_named() {
        let found = errors(
            r#"[
    // Five mistakes.
    /* é */ Delte(entity: "a"),
    /* the field */ Delete(entty: "a"),
    SetComponent(entity: "a", component: Material(colour: (1.0, 1.0, 1.0))),
    SetComponent(entity: "a", component: Materiel()),
    RemoveComponent(entity: "a", component: Shap),
]"#,
        );
        let lines: Vec<_> = found.lines().collect();
        assert_eq!(lines.len(), 5, "{found}");
        assert_eq!(
            lines[0],
            r#"c.ron:3:13: unknown command "Delte". Did you mean "Delete"?"#
        );
        assert_eq!(
            lines[1],
            r#"c.ron:4:28: Delete has no field "entty". Did you mean "entity"? Fields: entity"#
        );
        assert_eq!(
            lines[2],
            r#"c.ron:5:51: Material has no field "colour". Did you mean "color"? Fields: color, roughness, grid"#
        );
        assert_eq!(
            lines[3],
            r#"c.ron:6:42: unknown component "Materiel". Did you mean "Material"?"#
        );
        assert_eq!(
            lines[4],
            r#"c.ron:7:45: unknown component "Shap". Did you mean "Shape"?"#
        );
    }

    #[test]
    fn a_broken_list_is_located() {
        let found = errors("[\n    Undo\n    Redo,\n]");
        assert!(found.starts_with("c.ron:3:5: "), "{found}");
    }
}
