//! The authored scene and its history. Every change goes through [`Command`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::mem;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{DMat4, DQuat, DVec3, EulerRot, Mat4};

use super::error::did_you_mean;
use super::format::{self, write_atomic};
use super::history::{Change, Step, remember};
use super::schema::component_limits;
use super::validate::validate_edit;
use super::{
    Command, ComponentData, ComponentKind, EntityRecord, Ids, Outcome, Problem, SceneError,
    SceneErrors, Transform, new_id,
};

/// A real scene has tens of kilobytes; this bounds what a wrong path can read.
const MAX_SCENE_MIB: u64 = 16;

/// What `keep_place` may change in the axes of an entity, relative to their
/// length, before it is refused as skew.
const MAX_SKEW: f64 = 1e-3;
/// The same, for writing a `Transform` with fewer digits. Below what rounding
/// to four decimals can undo, so that 1 divided and multiplied by 3 is 1 again.
const MAX_ROUNDING: f64 = 2e-5;
/// How far rounding may move an entity, relative to its size: 0.1 mm for one of
/// a meter.
const MAX_SHIFT: f64 = 1e-4;

/// How the file a document was loaded from, or saved to, is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskState {
    /// Nothing was loaded or saved.
    NoFile,
    /// The file has the text that was loaded or saved.
    Same,
    /// Someone else wrote it since, or it cannot be read.
    Changed,
    /// It is not there anymore.
    Missing,
}

/// The file as last read or written. The whole text is kept, so that comparing
/// is exact.
#[derive(Clone, Debug, PartialEq)]
struct Disk {
    path: PathBuf,
    text: Arc<str>,
}

/// A scene being edited. Entities are kept in depth-first preorder, so a
/// subtree is always a contiguous block.
#[derive(Clone, Default)]
pub struct Document {
    entities: Arc<Vec<EntityRecord>>,
    /// As last loaded or saved. Shared, as all the rest is, so that a copy of
    /// the document costs next to nothing.
    saved: Arc<Vec<EntityRecord>>,
    path: Option<PathBuf>,
    disk: Option<Disk>,
    undo: Vec<Arc<Step>>,
    redo: Vec<Arc<Step>>,
}

impl Document {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn open(path: impl Into<PathBuf>) -> Result<Self, SceneErrors> {
        let mut document = Self::new();
        document.apply(Command::Load {
            path: path.into(),
            discard_changes: false,
        })?;
        Ok(document)
    }

    /// An empty scene that `Save` will write to `path`. Nothing is written now.
    pub fn new_at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Some(path.into()),
            ..Self::default()
        }
    }

    /// A text that belongs to `path`, such as unsaved changes given to a game.
    /// The file is not read, so `Save` refuses to replace it.
    pub fn from_text(text: &str, path: &Path) -> Result<Self, SceneErrors> {
        Ok(Self {
            path: Some(path.to_owned()),
            ..Self::from_ron(text, path)?
        })
    }

    /// For scenes embedded in a program: there is no file to save back to.
    /// `origin` only names the text in errors.
    pub fn from_ron(text: &str, origin: &Path) -> Result<Self, SceneErrors> {
        let entities = Arc::new(format::parse(text, origin)?);
        Ok(Self {
            saved: entities.clone(),
            entities,
            ..Self::default()
        })
    }

    pub fn to_ron(&self) -> Result<String, SceneErrors> {
        format::write(&self.entities).map_err(|error| {
            SceneErrors::from(Problem::Io {
                action: "serialize",
                message: error.to_string(),
            })
        })
    }

    pub fn entities(&self) -> &[EntityRecord] {
        &self.entities
    }

    pub fn entity(&self, id: &str) -> Option<&EntityRecord> {
        self.entities.iter().find(|entity| entity.id == id)
    }

    /// The file `Save` writes to when given none.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_modified(&self) -> bool {
        !Arc::ptr_eq(&self.entities, &self.saved) && self.entities != self.saved
    }

    /// Reads the file and compares it with what was loaded or saved.
    pub fn disk_state(&self) -> DiskState {
        let Some(disk) = &self.disk else {
            return DiskState::NoFile;
        };
        // Another length needs no reading, however large the file got.
        let same = fs::metadata(&disk.path).and_then(|found| {
            Ok(found.len() == disk.text.len() as u64
                && fs::read(&disk.path)? == disk.text.as_bytes())
        });
        match same {
            Ok(true) => DiskState::Same,
            Err(error) if error.kind() == io::ErrorKind::NotFound => DiskState::Missing,
            _ => DiskState::Changed,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// What is wrong if `component` replaced the one of `entity`. Changes nothing.
    pub fn check_component(
        &self,
        entity: &str,
        component: &ComponentData,
    ) -> Result<(), SceneErrors> {
        self.edited(Command::SetComponent {
            entity: entity.to_owned(),
            component: component.clone(),
        })
        .map(drop)
    }

    /// Runs one command. On error nothing changes.
    pub fn apply(&mut self, command: Command) -> Result<Outcome, SceneErrors> {
        let name = command.name();
        let (changed, path) = match command {
            Command::Load {
                path,
                discard_changes,
            } => (self.load(&path, discard_changes)?, Some(path)),
            Command::Save { path, overwrite } => (Vec::new(), Some(self.save(path, overwrite)?)),
            Command::Undo => {
                let step = self.undo.pop().ok_or(Problem::NothingToUndo)?;
                let (changed, back) = self.follow(&step);
                self.redo.push(back);
                (changed, None)
            }
            Command::Redo => {
                let step = self.redo.pop().ok_or(Problem::NothingToRedo)?;
                let (changed, back) = self.follow(&step);
                self.undo.push(back);
                (changed, None)
            }
            edit => (self.edit(edit)?, None),
        };
        Ok(Outcome {
            command: name,
            changed,
            path,
        })
    }

    /// Changes the entities as `step` tells. Returns the ids changed and the way
    /// back.
    fn follow(&mut self, step: &Step) -> (Vec<String>, Arc<Step>) {
        let entities = step.apply(&self.entities);
        let change = Change::between(&self.entities, &entities);
        let changed = diff(&self.entities, &entities, change);
        let back = Step::new(&entities, &self.entities, change.reversed());
        self.entities = Arc::new(entities);
        (changed, Arc::new(back))
    }

    /// Runs a list as a whole: the first error restores the document as it was.
    /// `Save` must be last, or a later error would leave the file ahead of it.
    pub fn apply_all(&mut self, commands: Vec<Command>) -> Result<Vec<Outcome>, BatchError> {
        let early_save = commands
            .iter()
            .take(commands.len().saturating_sub(1))
            .position(|command| matches!(command, Command::Save { .. }));
        if let Some(index) = early_save {
            return Err(BatchError {
                index,
                command: "Save",
                errors: Problem::SaveNotLast.into(),
            });
        }

        let backup = self.clone();
        let mut outcomes = Vec::with_capacity(commands.len());
        for (index, command) in commands.into_iter().enumerate() {
            let name = command.name();
            match self.apply(command) {
                Ok(outcome) => outcomes.push(outcome),
                Err(errors) => {
                    *self = backup;
                    return Err(BatchError {
                        index,
                        command: name,
                        errors,
                    });
                }
            }
        }
        Ok(outcomes)
    }

    /// As [`Self::apply_all`], for edits of entities that are one step to undo,
    /// such as a component that only comes along with another.
    pub fn apply_as_one(&mut self, commands: Vec<Command>) -> Result<(), BatchError> {
        let (before, undo) = (self.entities.clone(), self.undo.clone());
        self.apply_all(commands)?;
        self.undo = undo;
        let change = Change::between(&before, &self.entities);
        if !change.is_empty() {
            let back = Step::new(&self.entities, &before, change.reversed());
            remember(&mut self.undo, back);
        }
        Ok(())
    }

    fn load(&mut self, path: &Path, discard_changes: bool) -> Result<Vec<String>, SceneErrors> {
        if self.is_modified() && !discard_changes {
            return Err(Problem::UnsavedChanges.into());
        }
        require_ron(path)?;
        let text = read_scene(path)?;
        let entities = Arc::new(format::parse(&text, path)?);
        let change = Change::between(&self.entities, &entities);
        let changed = diff(&self.entities, &entities, change);
        *self = Self {
            saved: entities.clone(),
            entities,
            path: Some(path.to_owned()),
            disk: Some(Disk {
                path: path.to_owned(),
                text: text.into(),
            }),
            ..Self::default()
        };
        Ok(changed)
    }

    fn save(&mut self, path: Option<PathBuf>, overwrite: bool) -> Result<PathBuf, SceneErrors> {
        let path = path.or_else(|| self.path.clone()).ok_or(Problem::NoPath)?;
        require_ron(&path)?;
        // On Windows it names a hidden stream of another file.
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains(':'))
        {
            return Err(file_error(&path, Problem::ColonInName));
        }
        let text = self.to_ron()?;
        // It could never be loaded again.
        if text.len() as u64 > MAX_SCENE_MIB << 20 {
            let problem = Problem::TooLargeToSave { max: MAX_SCENE_MIB };
            return Err(file_error(&path, problem));
        }
        let written = if overwrite || self.may_replace(&path)? {
            write_atomic(&path, text.as_bytes())
        } else {
            create_file(&path, |path| write_atomic(path, text.as_bytes()))
        };
        written.map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => file_error(&path, Problem::FileExists),
            _ => io_error(&path, "write", &error),
        })?;
        self.warn_about_missing_models(&path);
        self.saved = self.entities.clone();
        self.disk = Some(Disk {
            path: path.clone(),
            text: text.into(),
        });
        self.path = Some(path.clone());
        Ok(path)
    }

    /// Without `overwrite`, only the loaded file is replaced, and only as it was
    /// read. `false` means that there is no file yet, which must stay so until
    /// it is created.
    fn may_replace(&self, path: &Path) -> Result<bool, SceneErrors> {
        let Ok(target) = fs::canonicalize(path) else {
            return Ok(false);
        };
        let loaded = self
            .disk
            .as_ref()
            .filter(|disk| fs::canonicalize(&disk.path).is_ok_and(|loaded| loaded == target));
        if loaded.is_none() {
            return Err(file_error(path, Problem::FileExists));
        }
        if self.disk_state() != DiskState::Same {
            return Err(file_error(path, Problem::ChangedOnDisk));
        }
        Ok(true)
    }

    /// Saving to another folder changes what the paths of models mean.
    fn warn_about_missing_models(&self, scene: &Path) {
        let folder = scene.parent().unwrap_or(Path::new(""));
        for (path, users) in self.missing_models(folder) {
            tracing::warn!(
                "no model at {}, used by {users} entities. Model.path is relative to the scene file",
                folder.join(path).display()
            );
        }
        let components = self.entities.iter().flat_map(|entity| &entity.components);
        let clips: BTreeSet<&str> = components
            .flat_map(|data| data.clip_files())
            .map(|(_, file)| file)
            .filter(|file| !folder.join(file).is_file())
            .collect();
        for file in clips {
            tracing::warn!(
                "no animation at {}. The path is relative to the scene file",
                folder.join(file).display()
            );
        }
        let components = self.entities.iter().flat_map(|entity| &entity.components);
        let materials: BTreeSet<&str> = components
            .filter_map(|data| match data {
                ComponentData::Surface(surface) => Some(surface.paths()),
                _ => None,
            })
            .flatten()
            .filter(|file| !folder.join(file).is_file())
            .collect();
        for file in materials {
            tracing::warn!(
                "no material at {}. The paths of Surface are relative to the scene file",
                folder.join(file).display()
            );
        }
    }

    /// Each model path without a file and how many entities use it.
    fn missing_models(&self, folder: &Path) -> BTreeMap<&str, usize> {
        let mut users = BTreeMap::new();
        for data in self.entities.iter().flat_map(|entity| &entity.components) {
            if let ComponentData::Model(model) = data {
                *users.entry(model.path.as_str()).or_insert(0) += 1;
            }
        }
        users.retain(|path, _| !folder.join(path).is_file());
        users
    }

    /// A copy of the entities with the edit, and where it differs, if the whole
    /// scene is still valid.
    fn edited(&self, command: Command) -> Result<(Vec<EntityRecord>, Change), SceneErrors> {
        let mut entities = Vec::clone(&self.entities);
        edit(&mut entities, command)?;
        let change = Change::between(&self.entities, &entities);
        let errors: Vec<SceneError> =
            validate_edit(&entities, &change.edited(&self.entities, &entities))
                .into_iter()
                .map(|issue| SceneError {
                    entity: Some(entities[issue.entity].id.clone()),
                    ..issue.problem.into()
                })
                .collect();
        if !errors.is_empty() {
            return Err(SceneErrors(errors));
        }
        Ok((entities, change))
    }

    fn edit(&mut self, command: Command) -> Result<Vec<String>, SceneErrors> {
        let (entities, change) = self.edited(command)?;
        if change.is_empty() {
            return Ok(Vec::new());
        }
        let changed = diff(&self.entities, &entities, change);
        let back = Step::new(&entities, &self.entities, change.reversed());
        remember(&mut self.undo, back);
        self.redo.clear();
        self.entities = Arc::new(entities);
        Ok(changed)
    }
}

