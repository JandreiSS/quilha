//! Scene text: reading with the line and column of every problem, canonical
//! writing and atomic saving.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use ron::error::{Error, SpannedError};
use ron::ser::PrettyConfig;
use ron::value::RawValue;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};

use super::validate::{Issue, Place, validate};
use super::{
    ComponentData, ComponentKind, EntityRecord, Problem, SceneError, SceneErrors, ron_options,
};

/// The scene file format this Quilha reads and writes.
pub const SCENE_VERSION: u32 = 1;

/// A RON text that can tell where any slice of it is.
pub(crate) struct Source<'a> {
    pub text: &'a str,
    file: &'a Path,
    line_starts: Vec<usize>,
}

impl<'a> Source<'a> {
    pub fn new(text: &'a str, file: &'a Path) -> Self {
        // ron rejects a byte order mark.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let breaks = text.match_indices('\n').map(|(at, _)| at + 1);
        let line_starts = std::iter::once(0).chain(breaks).collect();
        Self {
            text,
            file,
            line_starts,
        }
    }

    /// Line and column, from 1, of a slice of the text. Columns count characters.
    pub fn position(&self, piece: &str) -> (usize, usize) {
        let offset = piece.as_ptr() as usize - self.text.as_ptr() as usize;
        let line = self.line_starts.partition_point(|&start| start <= offset);
        let before = &self.text[self.line_starts[line - 1]..offset];
        (line, before.chars().count() + 1)
    }

    pub fn error(&self, at: &str, entity: Option<&str>, problem: Problem) -> SceneError {
        let (line, column) = self.position(at);
        SceneError {
            file: Some(self.file.to_owned()),
            line: Some(line),
            column: Some(column),
            entity: entity.map(str::to_owned),
            problem,
        }
    }

    /// Decodes a slice of the text. `owner` names what has the fields, when it
    /// is not a component.
    pub fn decode<T: Deserialize<'a>>(
        &self,
        piece: &'a str,
        owner: &str,
        entity: Option<&str>,
    ) -> Result<T, SceneErrors> {
        ron_options()
            .from_str(piece)
            .map_err(|error: SpannedError| {
                let (line, column) = self.position(piece);
                let at = error.span.start;
                SceneErrors(vec![SceneError {
                    file: Some(self.file.to_owned()),
                    line: Some(line + at.line - 1),
                    column: Some(if at.line == 1 {
                        column + at.col - 1
                    } else {
                        at.col
                    }),
                    entity: entity.map(str::to_owned),
                    problem: problem(error.code, owner),
                }])
            })
    }
}

/// The friendly form of a ron error.
fn problem(error: Error, owner: &str) -> Problem {
    match error {
        Error::NoSuchStructField {
            expected, found, ..
        } => Problem::UnknownField {
            owner: component_with_fields(expected)
                .map_or_else(|| owner.to_owned(), |kind| kind.to_string()),
            field: found,
            known: expected,
        },
        Error::NoSuchEnumVariant {
            expected,
            found,
            outer,
        } => match outer.as_deref() {
            Some("ComponentData" | "ComponentKind") => Problem::UnknownComponent {
                name: found,
                known: expected,
            },
            outer => Problem::UnknownValue {
                owner: match outer {
                    Some("Command") => "command",
                    Some(outer) => outer,
                    None => "value",
                }
                .to_owned(),
                name: found,
                known: expected,
            },
        },
        // ron's text tells how to change its options, which nobody here can.
        Error::ExceededRecursionLimit => Problem::TooDeep,
        other => Problem::Syntax(other.to_string()),
    }
}

/// ron does not name the component whose field is unknown, only its fields.
fn component_with_fields(fields: &[&str]) -> Option<ComponentKind> {
    ComponentKind::ALL.iter().copied().find(|kind| {
        matches!(kind.type_info(), bevy_reflect::TypeInfo::Struct(info)
            if info.field_names() == fields)
    })
}

// The names are what a file may write, and what ron shows in messages.
#[derive(Deserialize)]
#[serde(rename = "Scene")]
struct Header<'a> {
    #[serde(borrow)]
    version: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(rename = "Scene", deny_unknown_fields)]
struct RawFile<'a> {
    #[serde(rename = "version")]
    _version: u32,
    #[serde(borrow)]
    entities: Vec<&'a RawValue>,
}

