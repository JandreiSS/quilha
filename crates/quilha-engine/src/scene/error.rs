//! What can be wrong with a scene or a command, and how it is reported.

use std::fmt;
use std::path::PathBuf;

use thiserror::Error;

use super::{ComponentKind, slug};

/// The largest edit distance still taken as a typo.
const MAX_TYPO: usize = 2;

/// One problem and where it is. Unknown places are `None`.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneError {
    pub file: Option<PathBuf>,
    /// Starting at 1, as is `column`.
    pub line: Option<usize>,
    pub column: Option<usize>,
    /// Id of the entity.
    pub entity: Option<String>,
    pub problem: Problem,
}

/// Every problem found, one per line when displayed.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneErrors(pub Vec<SceneError>);

/// The cause of an error and how to fix it.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum Problem {
    #[error("{0}. Fix the RON syntax at this position")]
    Syntax(String),
    #[error("{}", unsupported_version(*found, *supported))]
    UnsupportedVersion { found: u32, supported: u32 },
    #[error("unknown component \"{name}\".{}", or_list(name, known, "Use one of"))]
    UnknownComponent {
        name: String,
        known: &'static [&'static str],
    },
    #[error("{owner} has no field \"{field}\".{} Fields: {}", suggest(field, known), known.join(", "))]
    UnknownField {
        owner: String,
        field: String,
        known: &'static [&'static str],
    },
    /// An unknown variant of anything but a component.
    #[error("unknown {owner} \"{name}\".{}", or_list(name, known, "Use one of"))]
    UnknownValue {
        owner: String,
        name: String,
        known: &'static [&'static str],
    },
    #[error(
        "\"{id}\" is not a valid id. Use lowercase letters, digits and single hyphens, such as \"{}\"",
        slug(id)
    )]
    InvalidId { id: String },
    #[error(
        "the id \"{id}\" is already used{}. Give one of them another id",
        at_line(*first_line)
    )]
    DuplicateId {
        id: String,
        first_line: Option<usize>,
    },
    #[error("the name is blank or has control characters. Give it a name with visible text")]
    InvalidName,
    #[error(
        "parent \"{parent}\" does not exist.{}",
        or_else(suggestion, "Use the id of an existing entity, or remove the parent")
    )]
    MissingParent {
        parent: String,
        suggestion: Option<String>,
    },
    /// `chain` starts and ends with the same id.
    #[error("its parents form a cycle: {}. Remove the parent of one of them", chain.join(" -> "))]
    Cycle { chain: Vec<String> },
    #[error("{kind} appears more than once. Keep only one")]
    DuplicateComponent { kind: ComponentKind },
    #[error("a scene has at most one {kind}, and \"{first}\" already has it. Remove one of them")]
    SecondOfKind { kind: ComponentKind, first: String },
    #[error("{kind}.{field} is {value}. Use a finite number")]
    NotFinite {
        kind: ComponentKind,
        field: &'static str,
        value: f32,
    },
    #[error("{kind}.{field} is {value}. Use a value from {min} to {max}")]
    OutOfRange {
        kind: ComponentKind,
        field: &'static str,
        value: f32,
        min: f32,
        max: f32,
    },
    #[error("Sun.direction is zero. Point it the way the light travels, such as (0, -1, 0)")]
    ZeroDirection,
    #[error("a camera cannot have roll. Set the third value of Transform.rotation to 0")]
    CameraRoll,
    #[error(
        "no entity has the id \"{id}\".{}",
        or_else(suggestion, "List the ids with `quilha inspect`")
    )]
    UnknownEntity {
        id: String,
        suggestion: Option<String>,
    },
    #[error("there is no {kind} to remove. Check the entity and the component name")]
    MissingComponent { kind: ComponentKind },
    #[error("there is nothing to undo. Only edits made after the last Load can be undone")]
    NothingToUndo,
    #[error("there is nothing to redo. Use Redo only right after Undo")]
    NothingToRedo,
    #[error("there are unsaved changes. Save them first, or add discard_changes: true to Load")]
    UnsavedChanges,
    #[error("there is no file to save to. Give one, as in Save(path: \"scene.ron\")")]
    NoPath,
    #[error("the path is not a .ron file. Use a file name ending in .ron")]
    NotRon,
    #[error("Save is not the last command of the list. Move it to the end")]
    SaveNotLast,
    /// `action` is a verb, such as "read" or "write".
    #[error(
        "could not {action} the file: {message}. Check that the file and its folder exist and are accessible"
    )]
    Io {
        action: &'static str,
        message: String,
    },
}

/// The known name that `name` most likely meant.
pub(crate) fn did_you_mean<'a>(
    name: &str,
    known: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    known
        .into_iter()
        .map(|candidate| (edit_distance(name, candidate), candidate))
        .filter(|&(distance, _)| distance <= MAX_TYPO)
        .min_by_key(|&(distance, _)| distance)
        .map(|(_, candidate)| candidate)
}

/// Levenshtein distance, one row at a time.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, a) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &b) in b.iter().enumerate() {
            let substitution = diagonal + usize::from(a != b);
            diagonal = row[j + 1];
            row[j + 1] = substitution.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

fn suggest(name: &str, known: &[&str]) -> String {
    did_you_mean(name, known.iter().copied())
        .map(|found| format!(" Did you mean \"{found}\"?"))
        .unwrap_or_default()
}