/// Changes the list as asked. Broken rules are left for `validate` to find.
fn edit(entities: &mut Vec<EntityRecord>, command: Command) -> Result<(), SceneErrors> {
    match command {
        Command::Create {
            id,
            name,
            parent,
            mut components,
        } => {
            let id = id.unwrap_or_else(|| new_id(&name, entities));
            components.sort_by_key(ComponentData::kind);
            let at = end_of_children(entities, parent.as_deref());
            let entity = EntityRecord {
                id,
                name,
                parent,
                components,
            };
            entities.insert(at, entity);
        }
        Command::Delete { entity } => {
            let start = index_of(entities, &entity)?;
            entities.drain(start..block_end(entities, start));
        }
        Command::Rename { entity, name } => {
            let index = index_of(entities, &entity)?;
            entities[index].name = name;
        }
        Command::Duplicate { entity, id, name } => duplicate(entities, &entity, id, name)?,
        Command::Reparent {
            entity,
            parent,
            keep_place,
        } => {
            let start = index_of(entities, &entity)?;
            if entities[start].parent == parent {
                return Ok(());
            }
            let end = block_end(entities, start);
            // What is held starts from the bone, wherever its model is: it stays as it
            // is in the hand when another character takes it.
            let is_held = entities[start].component(ComponentKind::Attach).is_some();
            if keep_place && !is_held {
                keep_in_place(entities, start..end, parent.as_deref())?;
            }
            let mut block: Vec<_> = entities.drain(start..end).collect();
            // A parent inside the block is not found here: a cycle, reported later.
            let at = end_of_children(entities, parent.as_deref());
            block[0].parent = parent;
            entities.splice(at..at, block);
        }
        Command::SetComponent { entity, component } => {
            let index = index_of(entities, &entity)?;
            let components = &mut entities[index].components;
            match components.binary_search_by_key(&component.kind(), ComponentData::kind) {
                Ok(at) => components[at] = component,
                Err(at) => components.insert(at, component),
            }
        }
        Command::RemoveComponent { entity, component } => {
            let index = index_of(entities, &entity)?;
            let components = &mut entities[index].components;
            let Some(at) = components.iter().position(|data| data.kind() == component) else {
                return Err(SceneErrors(vec![SceneError {
                    entity: Some(entity),
                    ..Problem::MissingComponent { kind: component }.into()
                }]));
            };
            components.remove(at);
        }
        Command::Load { .. } | Command::Save { .. } | Command::Undo | Command::Redo => {}
    }
    Ok(())
}

/// Copies the subtree of `source` right after it. Nothing but `parent` refers to
/// an entity, so that is all there is to point at the copies.
fn duplicate(
    entities: &mut Vec<EntityRecord>,
    source: &str,
    id: Option<String>,
    name: Option<String>,
) -> Result<(), SceneErrors> {
    let start = index_of(entities, source)?;
    let end = block_end(entities, start);
    if let Some(id) = &id
        && entities.iter().any(|entity| entity.id == *id)
    {
        return Err(SceneErrors(vec![SceneError {
            entity: Some(source.to_owned()),
            ..Problem::DuplicateId {
                id: id.clone(),
                first_line: None,
            }
            .into()
        }]));
    }
    let mut block = entities[start..end].to_vec();
    if let Some(name) = name {
        block[0].name = name;
    }
    // The ids taken: those of the scene and of the copies made so far.
    let mut ids = Ids::new(entities);
    let mut copies = HashMap::new();
    let mut requested = id;
    for copy in &mut block {
        let id = match requested.take() {
            Some(id) => {
                ids.take(id.clone());
                id
            }
            None => ids.next(&copy.name),
        };
        // The parent comes first, so its copy is known. The root keeps its own.
        if let Some(parent) = &mut copy.parent
            && let Some(new) = copies.get(parent)
        {
            parent.clone_from(new);
        }
        copies.insert(mem::replace(&mut copy.id, id.clone()), id);
    }
    entities.splice(end..end, block);
    Ok(())
}