#[derive(Deserialize)]
#[serde(rename = "Entity", deny_unknown_fields)]
struct RawEntity<'a> {
    #[serde(borrow)]
    id: &'a RawValue,
    #[serde(borrow, default)]
    name: Option<&'a RawValue>,
    #[serde(borrow, default)]
    parent: Option<&'a RawValue>,
    #[serde(borrow, default)]
    components: Vec<&'a RawValue>,
}

/// Where the parts of one entity are written.
struct Spots<'a> {
    id: &'a str,
    name: Option<&'a str>,
    parent: Option<&'a str>,
    components: Vec<(ComponentKind, &'a str)>,
}

/// Reads a whole scene, validates it and puts it in canonical order.
pub(crate) fn parse(text: &str, origin: &Path) -> Result<Vec<EntityRecord>, SceneErrors> {
    let source = Source::new(text, origin);
    let header: Header = source.decode(source.text, "scene", None)?;
    let version = header.version.trim().get_ron();
    let found: u32 = source.decode(version, "scene", None)?;
    if found != SCENE_VERSION {
        let problem = Problem::UnsupportedVersion {
            found,
            supported: SCENE_VERSION,
        };
        return Err(SceneErrors(vec![source.error(version, None, problem)]));
    }
    let file: RawFile = source.decode(source.text, "scene", None)?;

    let mut errors = Vec::new();
    let mut records = Vec::new();
    let mut spots = Vec::new();
    for raw in file.entities {
        if let Some((record, spot)) = entity(&source, raw.trim().get_ron(), &mut errors) {
            records.push(record);
            spots.push(spot);
        }
    }
    // Validating a partial list would report parents that only failed to decode.
    if errors.is_empty() {
        errors = validate(&records)
            .into_iter()
            .map(|issue| locate(&source, &records, &spots, issue))
            .collect();
    }
    if errors.is_empty() {
        Ok(normalize(records))
    } else {
        Err(SceneErrors(errors))
    }
}

/// Decodes each part on its own, so one bad component does not hide the others.
fn entity<'a>(
    source: &Source<'a>,
    text: &'a str,
    errors: &mut Vec<SceneError>,
) -> Option<(EntityRecord, Spots<'a>)> {
    let raw: RawEntity = source
        .decode(text, "entity", None)
        .map_err(|error| errors.extend(error.0))
        .ok()?;
    let before = errors.len();

    let id_text = raw.id.trim().get_ron();
    let id: Option<String> = source
        .decode(id_text, "entity", None)
        .map_err(|error| errors.extend(error.0))
        .ok();
    let label = id.as_deref();
    let mut string = |piece: &'a str| -> Option<String> {
        source
            .decode(piece, "entity", label)
            .map_err(|error| errors.extend(error.0))
            .ok()
    };
    let name_text = raw.name.map(|raw| raw.trim().get_ron());
    let name = name_text.and_then(&mut string);
    let parent_text = raw.parent.map(|raw| raw.trim().get_ron());
    let parent = parent_text.and_then(&mut string);

    let mut components = Vec::new();
    let mut component_spots = Vec::new();
    for raw in raw.components {
        let piece = raw.trim().get_ron();
        match source.decode::<ComponentData>(piece, "component", label) {
            Ok(data) => {
                component_spots.push((data.kind(), piece));
                components.push(data);
            }
            Err(error) => errors.extend(error.0),
        }
    }
    if errors.len() > before {
        return None;
    }

    let id = id?;
    let record = EntityRecord {
        name: name.unwrap_or_else(|| id.clone()),
        id,
        parent,
        components,
    };
    let spots = Spots {
        id: id_text,
        name: name_text,
        parent: parent_text,
        components: component_spots,
    };
    Some((record, spots))
}

/// Turns the place of an issue into a line and column.
fn locate(
    source: &Source<'_>,
    records: &[EntityRecord],
    spots: &[Spots<'_>],
    issue: Issue,
) -> SceneError {
    let spot = &spots[issue.entity];
    let mut problem = issue.problem;
    let component = |kind| {
        spot.components
            .iter()
            .find(|&&(k, _)| k == kind)
            .map_or(spot.id, |&(_, text)| text)
    };
    let at = match issue.place {
        Place::Id => spot.id,
        Place::Name => spot.name.unwrap_or(spot.id),
        Place::Parent => spot.parent.unwrap_or(spot.id),
        // `spot.components` is parallel to the record: nothing failed to decode.
        Place::Component(position) => spot.components[position].1,
        Place::Field(kind, field) => {
            let text = component(kind);
            field_text(text, field).unwrap_or(text)
        }
    };
    if let Problem::DuplicateId { id, first_line } = &mut problem {
        *first_line = records
            .iter()
            .position(|record| record.id == *id)
            .map(|first| source.position(spots[first].id).0);
    }
    source.error(at, Some(&records[issue.entity].id), problem)
}

/// The fields of a component as written, each with its slice of the text.
struct Fields<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for Fields<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldsVisitor;

        impl<'de> Visitor<'de> for FieldsVisitor {
            type Value = Fields<'de>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("named fields")
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Fields(Vec::new()))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Fields(fields))
            }
        }

        deserializer.deserialize_any(FieldsVisitor)
    }
}

