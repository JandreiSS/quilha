//! What can be wrong with a scene or a command, and how it is reported.

use std::fmt;
use std::mem;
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
    /// `what` is "id", "name" or "parent".
    #[error("the {what} has {length} characters. Use at most {max}")]
    TooLong {
        what: &'static str,
        length: usize,
        max: usize,
    },
    #[error("{kind}.{field} has {length} characters. Use at most {max}")]
    LongField {
        kind: ComponentKind,
        field: &'static str,
        length: usize,
        max: usize,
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
    #[error("a scene has at most {max} {kind}. Remove one of them")]
    TooMany { kind: ComponentKind, max: usize },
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
    #[error(
        "Sun.direction cannot be normalized: it is zero, too small or too large. Point it the way the light travels, such as (0, -1, 0)"
    )]
    BadDirection,
    #[error(
        "Model.path is {path:?}. Use a .gltf or .glb file relative to the scene file and written with /, such as \"models/boat.glb\".{}",
        from_fbx(path)
    )]
    BadModelPath { path: String },
    #[error(
        "Animation.file is {path:?}. Use a .clip file relative to the scene file and written with /, such as \"moves/walk.clip\", or leave it empty to use the clips of the model.{}",
        from_fbx(path)
    )]
    BadClipPath { path: String },
    #[error(
        "SpotLight.inner_angle is {inner} degrees, wider than outer_angle ({outer}). Make inner_angle at most outer_angle"
    )]
    SpotAngles { inner: f32, outer: f32 },
    /// The file of a `Model` is missing or broken. The text names it.
    #[error("{0}")]
    BadModel(String),
    /// The `file` of an `Animation` is missing, broken or cannot move the model.
    /// The text names it.
    #[error("{0}")]
    BadClips(String),
    #[error(
        "Animation.clip is {clip:?}, which {path:?} does not have.{}",
        or_clips(clip, known)
    )]
    MissingClip {
        clip: String,
        /// Of the model, or of the file of the `Animation`.
        path: String,
        known: Vec<String>,
    },
    /// A clip of a `Locomotion` or of `Gestures` that is a file, but not a path of
    /// a scene.
    #[error(
        "{kind}.{field} is {path:?}. Use a .clip file relative to the scene file and written with /, such as \"moves/walk.clip\", or the name of a clip of the model"
    )]
    BadMove {
        kind: ComponentKind,
        field: &'static str,
        path: String,
    },
    #[error(
        "{kind}.{field} is {clip:?}, which is not a clip of {path:?}.{}",
        or_moves(clip, known)
    )]
    MissingMove {
        kind: ComponentKind,
        field: &'static str,
        clip: String,
        /// Of the model, or of the file.
        path: String,
        known: Vec<String>,
    },
    #[error(
        "Locomotion moves the Model of the same entity, and there is none. Add a Model with a skeleton before it"
    )]
    LocomotionWithoutModel,
    #[error(
        "Locomotion follows a Walker, and there is none here or above. Add a Walker, or put the entity below the one that has it"
    )]
    LocomotionWithoutWalker,
    #[error(
        "Animation and Locomotion would both move the Model of the entity. Remove one of the two"
    )]
    LocomotionWithAnimation,
    #[error(
        "Gestures are made by the body of a Locomotion of the same entity, and there is none. Add a Locomotion before them"
    )]
    GesturesWithoutLocomotion,
    #[error(
        "PlayerView moves the Camera of the same entity, and there is none. Add a Camera, or put PlayerView on the entity that has it"
    )]
    PlayerViewWithoutCamera,
    #[error(
        "PlayerView follows the Walker of its parent, which has none. Put the entity of the Camera directly below the one that has the Walker"
    )]
    PlayerViewWithoutWalker,
    #[error("PlayerView and Attach would both place the Camera. Remove one of the two")]
    PlayerViewWithAttach,
    #[error(
        "Attach holds the entity to a bone of the Model of its parent, and the parent has none. Put it directly below the entity with the Model, or remove Attach"
    )]
    AttachWithoutModel,
    #[error(
        "Attach.bone is {bone:?}, which the skeleton of {path:?} does not have.{}",
        or_bones(bone, known)
    )]
    MissingBone {
        bone: String,
        /// Of the model.
        path: String,
        known: Vec<String>,
    },
    #[error(
        "Surface.{field} has {path:?}. Use a .material.ron file relative to the scene file and written with /, such as \"materials/bark.material.ron\""
    )]
    BadMaterialPath { field: &'static str, path: String },
    /// The file of a `Surface` is missing or broken. The text names it.
    #[error("{0}")]
    BadMaterial(String),
    #[error("Surface covers the Shape or the Model of the same entity, and there is none. Add one")]
    SurfaceOfNothing,
    #[error(
        "Surface.parts names parts of the Model of the same entity, and there is none. Add a Model, or use Surface.path"
    )]
    PartsWithoutModel,
    #[error(
        "Surface.parts has {part:?}, which {path:?} does not have.{}",
        or_parts(part, known)
    )]
    MissingPart {
        part: String,
        /// Of the model.
        path: String,
        known: Vec<String>,
    },
    /// A file of the scene is, or may be, outside the folder of its project.
    /// The text names it.
    #[error("{0}")]
    OutsideProject(String),
    /// A `LightVolume` or `ReflectionProbe` that cannot be baked. The text tells
    /// why.
    #[error("{0}")]
    BadBox(String),
    #[error(
        "MeshCollider uses the triangles of the Model of the same entity, and there is none. Add a Model, or use BoxCollider, BallCollider or CylinderCollider instead"
    )]
    MeshColliderWithoutModel,
    #[error(
        "MeshCollider is for what does not move, and \"{body}\" is a Body(Dynamic). Use BoxCollider, BallCollider or CylinderCollider, or change that body"
    )]
    MovingMeshCollider { body: String },
    #[error(
        "{body}(Dynamic) is below \"{mover}\", which moves by itself, so two would place it. Take it out of \"{mover}\", or remove one of the two"
    )]
    TwoMovers { body: ComponentKind, mover: String },
    #[error(
        "a moving {body} has no collider, here or below. Add a {} before the {body}",
        colliders(*body)
    )]
    BodyWithoutCollider { body: ComponentKind },
    #[error(
        "a {body}(Dynamic) has only sensors, so it would fall through everything. Set sensor to false in one of its colliders, or add another"
    )]
    OnlySensors { body: ComponentKind },
    #[error("a {walker} already moves the entity. Remove the {body} or the {walker}")]
    WalkerWithBody {
        walker: ComponentKind,
        body: ComponentKind,
    },
    #[error("a Walker stands upright. Set the first and third values of Transform.rotation to 0")]
    TiltedWalker,
    #[error(
        "{walker}.height is {height}, less than twice its radius of {radius}. Use a height of at \
         least {}, or a smaller radius",
        2.0 * radius
    )]
    ShortWalker {
        walker: ComponentKind,
        height: f32,
        radius: f32,
    },
    #[error("{kind}.{field} is {value}. Use a whole number")]
    NotWhole {
        kind: ComponentKind,
        field: &'static str,
        value: f32,
    },
    /// `last` is counted from 0, and `frames` is how many there are.
    #[error(
        "{kind}.{field} reaches frame {last}, but the image of the Sprite has {frames}, counted from 0. Lower it, or raise Sprite.columns or Sprite.rows"
    )]
    NoSuchFrame {
        kind: ComponentKind,
        field: &'static str,
        last: u32,
        frames: u32,
    },
    #[error(
        "Sprite.image is {path:?}. Use a .png file relative to the scene file and written with /, such as \"images/ball.png\""
    )]
    BadImagePath { path: String },
    /// The image of a `Sprite` is missing, broken or does not fit its grid. The
    /// text names it.
    #[error("{0}")]
    BadImage(String),
    #[error(
        "{kind} does nothing in a 2D scene. Remove it, or replace the Camera2d of \"{camera}\" with a Camera"
    )]
    FlatScene { kind: ComponentKind, camera: String },
    #[error(
        "the entity mixes 2D and 3D physics, by itself or with those above it. Use only components that end in 2d, or none of them"
    )]
    Mixed2d3d,
    #[error(
        "{kind} only turns around Z. Set the first two values of Transform.rotation to 0{}",
        in_parent(above)
    )]
    TurnedOutOf2d {
        kind: ComponentKind,
        /// Whose rotation it is, if not of the entity itself.
        above: Option<String>,
    },
    #[error("a Camera2d looks straight ahead. Set Transform.rotation to 0")]
    TurnedCamera2d,
    #[error("a Walker2d stands upright. Set Transform.rotation to 0")]
    TiltedWalker2d,
    #[error("Hinge2d holds a body that turns. Add Body2d(Dynamic) to the same entity")]
    HingeWithoutBody,
    #[error("SpriteAnimation needs a Sprite in the same entity. Add one")]
    AnimationWithoutSprite,
    #[error("a camera cannot have roll. Set the third value of Transform.rotation to 0")]
    CameraRoll,
    #[error(
        "the camera pitch is {pitch} degrees. Set the first value of Transform.rotation from -90 to 90"
    )]
    CameraPitch { pitch: f32 },
    /// A command of a list with its parentheses missing or left over.
    #[error("wrong form of command. Write {form}")]
    WrongForm { form: &'static str },
    #[error("the text is nested too deeply. Remove the extra brackets or parentheses")]
    TooDeep,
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
    #[error(
        "there are unsaved changes. Add discard_changes: true to Load to drop them, or Save them before loading (Save must be last in a list of commands, so load in another one)"
    )]
    UnsavedChanges,
    #[error("there is no file to save to. Give one, as in Save(path: \"scene.ron\")")]
    NoPath,
    #[error("the path is not a .ron file. Use a file name ending in .ron")]
    NotRon,
    #[error("a file name cannot contain ':'. Choose a name without it")]
    ColonInName,
    #[error(
        "the file already exists and this document did not load it. Add overwrite: true to Save to replace it, or save to another path"
    )]
    FileExists,
    #[error(
        "the file changed on disk since it was loaded or saved. Load it again to take those changes, or add overwrite: true to Save to replace them"
    )]
    ChangedOnDisk,
    #[error(
        "the file is larger than {max} MiB, the most a scene may have. Check that it is a scene file"
    )]
    TooLarge { max: u64 },
    #[error(
        "the scene takes more than {max} MiB as text, and a file like that could not be loaded again. Nothing was written. Delete what is not needed, or split it into more scenes"
    )]
    TooLargeToSave { max: u64 },
    #[error(
        "keep_place cannot keep it where it is under that parent: an uneven scale above a rotation would skew it, and Transform has no skew. Make the scale of the parents uniform, or Reparent without keep_place"
    )]
    CannotKeepPlace,
    #[error(
        "keep_place would need a Transform.scale of {value} under that parent, whose own scale it has to undo, and the limits are {min} and {max}. Make the scale of the parents closer to 1, or Reparent without keep_place"
    )]
    CannotKeepScale { value: f32, min: f32, max: f32 },
    #[error("{kind} is a choice, not a set of fields. Set its variant instead")]
    NoFields { kind: ComponentKind },
    #[error("{kind} has fields, not variants. Set one of its fields instead")]
    NoVariants { kind: ComponentKind },
    #[error("{kind}.{field} is a {expected}. Give a value of that type")]
    WrongType {
        kind: ComponentKind,
        field: String,
        expected: &'static str,
    },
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