/// Local to world, as the scene is drawn: an entity without `Transform` does not
/// move what is below it. In `f64`, so that moving does not add error.
fn world_matrix(entities: &[EntityRecord], id: Option<&str>) -> DMat4 {
    let by_id: HashMap<&str, &EntityRecord> = entities
        .iter()
        .map(|entity| (entity.id.as_str(), entity))
        .collect();
    let mut matrix = DMat4::IDENTITY;
    let mut next = id.and_then(|id| by_id.get(id));
    while let Some(entity) = next {
        if let Some(ComponentData::Transform(local)) = entity.component(ComponentKind::Transform) {
            matrix = local_matrix(local) * matrix;
        }
        next = entity.parent.as_deref().and_then(|id| by_id.get(id));
    }
    matrix
}

fn local_matrix(transform: &Transform) -> DMat4 {
    let wide = |values: [f32; 3]| DVec3::from_array(values.map(f64::from));
    let [pitch, yaw, roll] = wide(transform.rotation).to_array().map(f64::to_radians);
    DMat4::from_scale_rotation_translation(
        wide(transform.scale),
        DQuat::from_euler(EulerRot::YXZ, yaw, pitch, roll),
        wide(transform.position),
    )
}

impl Transform {
    /// The one that puts something at `world` when it starts from `above`. Both are
    /// matrices to the world.
    pub fn below(above: Mat4, world: Mat4) -> Result<Self, Problem> {
        place_below(above.as_dmat4(), world.as_dmat4())
    }
}

/// The `Transform` that puts something at `world` when it is below `target`.
fn place_below(target: DMat4, world: DMat4) -> Result<Transform, Problem> {
    let local = target.inverse() * world;
    let (scale, rotation, position) = local.to_scale_rotation_translation();
    let (yaw, pitch, roll) = rotation.normalize().to_euler(EulerRot::YXZ);
    // Skew is lost in the decomposition, and shows when putting it back.
    let rebuilt = DMat4::from_scale_rotation_translation(
        scale,
        DQuat::from_euler(EulerRot::YXZ, yaw, pitch, roll),
        position,
    );
    if !keeps_shape(target * rebuilt, world, MAX_SKEW) {
        return Err(Problem::CannotKeepPlace);
    }
    let scale = scale.to_array();
    if let Some(limits) = component_limits(ComponentKind::Transform, "scale")
        && let Some(value) = scale
            .iter()
            .map(|&value| value as f32)
            .find(|value| !limits.contains(value))
    {
        return Err(Problem::CannotKeepScale {
            value,
            min: *limits.start(),
            max: *limits.end(),
        });
    }

    // Each is rounded with the others exact, so that one that needs its digits
    // does not make the others long.
    let angles = DVec3::new(pitch, yaw, roll).to_array().map(f64::to_degrees);
    let narrow = |values: [f64; 3]| values.map(|value| value as f32 + 0.0);
    let exact = Transform {
        position: narrow(position.to_array()),
        rotation: narrow(angles),
        scale: narrow(scale),
    };
    let same_shape =
        |try_out: &Transform| keeps_shape(target * local_matrix(try_out), world, MAX_ROUNDING);
    // The size of the thing, up to a meter: a small one must not move much.
    let size = [world.x_axis, world.y_axis, world.z_axis]
        .map(|axis| axis.length())
        .into_iter()
        .fold(0.0, f64::max);
    let max_shift = MAX_SHIFT * size.min(1.0);
    Ok(Transform {
        position: shortest(position.to_array(), exact.position, |position| {
            let point = DVec3::from_array(position.map(f64::from));
            let place = target.transform_point3(point);
            place.distance(world.w_axis.truncate()) <= max_shift
        }),
        rotation: shortest(angles, exact.rotation, |rotation| {
            same_shape(&Transform { rotation, ..exact })
        }),
        scale: shortest(scale, exact.scale, |scale| {
            same_shape(&Transform { scale, ..exact })
        }),
    })
}

/// Whether the axes of both are the same but for `error`, relative to the length
/// of each.
fn keeps_shape(found: DMat4, expected: DMat4, error: f64) -> bool {
    [
        (found.x_axis, expected.x_axis),
        (found.y_axis, expected.y_axis),
        (found.z_axis, expected.z_axis),
    ]
    .into_iter()
    .all(|(found, expected)| found.distance(expected) <= error * expected.length())
}

/// The values with the fewest decimals that are good, from four on, as a person
/// would write them; or `exact` if none is.
fn shortest(values: [f64; 3], exact: [f32; 3], is_good: impl Fn([f32; 3]) -> bool) -> [f32; 3] {
    (4..=9)
        .map(|decimals| {
            let unit = 10_f64.powi(decimals);
            // Adding zero turns -0.0 into 0.0.
            values.map(|value| ((value * unit).round() / unit) as f32 + 0.0)
        })
        .find(|&rounded| is_good(rounded))
        .unwrap_or(exact)
}

/// Changes the `Transform` of the first entity of `block` so that it stays where
/// it is below `parent`. A parent that does not exist or is inside the block is
/// left for `validate` to refuse.
fn keep_in_place(
    entities: &mut [EntityRecord],
    block: Range<usize>,
    parent: Option<&str>,
) -> Result<(), SceneErrors> {
    if let Some(parent) = parent {
        let found = entities.iter().position(|entity| entity.id == parent);
        if found.is_none_or(|at| block.contains(&at)) {
            return Ok(());
        }
    }
    let above = world_matrix(entities, entities[block.start].parent.as_deref());
    let target = world_matrix(entities, parent);
    if above == target {
        return Ok(());
    }
    let entity = &mut entities[block.start];
    let own = match entity.component(ComponentKind::Transform) {
        Some(ComponentData::Transform(transform)) => local_matrix(transform),
        _ => DMat4::IDENTITY,
    };
    let world = above * own;
    let transform = place_below(target, world).map_err(|problem| {
        SceneErrors(vec![SceneError {
            entity: Some(entity.id.clone()),
            ..problem.into()
        }])
    })?;
    match entity
        .components
        .binary_search_by_key(&ComponentKind::Transform, ComponentData::kind)
    {
        Ok(at) => entity.components[at] = ComponentData::Transform(transform),
        Err(_) if transform == Transform::default() => {}
        Err(at) => entity
            .components
            .insert(at, ComponentData::Transform(transform)),
    }
    Ok(())
}

fn index_of(entities: &[EntityRecord], id: &str) -> Result<usize, SceneErrors> {
    entities
        .iter()
        .position(|entity| entity.id == id)
        .ok_or_else(|| {
            let known = entities.iter().map(|entity| entity.id.as_str());
            SceneErrors::from(Problem::UnknownEntity {
                id: id.to_owned(),
                suggestion: did_you_mean(id, known).map(str::to_owned),
            })
        })
}

/// One past the subtree that starts at `start`.
fn block_end(entities: &[EntityRecord], start: usize) -> usize {
    let mut inside = HashSet::from([entities[start].id.as_str()]);
    let mut end = start + 1;
    while let Some(entity) = entities.get(end)
        && let Some(parent) = &entity.parent
        && inside.contains(parent.as_str())
    {
        inside.insert(&entity.id);
        end += 1;
    }
    end
}

/// Where a new last child of `parent` goes.
fn end_of_children(entities: &[EntityRecord], parent: Option<&str>) -> usize {
    parent
        .and_then(|parent| entities.iter().position(|entity| entity.id == parent))
        .map_or(entities.len(), |start| block_end(entities, start))
}

/// Ids added or edited, in the order of `after`, then the removed ones.
fn diff(before: &[EntityRecord], after: &[EntityRecord], change: Change) -> Vec<String> {
    let (before, after) = (&before[change.before()], &after[change.after()]);
    let mut old: HashMap<&str, &EntityRecord> = before
        .iter()
        .map(|entity| (entity.id.as_str(), entity))
        .collect();
    let mut changed: Vec<String> = after
        .iter()
        .filter(|entity| old.remove(entity.id.as_str()) != Some(entity))
        .map(|entity| entity.id.clone())
        .collect();
    changed.extend(
        before
            .iter()
            .filter(|entity| old.contains_key(entity.id.as_str()))
            .map(|entity| entity.id.clone()),
    );
    changed
}