/// The value of `field` inside the text of a component.
fn field_text<'a>(component: &'a str, field: &str) -> Option<&'a str> {
    let body = &component[component.find('(')?..];
    let fields: Fields<'a> = ron_options().from_str(body).ok()?;
    fields
        .0
        .into_iter()
        .find(|(name, _)| name == field)
        .map(|(_, value)| value.trim().get_ron())
}

/// Components sorted by kind and entities in depth-first preorder: roots in
/// list order, then children in list order. `entities` must be valid.
fn normalize(mut entities: Vec<EntityRecord>) -> Vec<EntityRecord> {
    for entity in &mut entities {
        entity.components.sort_by_key(ComponentData::kind);
    }
    let mut children: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut stack = Vec::new();
    for (index, entity) in entities.iter().enumerate() {
        match &entity.parent {
            Some(parent) => children.entry(parent).or_default().push(index),
            None => stack.push(index),
        }
    }
    stack.reverse();
    let mut order = Vec::with_capacity(entities.len());
    while let Some(index) = stack.pop() {
        order.push(index);
        if let Some(below) = children.get(entities[index].id.as_str()) {
            stack.extend(below.iter().rev());
        }
    }
    let mut slots: Vec<Option<EntityRecord>> = entities.into_iter().map(Some).collect();
    order
        .into_iter()
        .filter_map(|index| slots[index].take())
        .collect()
}

/// The canonical text of a scene.
pub(crate) fn write(entities: &[EntityRecord]) -> Result<String, ron::Error> {
    #[derive(Serialize)]
    struct File<'a> {
        version: u32,
        entities: &'a [EntityRecord],
    }

    let file = File {
        version: SCENE_VERSION,
        entities,
    };
    // The default line break depends on the system.
    let config = PrettyConfig::default().new_line("\n");
    let mut text = ron_options().to_string_pretty(&file, config)?;
    text.push('\n');
    Ok(text)
}

