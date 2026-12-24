//! The authored scene and its history. Every change goes through [`Command`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::mem;
use std::path::{Path, PathBuf};

use super::error::did_you_mean;
use super::format::{self, write_atomic};
use super::validate::validate;
use super::{
    Command, ComponentData, EntityRecord, Outcome, Problem, SceneError, SceneErrors, new_id,
};

const UNDO_LIMIT: usize = 100;

/// A scene being edited. Entities are kept in depth-first preorder, so a
/// subtree is always a contiguous block.
#[derive(Clone, Default)]
pub struct Document {
    entities: Vec<EntityRecord>,
    /// As last loaded or saved.
    saved: Vec<EntityRecord>,
    path: Option<PathBuf>,
    undo: Vec<Vec<EntityRecord>>,
    redo: Vec<Vec<EntityRecord>>,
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

    /// For scenes embedded in a program: there is no file to save back to.
    /// `origin` only names the text in errors.
    pub fn from_ron(text: &str, origin: &Path) -> Result<Self, SceneErrors> {
        let entities = format::parse(text, origin)?;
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
        self.entities != self.saved
    }

    /// Runs one command. On error nothing changes.
    pub fn apply(&mut self, command: Command) -> Result<Outcome, SceneErrors> {
        let name = command.name();
        let (changed, path) = match command {
            Command::Load {
                path,
                discard_changes,
            } => (self.load(&path, discard_changes)?, Some(path)),
            Command::Save { path } => (Vec::new(), Some(self.save(path)?)),
            Command::Undo => {
                let previous = self.undo.pop().ok_or(Problem::NothingToUndo)?;
                let current = mem::replace(&mut self.entities, previous);
                let changed = diff(&current, &self.entities);
                self.redo.push(current);
                (changed, None)
            }
            Command::Redo => {
                let next = self.redo.pop().ok_or(Problem::NothingToRedo)?;
                let current = mem::replace(&mut self.entities, next);
                let changed = diff(&current, &self.entities);
                self.undo.push(current);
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

    fn load(&mut self, path: &Path, discard_changes: bool) -> Result<Vec<String>, SceneErrors> {
        if self.is_modified() && !discard_changes {
            return Err(Problem::UnsavedChanges.into());
        }
        require_ron(path)?;
        let text = fs::read_to_string(path).map_err(|error| io_error(path, "read", &error))?;
        let entities = format::parse(&text, path)?;
        let changed = diff(&self.entities, &entities);
        *self = Self {
            saved: entities.clone(),
            entities,
            path: Some(path.to_owned()),
            ..Self::default()
        };
        Ok(changed)
    }

    fn save(&mut self, path: Option<PathBuf>) -> Result<PathBuf, SceneErrors> {
        let path = path.or_else(|| self.path.clone()).ok_or(Problem::NoPath)?;
        require_ron(&path)?;
        // On Windows it names a hidden stream of another file.
        if path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().contains(':'))
        {
            return Err(SceneErrors(vec![SceneError {
                file: Some(path),
                ..Problem::ColonInName.into()
            }]));
        }
        let text = self.to_ron()?;
        write_atomic(&path, text.as_bytes()).map_err(|error| io_error(&path, "write", &error))?;
        self.warn_about_missing_models(&path);
        self.saved = self.entities.clone();
        self.path = Some(path.clone());
        Ok(path)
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

    /// Edits a copy and commits it only if the whole scene is still valid.
    fn edit(&mut self, command: Command) -> Result<Vec<String>, SceneErrors> {
        let mut entities = self.entities.clone();
        edit(&mut entities, command)?;
        let errors: Vec<SceneError> = validate(&entities)
            .into_iter()
            .map(|issue| SceneError {
                entity: Some(entities[issue.entity].id.clone()),
                ..issue.problem.into()
            })
            .collect();
        if !errors.is_empty() {
            return Err(SceneErrors(errors));
        }
        if entities == self.entities {
            return Ok(Vec::new());
        }
        let changed = diff(&self.entities, &entities);
        self.undo.push(mem::replace(&mut self.entities, entities));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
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
        Command::Reparent { entity, parent } => {
            let start = index_of(entities, &entity)?;
            if entities[start].parent == parent {
                return Ok(());
            }
            let end = block_end(entities, start);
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
fn diff(before: &[EntityRecord], after: &[EntityRecord]) -> Vec<String> {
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

fn require_ron(path: &Path) -> Result<(), SceneErrors> {
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ron"))
    {
        Ok(())
    } else {
        Err(SceneErrors(vec![SceneError {
            file: Some(path.to_owned()),
            ..Problem::NotRon.into()
        }]))
    }
}

fn io_error(path: &Path, action: &'static str, error: &std::io::Error) -> SceneErrors {
    SceneErrors(vec![SceneError {
        file: Some(path.to_owned()),
        ..Problem::Io {
            action,
            message: error.to_string(),
        }
        .into()
    }])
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
    use crate::scene::{Camera, ComponentKind, Material, Shape, Transform, parse_commands};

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
        }
    }

    fn set(entity: &str, component: ComponentData) -> Command {
        Command::SetComponent {
            entity: entity.to_owned(),
            component,
        }
    }

    fn save(path: PathBuf) -> Command {
        Command::Save { path: Some(path) }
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
        assert_eq!(found.undo, expected.undo);
        assert_eq!(found.redo, expected.redo);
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
        document.apply(Command::Save { path: None }).unwrap();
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
            Command::Save {
                path: Some(folder.file("s.txt")),
            },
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
            (Command::Save { path: None }, Problem::NoPath),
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
        for step in 0..UNDO_LIMIT + 5 {
            document.apply(rename("a", &step.to_string())).unwrap();
        }
        for _ in 0..UNDO_LIMIT {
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
        assert!(document.apply(save(folder.file("dir.ron"))).is_err());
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
        document.apply(save(target.clone())).unwrap();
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
        run(
            &mut document,
            [rename("a", "Again"), Command::Save { path: None }],
        );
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
        run(&mut document, [save(link.clone())]);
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
}
