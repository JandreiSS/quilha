//! The only way to change a scene, as data that can be written in a RON list.

use std::path::{Path, PathBuf};

use ron::value::RawValue;
use serde::{Deserialize, Serialize};

use super::format::Source;
use super::{ComponentData, ComponentKind, Problem, SceneErrors};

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
    /// Copies an entity and everything below it, right after the original.
    Duplicate {
        entity: String,
        /// Of the copy. Made from its name when omitted, as are the ids of
        /// what is below it. A taken id is an error.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        /// Of the copy. The original name when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Moves an entity, keeping its local transform. Without `parent` it
    /// becomes a root.
    Reparent {
        entity: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        /// Changes the local transform so that it stays where it is in the
        /// world. Bones are not counted: what has an `Attach` keeps its transform.
        #[serde(default)]
        keep_place: bool,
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
        /// Replaces a file that this document did not load, or that changed
        /// since.
        #[serde(default)]
        overwrite: bool,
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
            Self::Duplicate { .. } => "Duplicate",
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

/// The commands of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandList {
    pub commands: Vec<Command>,
    /// The line of each command, from 1.
    pub lines: Vec<usize>,
}

/// Reads a RON list of commands, reporting every command that is wrong.
pub fn parse_commands(text: &str, origin: &Path) -> Result<CommandList, SceneErrors> {
    let source = Source::new(text, origin);
    let pieces: Vec<&RawValue> = source.decode(source.text, "command list", None)?;
    let mut commands = Vec::new();
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    for piece in pieces {
        let piece = piece.trim().get_ron();
        let name = piece
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .next()
            .unwrap_or_default();
        match source.decode(piece, name, None) {
            Ok(command) => {
                commands.push(command);
                lines.push(source.position(piece).0);
            }
            Err(error) => match wrong_form(name, &piece[name.len()..]) {
                Some(form) => {
                    errors.push(source.error(piece, None, Problem::WrongForm { form }));
                }
                None => errors.extend(error.0),
            },
        }
    }
    if errors.is_empty() {
        Ok(CommandList { commands, lines })
    } else {
        Err(SceneErrors(errors))
    }
}

/// How to write a command whose parentheses are missing or left over, which
/// ron does not explain. `rest` is what follows the name.
fn wrong_form(name: &str, rest: &str) -> Option<&'static str> {
    let form = match name {
        "Create" => r#"Create(name: "Lamp")"#,
        "Delete" => r#"Delete(entity: "lamp")"#,
        "Rename" => r#"Rename(entity: "lamp", name: "Lamp")"#,
        "Duplicate" => r#"Duplicate(entity: "lamp")"#,
        "Reparent" => r#"Reparent(entity: "bulb", parent: "lamp")"#,
        "SetComponent" => r#"SetComponent(entity: "lamp", component: Shape(Cube))"#,
        "RemoveComponent" => r#"RemoveComponent(entity: "lamp", component: Shape)"#,
        "Load" => r#"Load(path: "scene.ron")"#,
        "Save" => "Save()",
        "Undo" => "Undo",
        "Redo" => "Redo",
        _ => return None,
    };
    let wrong = if matches!(name, "Undo" | "Redo") {
        rest.trim_start().starts_with('(')
    } else {
        rest.is_empty()
    };
    wrong.then_some(form)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Material, Shape, ron_options};

    fn parse(text: &str) -> Result<Vec<Command>, SceneErrors> {
        parse_commands(text, Path::new("c.ron")).map(|list| list.commands)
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
            Command::Duplicate {
                entity: entity(),
                id: Some("copy".to_owned()),
                name: Some("Copy".to_owned()),
            },
            Command::Reparent {
                entity: entity(),
                parent: None,
                keep_place: true,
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
            Command::Save {
                path: None,
                overwrite: true,
            },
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
        let text = "\u{feff}[\r\n    // A lamp.\r\n    Create(name: \"Lamp\"),\r\n    Load(path: \"a.ron\"),\r\n    Save(),\r\n    Duplicate(entity: \"a\"),\r\n    Reparent(entity: \"a\"),\r\n]";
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
        assert_eq!(
            commands[2..],
            [
                Command::Save {
                    path: None,
                    overwrite: false,
                },
                Command::Duplicate {
                    entity: "a".to_owned(),
                    id: None,
                    name: None,
                },
                Command::Reparent {
                    entity: "a".to_owned(),
                    parent: None,
                    keep_place: false,
                },
            ]
        );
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
            r#"c.ron:5:51: Material has no field "colour". Did you mean "color"? Fields: color, roughness, metallic, emissive, grid"#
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
    fn each_command_has_its_line() {
        let text = "[\n    // A comment.\n    Undo, Redo,\n    /* two\n    lines */ Save(),\n]";
        let list = parse_commands(text, Path::new("c.ron")).unwrap();
        assert_eq!(list.lines, [3, 3, 5]);
    }

    #[test]
    fn missing_and_extra_parentheses_say_what_to_write() {
        let found = errors("[\n    Save,\n    Undo(),\n    Redo (),\n    Delete,\n]");
        assert_eq!(
            found.lines().collect::<Vec<_>>(),
            [
                "c.ron:2:5: wrong form of command. Write Save()",
                "c.ron:3:5: wrong form of command. Write Undo",
                "c.ron:4:5: wrong form of command. Write Redo",
                r#"c.ron:5:5: wrong form of command. Write Delete(entity: "lamp")"#,
            ]
        );
        // The suggested forms are themselves accepted.
        for name in ["Create", "Delete", "Rename", "Reparent", "SetComponent"]
            .into_iter()
            .chain(["Duplicate"])
            .chain(["RemoveComponent", "Load", "Save", "Undo", "Redo"])
        {
            let form = wrong_form(name, if name.ends_with("do") { "()" } else { "" });
            assert!(parse(&format!("[{}]", form.unwrap())).is_ok(), "{name}");
        }
    }

    #[test]
    fn a_broken_list_is_located() {
        let found = errors("[\n    Undo\n    Redo,\n]");
        assert!(found.starts_with("c.ron:3:5: "), "{found}");
    }
}