/// Those that a moving body of this kind can have.
fn colliders(body: ComponentKind) -> &'static str {
    match body {
        ComponentKind::Body2d => "BoxCollider2d or a BallCollider2d",
        _ => "BoxCollider, a BallCollider or a CylinderCollider",
    }
}

fn in_parent(above: &Option<String>) -> String {
    above
        .as_ref()
        .map(|id| format!(" in \"{id}\", which is above it"))
        .unwrap_or_default()
}

/// The known name that `name` most likely meant. Short names allow fewer
/// typos: at most a third of the longer one.
pub(crate) fn did_you_mean<'a>(
    name: &str,
    known: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let name: Vec<char> = name.chars().collect();
    known
        .into_iter()
        .filter_map(|candidate| {
            let length = candidate.chars().count();
            let max = MAX_TYPO.min(name.len().max(length) / 3);
            // Checked first: the distance is at least the difference in length.
            if name.len().abs_diff(length) > max {
                return None;
            }
            let other: Vec<char> = candidate.chars().collect();
            Some((edit_distance(&name, &other, max)?, candidate))
        })
        .min_by_key(|&(distance, _)| distance)
        .map(|(_, candidate)| candidate)
}

/// Levenshtein distance where swapping two neighbors is one edit, or `None`
/// above `max`. Only the cells within `max` of the diagonal are computed.
fn edit_distance(a: &[char], b: &[char], max: usize) -> Option<usize> {
    let over = max + 1;
    let mut before = vec![over; b.len() + 1];
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut row = before.clone();
    for i in 1..=a.len() {
        let from = i.saturating_sub(max).max(1);
        let to = b.len().min(i + max);
        row[from - 1] = if from == 1 { i } else { over };
        let mut lowest = row[from - 1];
        for j in from..=to {
            let mut cost = (previous[j - 1] + usize::from(a[i - 1] != b[j - 1]))
                .min(previous[j] + 1)
                .min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                cost = cost.min(before[j - 2] + 1);
            }
            row[j] = cost;
            lowest = lowest.min(cost);
        }
        if let Some(beyond) = row.get_mut(to + 1) {
            *beyond = over;
        }
        if lowest > max {
            return None;
        }
        // `row` becomes `previous`, and the oldest one is reused.
        mem::swap(&mut before, &mut previous);
        mem::swap(&mut previous, &mut row);
    }
    Some(previous[b.len()]).filter(|&distance| distance <= max)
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