/// Replaces `path` in one step, so that it is never left half written.
/// A symbolic link stays, and the file it points to is replaced.
pub(crate) fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    // Not made from the file name, which may already be as long as allowed.
    let temporary = target.with_file_name(format!(
        ".quilha-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::File::create(&temporary)?;
    let written = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&temporary, &target));
    if result.is_err() {
        // The first error is the one worth reporting.
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Entities written from line 6 on.
    fn scene(entities: &str) -> String {
        format!(
            "(\n    // A comment.\n    version: 1,\n    entities: [\n        /* Before the items. */\n{entities}\n    ],\n)\n"
        )
    }

    fn errors(text: &str) -> String {
        parse(text, Path::new("t.ron")).unwrap_err().to_string()
    }

    /// The errors of a scene with these entity lines.
    fn check(entities: &str, expected: &[&str]) {
        assert_eq!(errors(&scene(entities)), expected.join("\n"), "{entities}");
    }

    #[test]
    fn values_are_located() {
        check(
            r#"        (id: "cube", components: [
            // The next one is wrong.
            Material(grid: true, roughness: 1.5),
        ]),"#,
            &[r#"t.ron:8:45: entity "cube": Material.roughness is 1.5. Use a value from 0 to 1"#],
        );
        // The second line of a component keeps its own columns.
        check(
            r#"        (id: "cube", components: [
            Material(
                // Too bright.
                color: (0.0, 2.0, 0.0),
            ),
        ]),"#,
            &[r#"t.ron:9:24: entity "cube": Material.color is 2. Use a value from 0 to 1"#],
        );
        for (written, shown) in [("NaN", "NaN"), ("inf", "inf"), ("1e39", "inf")] {
            let entities = format!(
                "        (id: \"a\", components: [\n            Transform(position: (0.0, {written}, 0.0)),\n        ]),"
            );
            let expected = format!(
                "t.ron:7:33: entity \"a\": Transform.position is {shown}. Use a finite number"
            );
            check(&entities, &[&expected]);
        }
    }

    #[test]
    fn unknown_names_are_located() {
        check(
            r#"        (id: "cube", components: [
            Material(colour: (1.0, 0.0, 0.0)),
        ]),"#,
            &[
                r#"t.ron:7:22: entity "cube": Material has no field "colour". Did you mean "color"? Fields: color, roughness, metallic, emissive, grid"#,
            ],
        );
        check(
            r#"        (id: "cube", components: [
            Materiel(),
        ]),"#,
            &[
                r#"t.ron:7:13: entity "cube": unknown component "Materiel". Did you mean "Material"?"#,
            ],
        );
        check(
            r#"        (id: "cube", components: [Shape(Cubo)]),"#,
            &[r#"t.ron:6:41: entity "cube": unknown Shape "Cubo". Did you mean "Cube"?"#],
        );
        check(
            r#"        (id: "cube", nmae: "Cube"),"#,
            &[
                r#"t.ron:6:22: entity has no field "nmae". Did you mean "name"? Fields: id, name, parent, components"#,
            ],
        );
    }

    #[test]
    fn entity_rules_are_located() {
        check(
            r#"        (id: "lamp"),
        (
            id: "lamp",
        ),"#,
            &[
                r#"t.ron:8:17: entity "lamp": the id "lamp" is already used at line 6. Give one of them another id"#,
            ],
        );
        check(
            r#"        (id: "lamp"),
        (id: "bulb", parent: "lmap"),"#,
            &[r#"t.ron:7:30: entity "bulb": parent "lmap" does not exist. Did you mean "lamp"?"#],
        );
        check(
            r#"        (id: "a", parent: "b"),
        (id: "b", parent: "a"),"#,
            &[
                r#"t.ron:6:27: entity "a": its parents form a cycle: a -> b -> a. Remove the parent of one of them"#,
            ],
        );
        check(
            r#"        (id: "A b", name: " "),"#,
            &[
                r#"t.ron:6:14: entity "A b": "A b" is not a valid id. Use lowercase letters, digits and single hyphens, such as "a-b""#,
                r#"t.ron:6:27: entity "A b": the name is blank or has control characters. Give it a name with visible text"#,
            ],
        );
        check(
            r#"        (id: "a", components: [Shape(Cube), Shape(Plane)]),
        (id: "b", components: [Sky()]),
        (id: "c", components: [Sky()]),"#,
            &[
                r#"t.ron:6:45: entity "a": Shape appears more than once. Keep only one"#,
                r#"t.ron:8:32: entity "c": a scene has at most one Sky, and "b" already has it. Remove one of them"#,
            ],
        );
        check(
            r#"        (id: "s", components: [Sun(direction: (0.0, 0.0, 0.0))]),
        (id: "c", components: [Camera(), Transform(rotation: (0.0, 0.0, 5.0))]),"#,
            &[
                r#"t.ron:6:47: entity "s": Sun.direction cannot be normalized: it is zero, too small or too large. Point it the way the light travels, such as (0, -1, 0)"#,
                r#"t.ron:7:62: entity "c": a camera cannot have roll. Set the third value of Transform.rotation to 0"#,
            ],
        );
    }

    #[test]
    fn a_third_repeated_component_has_its_own_line() {
        check(
            r#"        (id: "a", components: [
            Shape(Cube),
            Shape(Plane),
            Shape(Sphere),
        ]),"#,
            &[
                r#"t.ron:8:13: entity "a": Shape appears more than once. Keep only one"#,
                r#"t.ron:9:13: entity "a": Shape appears more than once. Keep only one"#,
            ],
        );
    }

    #[test]
    fn the_named_form_loads_and_internal_names_do_not_show() {
        let named = r#"Scene(version: 1, entities: [Entity(id: "a")])"#;
        assert_eq!(parse(named, Path::new("t.ron")).unwrap()[0].id, "a");
        for text in [
            "(entities: [])",
            "(version: 1)",
            "(version: 1, entities: [(name: \"a\")])",
            "Other(version: 1, entities: [])",
            "(version: 1, entities: [Other(id: \"a\")])",
            "(version: 1, entities: [3])",
            "3",
        ] {
            let found = errors(text);
            for internal in ["Header", "Raw"] {
                assert!(!found.contains(internal), "{text}: {found}");
            }
        }
    }

    #[test]
    fn deep_nesting_is_explained() {
        let text = format!("(version: 1, entities: {}", "[".repeat(1000));
        let found = errors(&text);
        assert!(found.contains("nested too deeply"), "{found}");
        assert!(!found.contains("recursion"), "{found}");
    }

    #[test]
    fn comments_before_a_value_are_not_its_position() {
        check(
            r#"        (id: "a", components: [
            Shape(Cube),
            // A second one.
            Shape(Plane),
        ]),
        (
            id: /* again */ "a",
            parent: // missing
                "nobody",
        ),
        (id: "b", components: [Material(roughness: /* é */ 2.0)]),"#,
            &[
                r#"t.ron:9:13: entity "a": Shape appears more than once. Keep only one"#,
                r#"t.ron:12:29: entity "a": the id "a" is already used at line 6. Give one of them another id"#,
                r#"t.ron:14:17: entity "a": parent "nobody" does not exist. Use the id of an existing entity, or remove the parent"#,
                r#"t.ron:16:60: entity "b": Material.roughness is 2. Use a value from 0 to 1"#,
            ],
        );
        assert_eq!(
            errors("(\n    version: // next\n        2,\n)"),
            "t.ron:3:9: version 2 is not supported. This Quilha reads version 1; update Quilha"
        );
    }

    #[test]
    fn columns_count_characters_after_a_bom_and_crlf() {
        let entities =
            r#"        (id: "a", name: "Maçã é 🍎", components: [Material(roughness: 2.0)]),"#;
        let text = format!("\u{feff}{}", scene(entities).replace('\n', "\r\n"));
        assert_eq!(
            errors(&text),
            r#"t.ron:6:70: entity "a": Material.roughness is 2. Use a value from 0 to 1"#
        );
        // On the first line, where the BOM would be counted.
        assert_eq!(
            errors("\u{feff}(version: 2)"),
            "t.ron:1:11: version 2 is not supported. This Quilha reads version 1; update Quilha"
        );
    }

    #[test]
    fn a_future_version_is_not_a_syntax_error() {
        assert_eq!(
            errors("(\n    version: 2,\n    layers: {},\n)"),
            "t.ron:2:14: version 2 is not supported. This Quilha reads version 1; update Quilha"
        );
    }

    #[test]
    fn every_broken_entity_is_reported() {
        let found = errors(&scene(
            r#"        (id: "a", components: [Material(roughness: true), Materiel()]),
        (id: "b", components: [Shape(Cubo)]),
        (id: "c", parent: "a"),"#,
        ));
        let lines: Vec<_> = found.lines().collect();
        assert_eq!(lines.len(), 3, "{found}");
        assert!(lines[0].starts_with("t.ron:6:"), "{found}");
        assert!(lines[0].contains("Fix the RON syntax"), "{found}");
        assert!(lines[2].starts_with("t.ron:7:"), "{found}");

        let syntax = errors("(\n    version: 1,\n    entities: [\n");
        assert!(syntax.starts_with("t.ron:3:16: "), "{syntax}");
    }

    #[test]
    fn a_child_before_its_parent_is_put_after_it() {
        let text = scene(
            r#"        (id: "leaf", parent: "branch"),
        (id: "other"),
        (id: "branch", parent: "tree", components: [Shape(Cube), Transform()]),
        (id: "tree"),"#,
        );
        let entities = parse(&text, Path::new("t.ron")).unwrap();
        let ids: Vec<_> = entities.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["other", "tree", "branch", "leaf"]);
        assert_eq!(entities[2].components[0].kind(), ComponentKind::Transform);
        assert_eq!(entities[2].name, "branch");

        let first = write(&entities).unwrap();
        let again = parse(&first, Path::new("t.ron")).unwrap();
        assert_eq!(again, entities);
        assert_eq!(write(&again).unwrap(), first);
    }

    #[test]
    fn numbers_are_written_exactly_with_unix_line_breaks() {
        let text = scene(
            r#"        (id: "a", components: [Transform(position: (-0.0, 0.1, 1e-7), rotation: (16777216.0, 1e20, -15.387351))]),"#,
        );
        let written = write(&parse(&text, Path::new("t.ron")).unwrap()).unwrap();
        for number in ["-0.0", "0.1", "1e-7", "16777216.0", "1e20", "-15.387351"] {
            assert!(written.contains(number), "{number}: {written}");
        }
        assert!(!written.contains('\r'), "{written:?}");
        assert!(written.ends_with(")\n"), "{written:?}");
        let again = write(&parse(&written, Path::new("t.ron")).unwrap()).unwrap();
        assert_eq!(again, written);
    }
}