/// The text of a scene file, as it is: what a later save compares against.
fn read_scene(path: &Path) -> Result<String, SceneErrors> {
    let max = MAX_SCENE_MIB << 20;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(max + 1).read_to_end(&mut bytes))
        .map_err(|error| io_error(path, "read", &error))?;
    if bytes.len() as u64 > max {
        let problem = Problem::TooLarge { max: MAX_SCENE_MIB };
        return Err(file_error(path, problem));
    }
    String::from_utf8(bytes).map_err(|error| {
        io_error(
            path,
            "read",
            &io::Error::new(io::ErrorKind::InvalidData, error),
        )
    })
}

/// Writes a file that must not exist. The name is reserved first, so that a file
/// someone else creates meanwhile is never replaced; a failure leaves nothing.
fn create_file(path: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    drop(fs::File::create_new(path)?);
    let result = write(path);
    // Only the reservation, which is empty, is removed.
    if result.is_err() && fs::metadata(path).is_ok_and(|found| found.len() == 0) {
        // The first error is the one worth reporting.
        let _ = fs::remove_file(path);
    }
    result
}

fn require_ron(path: &Path) -> Result<(), SceneErrors> {
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ron"))
    {
        Ok(())
    } else {
        Err(file_error(path, Problem::NotRon))
    }
}

fn file_error(path: &Path, problem: Problem) -> SceneErrors {
    SceneErrors(vec![SceneError {
        file: Some(path.to_owned()),
        ..problem.into()
    }])
}

fn io_error(path: &Path, action: &'static str, error: &io::Error) -> SceneErrors {
    let message = error.to_string();
    file_error(path, Problem::Io { action, message })
}

/// The command of a list that failed. The document was left as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct BatchError {
    /// Position in the list, from 0.
    pub index: usize,
    pub command: &'static str,
    pub errors: SceneErrors,
}

impl fmt::Display for BatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let errors = self.errors.to_string();
        let stop = if errors.ends_with(['.', '?']) {
            ""
        } else {
            "."
        };
        write!(
            f,
            "command {} ({}): {errors}{stop} Nothing was changed",
            self.index + 1,
            self.command
        )
    }
}