fn from_fbx(path: &str) -> &'static str {
    let is_fbx = path.to_ascii_lowercase().ends_with(".fbx");
    if is_fbx {
        " Turn the .fbx into one with `quilha import file.fbx --out folder`"
    } else {
        ""
    }
}

fn or_clips(name: &str, known: &[String]) -> String {
    if known.is_empty() {
        return " It has no clips: leave Animation.clip empty, or export the model with them"
            .to_owned();
    }
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    or_list(name, &known, "Use one of its clips")
}

fn or_moves(name: &str, known: &[String]) -> String {
    if known.is_empty() {
        return " The model has no clips: use a .clip file".to_owned();
    }
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    let name = super::Locomotion::named(name).1;
    or_list(name, &known, "Use a .clip file or one of its clips")
}

fn or_bones(name: &str, known: &[String]) -> String {
    if known.is_empty() {
        return " It has no skeleton: export the model with it, or remove Attach".to_owned();
    }
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    or_list(name, &known, "Use one of its bones")
}

fn or_parts(name: &str, known: &[String]) -> String {
    let known: Vec<&str> = known.iter().map(String::as_str).collect();
    or_list(name, &known, "Use one of its materials")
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

    #[test]
    fn short_names_allow_fewer_typos() {
        let one = |name, known| did_you_mean(name, [known]);
        assert_eq!(one("lmap", "lamp"), Some("lamp"));
        assert_eq!(one("abcdef", "abdcfe"), Some("abdcfe"));
        assert_eq!(one("abc", "abd"), Some("abd"));
        assert_eq!(one("", "aa"), None);
        assert_eq!(one("x", "a"), None);
        assert_eq!(one("abcde", "abxye"), None);
        assert_eq!(one("abcdefgh", "abcdef"), Some("abcdef"));
        assert_eq!(one("abcdefghi", "abcdef"), None);
    }

    #[test]
    fn the_banded_distance_matches_the_full_one() {
        fn full(a: &[char], b: &[char]) -> usize {
            let mut table = vec![vec![0; b.len() + 1]; a.len() + 1];
            for i in 0..=a.len() {
                for j in 0..=b.len() {
                    table[i][j] = if i == 0 || j == 0 {
                        i + j
                    } else {
                        let mut cost = (table[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]))
                            .min(table[i - 1][j] + 1)
                            .min(table[i][j - 1] + 1);
                        if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                            cost = cost.min(table[i - 2][j - 2] + 1);
                        }
                        cost
                    };
                }
            }
            table[a.len()][b.len()]
        }
        // Every word of up to five letters out of two.
        let words: Vec<Vec<char>> = (1..64_u32)
            .map(|bits| {
                (0..bits.ilog2())
                    .map(|at| if bits >> at & 1 == 1 { 'b' } else { 'a' })
                    .collect()
            })
            .collect();
        for a in &words {
            for b in &words {
                for max in 0..=MAX_TYPO {
                    let expected = Some(full(a, b)).filter(|&distance| distance <= max);
                    assert_eq!(edit_distance(a, b, max), expected, "{a:?} {b:?} {max}");
                }
            }
        }
    }
}