fn or_list(name: &str, known: &[&str], lead: &str) -> String {
    let suggestion = suggest(name, known);
    if suggestion.is_empty() {
        format!(" {lead}: {}", known.join(", "))
    } else {
        suggestion
    }
}

fn or_else(suggestion: &Option<String>, otherwise: &str) -> String {
    match suggestion {
        Some(found) => format!(" Did you mean \"{found}\"?"),
        None => format!(" {otherwise}"),
    }
}

fn at_line(line: Option<usize>) -> String {
    line.map(|line| format!(" at line {line}"))
        .unwrap_or_default()
}

fn unsupported_version(found: u32, supported: u32) -> String {
    let fix = if found > supported {
        "update Quilha".to_owned()
    } else {
        format!("write version: {supported}")
    };
    format!("version {found} is not supported. This Quilha reads version {supported}; {fix}")
}

impl From<Problem> for SceneError {
    fn from(problem: Problem) -> Self {
        Self {
            file: None,
            line: None,
            column: None,
            entity: None,
            problem,
        }
    }
}

impl From<Problem> for SceneErrors {
    fn from(problem: Problem) -> Self {
        Self(vec![problem.into()])
    }
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{}", file.display())?;
        }
        if let Some(line) = self.line {
            let separator = if self.file.is_some() { ":" } else { "line " };
            write!(f, "{separator}{line}")?;
            if let Some(column) = self.column {
                write!(f, ":{column}")?;
            }
        }
        if self.file.is_some() || self.line.is_some() {
            f.write_str(": ")?;
        }
        if let Some(entity) = &self.entity {
            write!(f, "entity \"{entity}\": ")?;
        }
        write!(f, "{}", self.problem)
    }
}

impl std::error::Error for SceneError {}

impl fmt::Display for SceneErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, error) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("\n")?;
            }
            write!(f, "{error}")?;
        }
        Ok(())
    }
}

impl std::error::Error for SceneErrors {}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELDS: &[&str] = &["color", "roughness", "grid"];

    fn located(line: usize, column: usize, entity: &str, problem: Problem) -> SceneError {
        SceneError {
            file: Some("demo.ron".into()),
            line: Some(line),
            column: Some(column),
            entity: Some(entity.to_owned()),
            problem,
        }
    }

    #[test]
    fn errors_read_as_place_cause_and_fix() {
        let errors = SceneErrors(vec![
            located(
                14,
                24,
                "cube",
                Problem::OutOfRange {
                    kind: ComponentKind::Material,
                    field: "roughness",
                    value: 1.5,
                    min: 0.0,
                    max: 1.0,
                },
            ),
            located(
                12,
                26,
                "cube",
                Problem::UnknownField {
                    owner: "Material".to_owned(),
                    field: "colour".to_owned(),
                    known: FIELDS,
                },
            ),
            located(
                9,
                17,
                "cube",
                Problem::UnknownComponent {
                    name: "Materiel".to_owned(),
                    known: &["Transform", "Material"],
                },
            ),
            located(
                40,
                17,
                "lamp",
                Problem::DuplicateId {
                    id: "lamp".to_owned(),
                    first_line: Some(22),
                },
            ),
            located(
                31,
                21,
                "bulb",
                Problem::MissingParent {
                    parent: "lmap".to_owned(),
                    suggestion: Some("lamp".to_owned()),
                },
            ),
            located(
                8,
                21,
                "a",
                Problem::Cycle {
                    chain: ["a", "b", "a"].map(str::to_owned).to_vec(),
                },
            ),
        ]);
        let expected = [
            r#"demo.ron:14:24: entity "cube": Material.roughness is 1.5. Use a value from 0 to 1"#,
            r#"demo.ron:12:26: entity "cube": Material has no field "colour". Did you mean "color"? Fields: color, roughness, grid"#,
            r#"demo.ron:9:17: entity "cube": unknown component "Materiel". Did you mean "Material"?"#,
            r#"demo.ron:40:17: entity "lamp": the id "lamp" is already used at line 22. Give one of them another id"#,
            r#"demo.ron:31:21: entity "bulb": parent "lmap" does not exist. Did you mean "lamp"?"#,
            r#"demo.ron:8:21: entity "a": its parents form a cycle: a -> b -> a. Remove the parent of one of them"#,
        ];
        assert_eq!(errors.to_string(), expected.join("\n"));
    }

    #[test]
    fn missing_places_are_left_out() {
        let version = Problem::UnsupportedVersion {
            found: 2,
            supported: 1,
        };
        let error = SceneError {
            file: Some("demo.ron".into()),
            line: Some(2),
            column: Some(14),
            ..version.into()
        };
        assert_eq!(
            error.to_string(),
            "demo.ron:2:14: version 2 is not supported. This Quilha reads version 1; update Quilha"
        );
        let undo = SceneErrors::from(Problem::NothingToUndo).to_string();
        assert!(undo.starts_with("there is nothing to undo."), "{undo}");
    }

    #[test]
    fn suggestions_allow_two_typos() {
        let known = || FIELDS.iter().copied();
        assert_eq!(did_you_mean("colour", known()), Some("color"));
        assert_eq!(did_you_mean("rougness", known()), Some("roughness"));
        assert_eq!(did_you_mean("gird", known()), Some("grid"));
        assert_eq!(did_you_mean("shininess", known()), None);
    }
}