impl std::error::Error for BatchError {}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::scene::history::MAX_STEPS;
    use crate::scene::{Camera, ComponentKind, Material, Model, Shape, Transform, parse_commands};

    /// A folder of its own, removed at the end of the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let name = format!(
                "quilha-document-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&path);
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn create(name: &str, parent: Option<&str>) -> Command {
        Command::Create {
            id: None,
            name: name.to_owned(),
            parent: parent.map(str::to_owned),
            components: Vec::new(),
        }
    }

    fn delete(entity: &str) -> Command {
        Command::Delete {
            entity: entity.to_owned(),
        }
    }

    fn rename(entity: &str, name: &str) -> Command {
        Command::Rename {
            entity: entity.to_owned(),
            name: name.to_owned(),
        }
    }

    fn reparent(entity: &str, parent: Option<&str>) -> Command {
        Command::Reparent {
            entity: entity.to_owned(),
            parent: parent.map(str::to_owned),
            keep_place: false,
        }
    }

    fn set(entity: &str, component: ComponentData) -> Command {
        Command::SetComponent {
            entity: entity.to_owned(),
            component,
        }
    }

    fn save(path: PathBuf) -> Command {
        Command::Save {
            path: Some(path),
            overwrite: false,
        }
    }

    fn save_over(path: PathBuf) -> Command {
        Command::Save {
            path: Some(path),
            overwrite: true,
        }
    }

    /// `Save` to the file the document has.
    fn save_again() -> Command {
        Command::Save {
            path: None,
            overwrite: false,
        }
    }

    fn load(path: PathBuf, discard_changes: bool) -> Command {
        Command::Load {
            path,
            discard_changes,
        }
    }

    fn run(document: &mut Document, commands: impl IntoIterator<Item = Command>) {
        for command in commands {
            document.apply(command).unwrap();
        }
    }

    fn ids(document: &Document) -> Vec<&str> {
        document.entities().iter().map(|e| e.id.as_str()).collect()
    }

    /// `a` with children `b` (with `b1`, `b2`), `c`, and a root `d`.
    fn tree() -> Document {
        let mut document = Document::new();
        run(
            &mut document,
            [
                create("A", None),
                create("D", None),
                create("B", Some("a")),
                create("C", Some("a")),
                create("B1", Some("b")),
                create("B2", Some("b")),
            ],
        );
        document
    }

    fn assert_same(found: &Document, expected: &Document) {
        assert_eq!(found.entities, expected.entities);
        assert_eq!(found.saved, expected.saved);
        assert_eq!(found.path, expected.path);
        assert_eq!(found.disk, expected.disk);
        assert_eq!(found.undo, expected.undo);
        assert_eq!(found.redo, expected.redo);
    }

    #[test]
    fn undo_copies_only_what_changed() {
        let mut document = Document::new();
        run(
            &mut document,
            (0..50).map(|i| create(&format!("E{i}"), None)),
        );
        for i in 0..100 {
            run(&mut document, [rename("e7", &format!("N{i}"))]);
        }
        let kept: usize = document.undo.iter().map(|step| step.lost()).sum();
        assert_eq!((document.undo.len(), kept), (100, 100));
        // A copy shares it all.
        let copy = document.clone();
        assert!(Arc::ptr_eq(&copy.entities, &document.entities));
        assert!(Arc::ptr_eq(&copy.undo[0], &document.undo[0]));
        for _ in 0..100 {
            run(&mut document, [Command::Undo]);
        }
        assert_eq!(document.entity("e7").unwrap().name, "E7");
        assert_eq!(document.entities.len(), 50);
        for _ in 0..100 {
            run(&mut document, [Command::Redo]);
        }
        assert_same(&document, &copy);
    }

    #[test]
    fn long_texts_are_refused_when_edited_and_when_read() {
        let mut document = tree();
        let before = document.clone();
        let text = |length: usize| "ã".repeat(length);
        let too_long = |what, length, max| Problem::TooLong { what, length, max };
        assert_eq!(
            problem(&mut document, create(&text(201), None)),
            too_long("name", 201, 200)
        );
        assert_eq!(
            problem(&mut document, rename("a", &text(200_000))),
            too_long("name", 200_000, 200)
        );
        let id = Some("a".repeat(201));
        assert_eq!(
            problem(&mut document, duplicate("a", id.as_deref(), None)),
            too_long("id", 201, 200)
        );
        assert_eq!(
            problem(&mut document, reparent("a", id.as_deref())),
            too_long("parent", 201, 200)
        );
        let model = |length: usize| {
            let path = format!("{}.glb", text(length - 4));
            set("a", ComponentData::Model(Model { path }))
        };
        assert_eq!(
            problem(&mut document, model(1025)),
            Problem::LongField {
                kind: ComponentKind::Model,
                field: "path",
                length: 1025,
                max: 1024
            }
        );
        assert_same(&document, &before);
        run(&mut document, [rename("a", &text(200)), model(1024)]);

        let scene = format!(
            "(version: 1, entities: [\n (id: \"a\",\n name: \"{}\", components: [\n \
             Animation(clip: \"{}\")])])",
            text(300),
            text(2000)
        );
        let errors = Document::from_ron(&scene, Path::new("s.ron"))
            .err()
            .unwrap();
        let places: Vec<_> = errors.0.iter().map(|error| error.line).collect();
        assert_eq!(places, [Some(3), Some(4)], "{errors}");
        assert!(
            errors
                .to_string()
                .contains("Animation.clip has 2000 characters")
        );
    }

    #[test]
    fn missing_models_are_counted_once_per_file() {
        let text = r#"(version: 1, entities: [
            (id: "a", components: [Model(path: "Cargo.glb")]),
            (id: "b", components: [Model(path: "Cargo.glb")]),
            (id: "c", components: [Model(path: "../../demos/model/assets/boat.glb")]),
        ])"#;
        let document = Document::from_ron(text, Path::new("s.ron")).unwrap();
        let missing = document.missing_models(Path::new(env!("CARGO_MANIFEST_DIR")));
        assert_eq!(missing.into_iter().collect::<Vec<_>>(), [("Cargo.glb", 2)]);
    }

    #[test]
    fn built_by_commands_saved_and_reloaded() {
        let folder = Folder::new();
        let path = folder.file("s.ron");
        let mut document = tree();
        run(
            &mut document,
            [
                set(
                    "b",
                    ComponentData::Material(Material {
                        color: [0.1, 0.2, 0.3],
                        roughness: 1e-7,
                        grid: true,
                        ..Material::default()
                    }),
                ),
                set("b", ComponentData::Shape(Shape::Sphere)),
                set(
                    "b",
                    ComponentData::Transform(Transform {
                        position: [-0.0, 0.1, 16777216.0],
                        ..Transform::default()
                    }),
                ),
                rename("c", "Maçã \"quoted\" \\"),
            ],
        );
        assert!(document.is_modified());
        let outcome = document.apply(save(path.clone())).unwrap();
        assert_eq!(outcome.path.as_deref(), Some(path.as_path()));
        assert!(!document.is_modified());
        assert_eq!(folder.names(), ["s.ron"]);

        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text, document.to_ron().unwrap());
        assert!(!text.contains('\r'));
        let reloaded = Document::open(&path).unwrap();
        assert_eq!(reloaded.entities(), document.entities());
        assert_eq!(reloaded.to_ron().unwrap(), text);
        assert_eq!(reloaded.path(), Some(path.as_path()));
        assert!(!reloaded.is_modified());

        // Without a path, Save goes back to the same file.
        document.apply(delete("d")).unwrap();
        document.apply(save_again()).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("\"d\""));

        let embedded = Document::from_ron(&text, Path::new("embedded.ron")).unwrap();
        assert_eq!(embedded.entities(), reloaded.entities());
        assert!(embedded.path().is_none() && !embedded.is_modified());
    }

    #[test]
    fn a_failed_command_changes_nothing() {
        let folder = Folder::new();
        let mut document = tree();
        run(&mut document, [save(folder.file("s.ron"))]);
        run(
            &mut document,
            [
                set("d", ComponentData::Camera(Camera::default())),
                rename("d", "Dee"),
                Command::Undo,
            ],
        );
        let before = document.clone();

        let bad_material = ComponentData::Material(Material {
            roughness: 2.0,
            ..Material::default()
        });
        let failing = [
            Command::Create {
                id: Some("a".to_owned()),
                name: "Again".to_owned(),
                parent: None,
                components: Vec::new(),
            },
            create(" ", None),
            create("E", Some("nobody")),
            Command::Create {
                id: None,
                name: "E".to_owned(),
                parent: None,
                components: vec![
                    ComponentData::Shape(Shape::Cube),
                    ComponentData::Shape(Shape::Plane),
                ],
            },
            delete("nobody"),
            rename("a", ""),
            reparent("a", Some("b1")),
            reparent("a", Some("a")),
            reparent("a", Some("nobody")),
            set("a", bad_material),
            set("a", ComponentData::Camera(Camera::default())),
            Command::RemoveComponent {
                entity: "a".to_owned(),
                component: ComponentKind::Shape,
            },
            save(folder.file("s.txt")),
            save(folder.file("missing/s.ron")),
            load(folder.file("missing.ron"), true),
        ];
        for command in failing {
            assert!(document.apply(command.clone()).is_err(), "{command:?}");
            assert_same(&document, &before);
        }
        assert!(document.is_modified());
        assert_eq!(folder.names(), ["s.ron"]);

        let mut fresh = Document::new();
        for (command, problem) in [
            (Command::Undo, Problem::NothingToUndo),
            (Command::Redo, Problem::NothingToRedo),
            (save_again(), Problem::NoPath),
        ] {
            assert_eq!(fresh.apply(command).unwrap_err(), problem.into());
        }
        assert_same(&fresh, &Document::new());
    }

    #[test]
    fn errors_name_the_entity() {
        let mut document = tree();
        let error = document.apply(reparent("a", Some("b1"))).unwrap_err();
        assert_eq!(
            error.to_string(),
            r#"entity "a": its parents form a cycle: a -> b1 -> b -> a. Remove the parent of one of them"#
        );
        let error = document.apply(delete("b11")).unwrap_err().to_string();
        assert!(error.contains("Did you mean"), "{error}");
    }

    #[test]
    fn subtrees_stay_together_and_undo_restores_the_order() {
        let mut document = tree();
        assert_eq!(ids(&document), ["a", "b", "b1", "b2", "c", "d"]);
        let original = document.entities().to_vec();

        let outcome = document.apply(delete("b")).unwrap();
        assert_eq!(outcome.changed, ["b", "b1", "b2"]);
        assert_eq!(ids(&document), ["a", "c", "d"]);
        let outcome = document.apply(Command::Undo).unwrap();
        assert_eq!(outcome.changed, ["b", "b1", "b2"]);
        assert_eq!(document.entities(), original);
        document.apply(Command::Redo).unwrap();
        assert_eq!(ids(&document), ["a", "c", "d"]);
        document.apply(Command::Undo).unwrap();

        // Last among the new siblings, with its subtree.
        let outcome = document.apply(reparent("b", Some("d"))).unwrap();
        assert_eq!(outcome.changed, ["b"]);
        assert_eq!(ids(&document), ["a", "c", "d", "b", "b1", "b2"]);
        document.apply(reparent("c", None)).unwrap();
        assert_eq!(ids(&document), ["a", "d", "b", "b1", "b2", "c"]);

        // The same parent is no change and no undo step.
        let depth = document.undo.len();
        let outcome = document.apply(reparent("b", Some("d"))).unwrap();
        assert!(outcome.changed.is_empty());
        assert_eq!(document.undo.len(), depth);
    }

    #[test]
    fn components_stay_sorted() {
        let mut document = Document::new();
        run(
            &mut document,
            [
                Command::Create {
                    id: None,
                    name: "E".to_owned(),
                    parent: None,
                    components: vec![
                        ComponentData::Material(Material::default()),
                        ComponentData::Transform(Transform::default()),
                    ],
                },
                set("e", ComponentData::Shape(Shape::Plane)),
                set("e", ComponentData::Shape(Shape::Sphere)),
            ],
        );
        let kinds = |document: &Document| -> Vec<_> {
            let components = &document.entity("e").unwrap().components;
            components.iter().map(ComponentData::kind).collect()
        };
        use ComponentKind::{Material as M, Shape as S, Transform as T};
        assert_eq!(kinds(&document), [T, S, M]);
        document
            .apply(Command::RemoveComponent {
                entity: "e".to_owned(),
                component: S,
            })
            .unwrap();
        assert_eq!(kinds(&document), [T, M]);
    }

    #[test]
    fn a_new_edit_forgets_redo_and_history_is_capped() {
        let mut document = tree();
        run(&mut document, [Command::Undo, create("E", None)]);
        assert_eq!(
            document.apply(Command::Redo).unwrap_err(),
            Problem::NothingToRedo.into()
        );
        for step in 0..MAX_STEPS + 5 {
            document.apply(rename("a", &step.to_string())).unwrap();
        }
        for _ in 0..MAX_STEPS {
            document.apply(Command::Undo).unwrap();
        }
        assert!(document.apply(Command::Undo).is_err());
        assert_eq!(document.entity("a").unwrap().name, "4");
    }

    #[test]
    fn rename_keeps_the_id() {
        let mut document = tree();
        let outcome = document.apply(rename("b", "Other")).unwrap();
        assert_eq!(outcome.command, "Rename");
        assert_eq!(outcome.changed, ["b"]);
        assert_eq!(document.entity("b").unwrap().name, "Other");
        assert_eq!(document.entity("b1").unwrap().parent.as_deref(), Some("b"));
    }

    #[test]
    fn undoing_after_a_save_modifies_again() {
        let folder = Folder::new();
        let mut document = tree();
        run(&mut document, [save(folder.file("s.ron")), Command::Undo]);
        assert!(document.is_modified());
        document.apply(Command::Redo).unwrap();
        assert!(!document.is_modified());
    }

    #[test]
    fn load_replaces_only_a_valid_file_over_saved_work() {
        let folder = Folder::new();
        let (good, bad) = (folder.file("good.RON"), folder.file("bad.ron"));
        let mut document = tree();
        run(&mut document, [save(good.clone())]);
        fs::write(&bad, "(version: 1, entities: [(id: \"Bad\")])").unwrap();

        let before = document.clone();
        let error = document.apply(load(bad.clone(), false)).unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with(&format!("{}:1:", bad.display()))
        );
        assert_same(&document, &before);

        run(&mut document, [delete("d")]);
        let before = document.clone();
        assert_eq!(
            document.apply(load(good.clone(), false)).unwrap_err(),
            Problem::UnsavedChanges.into()
        );
        assert_same(&document, &before);

        let outcome = document.apply(load(good.clone(), true)).unwrap();
        assert_eq!(outcome.changed, ["d"]);
        assert_eq!(outcome.path, Some(good));
        assert!(!document.is_modified());
        assert!(document.apply(Command::Undo).is_err());
    }

    #[test]
    fn a_failed_list_restores_everything() {
        let folder = Folder::new();
        let other = folder.file("other.ron");
        Document::new().apply(save(other.clone())).unwrap();
        let mut document = tree();
        run(&mut document, [save(folder.file("s.ron")), Command::Undo]);
        let before = document.clone();

        for commands in [
            vec![create("E", None), delete("nobody")],
            vec![load(other.clone(), true), create("E", None), delete("x")],
        ] {
            let last = commands.len() - 1;
            let error = document.apply_all(commands).unwrap_err();
            assert_eq!((error.index, error.command), (last, "Delete"));
            assert_same(&document, &before);
        }
        let error = document
            .apply_all(vec![create("Eee", None), delete("eea")])
            .unwrap_err();
        let shown = error.to_string();
        assert!(
            shown.starts_with("command 2 (Delete): no entity"),
            "{shown}"
        );
        assert!(shown.ends_with("? Nothing was changed"), "{shown}");
    }

    #[test]
    fn save_in_the_middle_of_a_list_runs_nothing() {
        let folder = Folder::new();
        let mut document = tree();
        let before = document.clone();
        let commands = vec![
            create("E", None),
            save(folder.file("s.ron")),
            create("F", None),
        ];
        let error = document.apply_all(commands).unwrap_err();
        assert_eq!(error.index, 1);
        assert_eq!(error.errors, Problem::SaveNotLast.into());
        assert_same(&document, &before);
        assert!(folder.names().is_empty());

        let commands = vec![create("E", None), save(folder.file("s.ron"))];
        assert_eq!(document.apply_all(commands).unwrap().len(), 2);
        assert_eq!(folder.names(), ["s.ron"]);
        assert!(document.apply_all(Vec::new()).unwrap().is_empty());
    }

    #[test]
    fn writing_is_all_or_nothing() {
        let folder = Folder::new();
        let target = folder.file("s.ron");
        let mut document = tree();
        fs::write(&target, "before").unwrap();
        // The temporary cannot be created.
        let error = document.apply(save(folder.file("missing/s.ron")));
        assert!(error.unwrap_err().to_string().contains("could not write"));
        assert_eq!(fs::read_to_string(&target).unwrap(), "before");
        assert!(document.is_modified() && document.path().is_none());

        // The last step fails: the temporary is removed.
        fs::create_dir(folder.file("dir.ron")).unwrap();
        assert!(document.apply(save_over(folder.file("dir.ron"))).is_err());
        assert_eq!(folder.names(), ["dir.ron", "s.ron"]);
    }

    /// A reader never sees half a file: the old one is replaced, not rewritten,
    /// so another name of it keeps the old text.
    #[test]
    fn saving_replaces_the_file_instead_of_rewriting_it() {
        let folder = Folder::new();
        let (target, old) = (folder.file("s.ron"), folder.file("old.ron"));
        fs::write(&target, "before").unwrap();
        fs::hard_link(&target, &old).unwrap();
        let mut document = tree();
        document.apply(save_over(target.clone())).unwrap();
        assert_eq!(fs::read_to_string(&old).unwrap(), "before");
        let saved = fs::read_to_string(&target).unwrap();
        assert_eq!(saved, document.to_ron().unwrap());
        assert_eq!(folder.names(), ["old.ron", "s.ron"]);
    }

    #[test]
    fn load_is_refused_after_undoing_past_a_save() {
        let folder = Folder::new();
        let path = folder.file("s.ron");
        let mut document = Document::new();
        run(&mut document, [create("A", None), save(path.clone())]);
        run(&mut document, [Command::Undo]);
        assert!(document.undo.is_empty() && document.is_modified());
        assert_eq!(
            document.apply(load(path, false)).unwrap_err(),
            Problem::UnsavedChanges.into()
        );
    }

    #[test]
    fn a_reparented_entity_goes_after_the_other_children() {
        let mut document = tree();
        document.apply(reparent("b1", Some("a"))).unwrap();
        assert_eq!(ids(&document), ["a", "b", "b2", "c", "b1", "d"]);
    }

    #[test]
    fn load_refuses_a_file_that_is_not_ron() {
        let folder = Folder::new();
        let path = folder.file("s.txt");
        fs::write(&path, "(version: 1, entities: [])").unwrap();
        let error = Document::new().apply(load(path, false)).unwrap_err();
        assert_eq!(error.0[0].problem, Problem::NotRon);
    }

    #[test]
    fn a_name_as_long_as_the_system_allows_is_saved() {
        let folder = Folder::new();
        let name = format!("{}.ron", "a".repeat(245));
        let mut document = tree();
        run(&mut document, [save(folder.file(&name))]);
        run(&mut document, [rename("a", "Again"), save_again()]);
        assert_eq!(folder.names(), [name]);
    }

    #[test]
    fn a_colon_in_the_name_is_refused_before_writing() {
        let folder = Folder::new();
        let mut document = tree();
        let error = document
            .apply(save(folder.file("notes.txt:s.ron")))
            .unwrap_err();
        assert_eq!(error.0[0].problem, Problem::ColonInName);
        assert!(folder.names().is_empty());
    }

    #[test]
    fn threads_saving_at_once_do_not_share_a_temporary() {
        let folder = Folder::new();
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let path = folder.file(&format!("{thread}.ron"));
                scope.spawn(move || {
                    let mut document = tree();
                    for _ in 0..20 {
                        document.apply(save(path.clone())).unwrap();
                    }
                });
            }
        });
        assert_eq!(folder.names().len(), 8);
    }

    #[test]
    fn saving_through_a_link_keeps_the_link() {
        let folder = Folder::new();
        let (real, link) = (folder.file("real.ron"), folder.file("link.ron"));
        fs::write(&real, "(version: 1, entities: [])").unwrap();
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&real, &link);
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&real, &link);
        // Windows needs a privilege to create links.
        if linked.is_err() {
            eprintln!("skipped: this account cannot create symbolic links");
            return;
        }
        let mut document = tree();
        run(&mut document, [save_over(link.clone())]);
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(
            fs::read_to_string(&real).unwrap(),
            document.to_ron().unwrap()
        );
        assert_eq!(document.path(), Some(link.as_path()));
    }

    #[test]
    fn the_example_list_runs() {
        let folder = Folder::new();
        let source = folder.file("demo.ron");
        let mut demo = Document::new();
        run(
            &mut demo,
            [
                create("Spheres", None),
                create("Cube", None),
                save(source.clone()),
            ],
        );
        let text = format!(
            r#"[
                Load(path: {source:?}),
                Create(name: "Red Lamp", parent: "spheres", components: [
                    Transform(position: (0.0, 1.0, 0.0)),
                    Shape(Sphere),
                ]),
                SetComponent(entity: "red-lamp", component: Material(color: (0.9, 0.1, 0.1), roughness: 0.2)),
                Rename(entity: "red-lamp", name: "Lamp"),
                Delete(entity: "cube"),
                Undo,
                Save(path: {out:?}),
            ]"#,
            out = folder.file("lamp.ron"),
        );
        let list = parse_commands(&text, Path::new("lamp.ron")).unwrap();
        let outcomes = Document::new().apply_all(list.commands).unwrap();
        let changed: Vec<_> = outcomes.iter().map(|o| o.changed.join(" ")).collect();
        assert_eq!(
            changed,
            [
                "spheres cube",
                "red-lamp",
                "red-lamp",
                "red-lamp",
                "cube",
                "cube",
                ""
            ]
        );
        let json = serde_json::to_string(&outcomes[1]).unwrap();
        assert_eq!(
            json,
            r#"{"command":"Create","changed":["red-lamp"],"path":null}"#
        );
    }

    #[test]
    fn thousands_of_entities_do_not_overflow_or_hang() {
        const DEPTH: usize = 5000;
        let mut text = String::from("(version: 1, entities: [\n");
        // Deepest first, so that loading has to reorder everything.
        for index in (1..DEPTH).rev() {
            text.push_str(&format!(
                "(id: \"e{index}\", parent: \"e{}\"),\n",
                index - 1
            ));
        }
        text.push_str("(id: \"e0\"),\n])");
        let mut document = Document::from_ron(&text, Path::new("deep.ron")).unwrap();
        assert_eq!(document.entities()[DEPTH - 1].id, "e4999");

        run(&mut document, [create("Tip", Some("e4999"))]);
        assert!(document.apply(reparent("e0", Some("tip"))).is_err());
        run(&mut document, [reparent("e1", None), delete("e1")]);
        assert_eq!(ids(&document), ["e0"]);

        let cycle = text.replace("(id: \"e0\")", "(id: \"e0\", parent: \"e4999\")");
        let error = Document::from_ron(&cycle, Path::new("deep.ron"))
            .err()
            .unwrap();
        assert_eq!(error.0.len(), 1);
    }

    fn duplicate(entity: &str, id: Option<&str>, name: Option<&str>) -> Command {
        Command::Duplicate {
            entity: entity.to_owned(),
            id: id.map(str::to_owned),
            name: name.map(str::to_owned),
        }
    }

    fn keep(entity: &str, parent: Option<&str>) -> Command {
        Command::Reparent {
            entity: entity.to_owned(),
            parent: parent.map(str::to_owned),
            keep_place: true,
        }
    }

    fn placed(position: [f32; 3], rotation: [f32; 3], scale: [f32; 3]) -> ComponentData {
        ComponentData::Transform(Transform {
            position,
            rotation,
            scale,
        })
    }

    fn problem(document: &mut Document, command: Command) -> Problem {
        document.apply(command).unwrap_err().0.remove(0).problem
    }

    #[test]
    fn save_refuses_a_file_it_did_not_load() {
        let folder = Folder::new();
        let other = folder.file("other.ron");
        fs::write(&other, "theirs").unwrap();
        let mut fresh = tree();
        let mut new = Document::new_at(&other);
        assert_eq!(new.disk_state(), DiskState::NoFile);
        let mut loaded = tree();
        run(&mut loaded, [save(folder.file("mine.ron"))]);
        for document in [&mut fresh, &mut new, &mut loaded] {
            let before = document.clone();
            let command = save(other.clone());
            assert_eq!(problem(document, command), Problem::FileExists);
            assert_same(document, &before);
        }
        let embedded = loaded.to_ron().unwrap();
        let mut given = Document::from_text(&embedded, &other).unwrap();
        assert_eq!(given.path(), Some(other.as_path()));
        assert_eq!(problem(&mut given, save_again()), Problem::FileExists);
        assert_eq!(fs::read_to_string(&other).unwrap(), "theirs");

        run(&mut loaded, [save_over(other.clone())]);
        assert_eq!(fs::read_to_string(&other).unwrap(), embedded);
        // It is now the file of the document.
        run(&mut loaded, [rename("a", "Again"), save_again()]);
        assert_eq!(loaded.disk_state(), DiskState::Same);
    }

    #[test]
    fn save_refuses_a_file_that_changed() {
        let folder = Folder::new();
        let path = folder.file("s.ron");
        run(&mut tree(), [save(path.clone())]);
        let mut document = Document::open(&path).unwrap();
        run(&mut document, [rename("a", "Mine")]);
        // Of the same length, then of another one.
        let original = fs::read_to_string(&path).unwrap();
        for theirs in [
            original.replace("\"A\"", "\"Z\""),
            format!("{original}// more"),
        ] {
            fs::write(&path, &theirs).unwrap();
            assert_eq!(document.disk_state(), DiskState::Changed);
            let before = document.clone();
            for command in [save_again(), save(path.clone())] {
                assert_eq!(problem(&mut document, command), Problem::ChangedOnDisk);
                assert_same(&document, &before);
                assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
            }
            // Another spelling of the same file is still that file.
            let spelled = folder.0.join(".").join("s.ron");
            assert_eq!(
                problem(&mut document, save(spelled)),
                Problem::ChangedOnDisk
            );
        }
        run(&mut document, [save_over(path.clone())]);
        assert_eq!(document.disk_state(), DiskState::Same);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            document.to_ron().unwrap()
        );

        // Nothing is lost by writing a file that is gone.
        fs::remove_file(&path).unwrap();
        assert_eq!(document.disk_state(), DiskState::Missing);
        run(&mut document, [save_again()]);
        assert_eq!(document.disk_state(), DiskState::Same);
    }

    #[test]
    fn undo_and_redo_remember_the_file() {
        let folder = Folder::new();
        let path = folder.file("s.ron");
        let mut document = tree();
        run(
            &mut document,
            [save(path.clone()), rename("a", "One"), save_again()],
        );
        run(&mut document, [Command::Undo]);
        assert_eq!(document.disk_state(), DiskState::Same);
        run(&mut document, [save_again(), Command::Redo, save_again()]);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            document.to_ron().unwrap()
        );
    }

    #[test]
    fn a_bom_and_crlf_are_not_a_change() {
        let folder = Folder::new();
        let path = folder.file("s.ron");
        let text = format!("\u{feff}{}", tree().to_ron().unwrap().replace('\n', "\r\n"));
        fs::write(&path, text).unwrap();
        let mut document = Document::open(&path).unwrap();
        assert_eq!(document.disk_state(), DiskState::Same);
        run(&mut document, [rename("a", "Again"), save_again()]);
        assert_eq!(document.disk_state(), DiskState::Same);
    }

    #[test]
    fn a_failed_list_restores_what_was_read() {
        let folder = Folder::new();
        let (mine, other) = (folder.file("s.ron"), folder.file("other.ron"));
        run(&mut Document::new(), [save(other.clone())]);
        let mut document = tree();
        run(&mut document, [save(mine.clone())]);
        let before = document.clone();
        let commands = vec![load(other.clone(), false), delete("nobody")];
        assert!(document.apply_all(commands).is_err());
        assert_same(&document, &before);
        // A Save that is refused undoes what came before it in the list.
        let commands = vec![create("E", None), save(other.clone())];
        let error = document.apply_all(commands).unwrap_err();
        assert_eq!((error.index, error.command), (1, "Save"));
        assert_same(&document, &before);
        assert_eq!(document.disk_state(), DiskState::Same);
    }

    #[test]
    fn a_failed_new_file_leaves_nothing_and_replaces_nothing() {
        let folder = Folder::new();
        let path = folder.file("s.ron");
        let failure = |_: &Path| Err(io::Error::other("full disk"));
        assert!(create_file(&path, failure).is_err());
        assert!(folder.names().is_empty());

        // Someone else's text, written over the reservation, stays.
        let replaced = |path: &Path| {
            fs::write(path, "theirs")?;
            Err(io::Error::other("full disk"))
        };
        assert!(create_file(&path, replaced).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "theirs");

        let error = create_file(&path, |_| panic!("an existing file was written"));
        assert_eq!(error.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn load_refuses_a_huge_file() {
        let folder = Folder::new();
        let path = folder.file("s.ron");
        let file = fs::File::create(&path).unwrap();
        file.set_len((MAX_SCENE_MIB << 20) + 1).unwrap();
        assert_eq!(
            problem(&mut Document::new(), load(path, false)),
            Problem::TooLarge { max: 16 }
        );
    }

    #[test]
    fn save_refuses_a_scene_too_large_to_load() {
        let folder = Folder::new();
        let path = folder.file("s.ron");
        let mut document = Document::new();
        let model = |at: usize| Command::Create {
            id: Some(format!("m{at}")),
            name: "m".to_owned(),
            parent: (at > 0).then(|| "m0".to_owned()),
            components: vec![ComponentData::Model(super::super::Model {
                path: "a".repeat(1000) + ".glb",
            })],
        };
        document.apply_all((0..160).map(model).collect()).unwrap();
        let twice = |_| duplicate("m0", None, None);
        document.apply_all((0..110).map(twice).collect()).unwrap();

        assert_eq!(
            problem(&mut document, save(path.clone())),
            Problem::TooLargeToSave { max: 16 }
        );
        assert!(!path.exists());
    }

    #[test]
    fn duplicate_copies_the_subtree_after_the_original() {
        let mut document = tree();
        run(
            &mut document,
            [set("b1", ComponentData::Shape(Shape::Sphere))],
        );
        let before = document.entities().to_vec();

        let outcome = document.apply(duplicate("b", None, None)).unwrap();
        assert_eq!(outcome.changed, ["b-2", "b1-2", "b2-2"]);
        assert_eq!(
            ids(&document),
            ["a", "b", "b1", "b2", "b-2", "b1-2", "b2-2", "c", "d"]
        );
        let copy = |id: &str| document.entity(id).unwrap();
        assert_eq!(copy("b-2").parent.as_deref(), Some("a"));
        assert_eq!(copy("b1-2").parent.as_deref(), Some("b-2"));
        assert_eq!(copy("b2-2").parent.as_deref(), Some("b-2"));
        assert_eq!(copy("b-2").name, "B");
        assert_eq!(copy("b1-2").components, copy("b1").components);

        run(&mut document, [Command::Undo]);
        assert_eq!(document.entities(), before);

        // The requested id and name go to the root only, and what is below it
        // does not take that id.
        let outcome = document
            .apply(duplicate("b", Some("b1-2"), Some("Box")))
            .unwrap();
        assert_eq!(outcome.changed, ["b1-2", "b1-3", "b2-2"]);
        assert_eq!(document.entity("b1-2").unwrap().name, "Box");
        assert_eq!(document.entity("b1-3").unwrap().name, "B1");

        let before = document.clone();
        for taken in ["b", "b1", "d"] {
            assert_eq!(
                problem(&mut document, duplicate("b", Some(taken), None)),
                Problem::DuplicateId {
                    id: taken.to_owned(),
                    first_line: None
                }
            );
            assert_same(&document, &before);
        }
        assert!(document.apply(duplicate("b", Some("B!"), None)).is_err());
        assert!(document.apply(duplicate("nobody", None, None)).is_err());

        run(
            &mut document,
            [set("d", ComponentData::Camera(Camera::default()))],
        );
        assert!(matches!(
            problem(&mut document, duplicate("d", None, None)),
            Problem::SecondOfKind { .. }
        ));
    }

    /// The matrix each entity is drawn with.
    fn world(document: &Document, id: &str) -> DMat4 {
        world_matrix(document.entities(), Some(id))
    }

    #[test]
    fn keep_place_keeps_the_world_matrix() {
        let mut document = tree();
        run(
            &mut document,
            [
                set("a", placed([3.0, 0.0, -2.0], [0.0, 30.0, 0.0], [2.0; 3])),
                set("b", placed([1.0, 1.0, 0.0], [20.0, 0.0, 10.0], [1.0; 3])),
                set("b1", placed([0.0, 2.0, 0.0], [0.0; 3], [0.5; 3])),
                set("d", placed([0.0, 5.0, 0.0], [0.0, -45.0, 0.0], [3.0; 3])),
            ],
        );
        for (entity, parent) in [
            ("b", Some("d")),
            ("b", None),
            ("b", Some("c")),
            // `c` has no Transform, and `b1` moves out of two levels.
            ("b1", Some("c")),
            ("b1", None),
            ("b2", Some("d")),
        ] {
            let before = world(&document, entity);
            run(&mut document, [keep(entity, parent)]);
            let after = world(&document, entity);
            assert!(
                after.abs_diff_eq(before, 1e-3),
                "{entity} under {parent:?}: {before} became {after}"
            );
        }
    }

    #[test]
    fn keep_place_writes_short_numbers_only_when_needed() {
        let mut document = tree();
        run(
            &mut document,
            [set("a", placed([1.0, 0.0, 0.0], [0.0; 3], [1.0; 3]))],
        );
        // `b` has no Transform, so it gets one.
        run(&mut document, [keep("b", None)]);
        assert_eq!(
            document.entity("b").unwrap().components,
            [placed([1.0, 0.0, 0.0], [0.0; 3], [1.0; 3])]
        );
        assert_eq!(document.to_ron().unwrap().matches("-0.0").count(), 0);
        // Neither `b` nor `d` moves `b1` anywhere else than `b` alone did.
        run(&mut document, [keep("c", Some("d"))]);
        assert_eq!(
            document.entity("c").unwrap().components,
            [placed([1.0, 0.0, 0.0], [0.0; 3], [1.0; 3])]
        );
        // Between parents at the same place there is nothing to do.
        run(&mut document, [keep("b1", Some("b2"))]);
        assert!(document.entity("b1").unwrap().components.is_empty());
        // Back under `a`: the offsets cancel, and the Transform stays.
        run(&mut document, [keep("b", Some("a"))]);
        assert_eq!(
            document.entity("b").unwrap().components,
            [placed([0.0; 3], [0.0; 3], [1.0; 3])]
        );

        // A parent that is missing or below is still what is reported.
        for parent in ["b", "b2", "nobody"] {
            let error = document.apply(keep("b", Some(parent))).unwrap_err();
            assert!(
                matches!(
                    error.0[0].problem,
                    Problem::Cycle { .. } | Problem::MissingParent { .. }
                ),
                "{error}"
            );
        }
    }

    #[test]
    fn keep_place_refuses_skew() {
        let mut document = tree();
        run(
            &mut document,
            [
                set("a", placed([0.0; 3], [0.0; 3], [2.0, 1.0, 1.0])),
                set("b", placed([0.0; 3], [0.0, 45.0, 0.0], [1.0; 3])),
            ],
        );
        let before = document.clone();
        let error = document.apply(keep("b", None)).unwrap_err();
        assert_eq!(error.0[0].problem, Problem::CannotKeepPlace);
        assert_eq!(error.0[0].entity.as_deref(), Some("b"));
        assert_same(&document, &before);
        run(&mut document, [reparent("b", None)]);
    }

    /// How much the axes and the place changed, relative to the size.
    fn drift(before: DMat4, after: DMat4) -> f64 {
        let axes = [
            (before.x_axis, after.x_axis),
            (before.y_axis, after.y_axis),
            (before.z_axis, after.z_axis),
        ];
        let size = before.x_axis.length();
        axes.into_iter()
            .map(|(before, after)| before.distance(after) / before.length())
            .fold(before.w_axis.distance(after.w_axis) / size, f64::max)
    }

    #[test]
    fn keep_place_keeps_small_things_below_large_ones() {
        let floor = placed([0.0, -0.1, 0.0], [0.0; 3], [40.0, 0.2, 40.0]);
        for (size, yaw) in [(0.05, 0.0), (0.03, 0.0), (0.03, 30.0), (0.0123, 77.7)] {
            let own = placed([3.123, 2.0, 1.777], [0.0, yaw, 0.0], [size; 3]);
            let mut document = tree();
            run(
                &mut document,
                [set("a", floor.clone()), set("d", own.clone())],
            );
            let start = world(&document, "d");
            run(&mut document, [keep("d", Some("a"))]);
            let below = world(&document, "d");
            assert!(drift(start, below) < 3e-4, "{size} {yaw}: {start} {below}");
            run(&mut document, [keep("d", None)]);
            // Round numbers come back as they were.
            assert_eq!(document.entity("d").unwrap().components, [own]);
        }
    }

    #[test]
    fn keep_place_tells_when_the_scale_does_not_fit() {
        let mut document = tree();
        run(
            &mut document,
            [
                set("a", placed([0.0; 3], [0.0; 3], [100.0, 1.0, 100.0])),
                set("d", placed([0.0; 3], [0.0; 3], [0.005; 3])),
            ],
        );
        let before = document.clone();
        let error = document.apply(keep("d", Some("a"))).unwrap_err();
        assert!(
            matches!(error.0[0].problem, Problem::CannotKeepScale { value, .. } if value == 5e-5),
            "{error}"
        );
        assert_same(&document, &before);
    }

    #[test]
    fn keep_place_refuses_the_skew_of_a_small_thing() {
        let mut document = tree();
        run(
            &mut document,
            [
                set("a", placed([0.0; 3], [0.0; 3], [2.0, 1.0, 1.0])),
                set("b", placed([0.0; 3], [0.0, 45.0, 0.0], [0.0005; 3])),
            ],
        );
        let problem = problem(&mut document, keep("b", None));
        assert_eq!(problem, Problem::CannotKeepPlace);
    }

    #[test]
    fn checking_a_component_changes_nothing() {
        let mut document = tree();
        run(&mut document, [Command::Undo]);
        let before = document.clone();
        let material = |roughness| {
            ComponentData::Material(Material {
                roughness,
                ..Material::default()
            })
        };
        assert!(document.check_component("a", &material(0.5)).is_ok());
        let error = document.check_component("a", &material(2.0)).unwrap_err();
        assert!(matches!(error.0[0].problem, Problem::OutOfRange { .. }));
        assert!(document.check_component("nobody", &material(0.5)).is_err());
        assert_same(&document, &before);
        assert!(document.can_undo() && document.can_redo());
        assert!(!Document::new().can_undo() && !Document::new().can_redo());
    }

    #[test]
    fn the_scenes_of_the_demos_stay_canonical_and_lit() {
        let demos = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos");
        for scene in [
            "basic/scenes/demo.ron",
            "model/scenes/harbor.ron",
            "model/scenes/reference.ron",
            "model/scenes/room.ron",
            "workshop/scenes/workshop.ron",
        ] {
            let path = demos.join(scene);
            let document = Document::open(&path).unwrap();
            let text = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
            assert_eq!(document.to_ron().unwrap(), text, "{scene}");
            if scene.ends_with("room.ron") || scene.ends_with("workshop.ron") {
                let light = crate::scene::check_light(&document).unwrap();
                assert_eq!(light, crate::scene::LightStatus::Current, "{scene}");
            }
        }
    }
}
