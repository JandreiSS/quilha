//! The material that is open, and the materials of the scene.
//!
//! A material has a file of its own, which each settled change is written to: other
//! scenes may use it too. So it has its own changes to undo, apart from those of the
//! scene.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use quilha_engine::EngineError;
use quilha_engine::render::{Gpu, Renderer};
use quilha_engine::scene::{
    Command, ComponentData, ComponentKind, EntityRecord, MATERIAL_EXTENSION, Material,
    MaterialError, MaterialFile, Surface, material_images,
};

use super::{Editor, Level};
use crate::texts::{self, Message, note};

/// Older changes of a material cannot be undone.
const MOST_UNDONE: usize = 200;

/// A material being edited, in the place of the inspector.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenMaterial {
    /// From the folder of the project.
    pub path: String,
    file: PathBuf,
    /// As in the file.
    now: MaterialFile,
    /// The file, to know when someone else changed it.
    text: String,
    /// What its images were when last looked at.
    images: Watched,
    draft: Option<MaterialFile>,
    /// The picture may still have a draft.
    tried: bool,
    undo: Vec<MaterialFile>,
    redo: Vec<MaterialFile>,
}

impl OpenMaterial {
    /// What the picture has: the draft, or else the file.
    pub fn shown(&self) -> &MaterialFile {
        self.draft.as_ref().unwrap_or(&self.now)
    }

    pub fn is_draft(&self) -> bool {
        self.draft.is_some()
    }

    /// Where it is, to find its images.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Changes when one of its images does.
    pub fn images(&self) -> &Watched {
        &self.images
    }

    pub fn can_undo(&self) -> bool {
        self.draft.is_some() || !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn remember(&mut self, before: MaterialFile) {
        self.undo.push(before);
        if self.undo.len() > MOST_UNDONE {
            self.undo.remove(0);
        }
    }
}

/// Where what covers a surface comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum UsedMaterial {
    /// From the folder of the project.
    File(String),
    /// The own one of a part of a model.
    OfModel {
        /// As in `Model`.
        model: String,
        part: String,
    },
    /// The `Material` of the entity, or what is there without one.
    Own(Material),
}

/// A material of the scene and the entities that have it.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    pub material: UsedMaterial,
    pub entities: Vec<String>,
}

/// What tells one version of a file from another. `None` while there is none.
pub type Stamp = Option<(u64, SystemTime)>;

/// The file of a material and its images, as they were last seen.
pub type Watched = Vec<(PathBuf, Stamp)>;

fn stamp(file: &Path) -> Stamp {
    let data = fs::metadata(file).ok()?;
    Some((data.len(), data.modified().ok()?))
}

fn watch(file: &Path) -> Watched {
    let images = material_images(file).unwrap_or_default();
    let files = std::iter::once(file.to_owned()).chain(images);
    files
        .map(|file| (stamp(&file), file))
        .map(|(at, file)| (file, at))
        .collect()
}

fn watch_images(file: &Path) -> Watched {
    watch(file).split_off(1)
}

/// What the editor knows about materials.
#[derive(Default)]
pub(super) struct Materials {
    open: Option<OpenMaterial>,
    /// The last thing that was changed or undone is the open material.
    last: bool,
    /// By the path that the scene has.
    watched: HashMap<String, Watched>,
}

/// With the end that the name of a material has.
pub(crate) fn with_material_extension(path: &str) -> String {
    if path.is_empty() || path.ends_with(MATERIAL_EXTENSION) {
        return path.to_owned();
    }
    let path = path.strip_suffix(".ron").unwrap_or(path);
    let path = path.strip_suffix(".material").unwrap_or(path);
    format!("{path}{MATERIAL_EXTENSION}")
}

/// Without folders nor ending, to be shown.
pub(crate) fn material_name(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(MATERIAL_EXTENSION).unwrap_or(name)
}

fn surface_of(record: &EntityRecord) -> Surface {
    match record.component(ComponentKind::Surface) {
        Some(ComponentData::Surface(surface)) => surface.clone(),
        _ => Surface::default(),
    }
}

/// Puts the surface in the entity, or takes it away if it says nothing.
fn put(record: &EntityRecord, surface: Surface) -> Option<Command> {
    let entity = record.id.clone();
    if surface != Surface::default() {
        return Some(Command::SetComponent {
            entity,
            component: ComponentData::Surface(surface),
        });
    }
    let there = record.component(ComponentKind::Surface).is_some();
    there.then_some(Command::RemoveComponent {
        entity,
        component: ComponentKind::Surface,
    })
}

impl Editor {
    pub fn material(&self) -> Option<&OpenMaterial> {
        self.materials.open.as_ref()
    }

    /// Whether there is something to undo, in the material or in the scene.
    pub fn can_undo(&self) -> bool {
        self.undoes_material() || self.document.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.redoes_material() || self.document.can_redo()
    }

    /// Whether the next thing to undo is of the open material.
    pub(crate) fn undoes_material(&self) -> bool {
        let open = self.materials.open.as_ref();
        open.is_some_and(|open| open.can_undo() && (self.materials.last || open.is_draft()))
    }

    pub(crate) fn redoes_material(&self) -> bool {
        let open = self.materials.open.as_ref();
        self.materials.last && open.is_some_and(OpenMaterial::can_redo)
    }

    /// The scene was the last thing to change.
    pub(super) fn scene_was_last(&mut self) {
        self.materials.last = false;
    }

    fn tell_material(&mut self, path: &str, error: &MaterialError) {
        let detail = self.project.hide_root(&error.to_string());
        self.tell(
            Level::Error,
            Message::of(|language| texts::material_error(language, path, &detail)),
        );
    }

    /// Whether an entity has something for a material to cover.
    pub(crate) fn can_cover(&self, entity: &str) -> bool {
        let record = self.document.entity(entity);
        record.is_some_and(|record| {
            [ComponentKind::Shape, ComponentKind::Model]
                .iter()
                .any(|&kind| record.component(kind).is_some())
        })
    }

    pub(super) fn open_material(&mut self, path: &str) {
        let file = match self.project.existing(path) {
            Ok(file) => file,
            Err(error) => {
                return self.tell(
                    Level::Error,
                    Message::of(|language| texts::project_error(language, &error)),
                );
            }
        };
        match MaterialFile::open(&file) {
            Ok((now, text)) => {
                // An image outside of the project is not to be opened.
                if let Err(problem) = self.project.check_material(&file, &now) {
                    return self.refuse(&problem.into());
                }
                self.close_material();
                self.materials.open = Some(OpenMaterial {
                    images: watch_images(&file),
                    tried: false,
                    path: path.to_owned(),
                    file,
                    now,
                    text,
                    draft: None,
                    undo: Vec::new(),
                    redo: Vec::new(),
                });
            }
            Err(error) => self.tell_material(path, &error),
        }
    }

    pub(super) fn close_material(&mut self) {
        self.materials.last = false;
        let Some(open) = self.materials.open.take().filter(|open| open.tried) else {
            return;
        };
        // Nothing would take a draft that is still in the picture out of it.
        for path in self.scene_paths(&open.path) {
            self.preview.reload_material(&path);
        }
        self.revision += 1;
    }

    pub(super) fn new_material(&mut self, path: &str, material: &MaterialFile) {
        let path = with_material_extension(path.trim());
        let file = match self.project.writable_material(&path) {
            Ok(file) => file,
            Err(error) => {
                return self.tell(
                    Level::Error,
                    Message::of(|language| texts::project_error(language, &error)),
                );
            }
        };
        if let Some(folder) = file.parent()
            && let Err(error) = fs::create_dir_all(folder)
        {
            return self.tell(
                Level::Error,
                Message::of(|language| texts::cannot_create_folder(language, folder, &error)),
            );
        }
        match material.save(&file, None) {
            Ok(_) => self.open_material(&path),
            Err(MaterialError::Exists(_)) => self.tell(
                Level::Error,
                Message::of(|language| texts::material_already_there(language, &path)),
            ),
            Err(error) => self.tell_material(&path, &error),
        }
    }

    pub(super) fn duplicate_material(&mut self) {
        let Some(open) = &self.materials.open else {
            return;
        };
        let (path, material) = (open.path.clone(), open.now.clone());
        let copy = self.free_material(path.strip_suffix(MATERIAL_EXTENSION).unwrap_or(&path));
        self.new_material(&copy, &material);
    }

    /// `start` or, if there is one there, the next number that is free.
    pub(crate) fn free_material(&self, start: &str) -> String {
        let is_free = |path: &String| {
            let file = self.project.writable_material(path);
            file.map_or(true, |file| !file.exists())
        };
        // Of a copy, the next one, and not a copy of the copy.
        let number = |end: &str| !end.is_empty() && end.bytes().all(|b| b.is_ascii_digit());
        let base = match start.rsplit_once('-') {
            Some((base, end)) if number(end) => base,
            _ => start,
        };
        let first = format!("{start}{MATERIAL_EXTENSION}");
        let next = (2..1000).map(|count| format!("{base}-{count}{MATERIAL_EXTENSION}"));
        let mut names = std::iter::once(first.clone()).chain(next);
        names.find(is_free).unwrap_or(first)
    }

    pub(super) fn draft_material(&mut self, material: MaterialFile) {
        if let Some(open) = &mut self.materials.open {
            open.draft = Some(material);
            open.tried = true;
            self.revision += 1;
        }
    }

    pub(super) fn drop_material_draft(&mut self) -> bool {
        let open = self.materials.open.as_mut();
        let dropped = open.is_some_and(|open| open.draft.take().is_some());
        if dropped {
            self.revision += 1;
        }
        dropped
    }

    /// Writes the draft to the file, as one step to undo.
    pub(super) fn commit_material(&mut self) {
        let draft = self.materials.open.as_mut().and_then(|it| it.draft.take());
        if let Some(material) = draft {
            self.set_material(material);
        }
    }

    pub(super) fn set_material(&mut self, material: MaterialFile) {
        let Some(open) = &self.materials.open else {
            return;
        };
        let before = open.now.clone();
        if before != material && self.write_material(material) {
            if let Some(open) = &mut self.materials.open {
                open.remember(before);
                open.redo.clear();
            }
            self.materials.last = true;
        }
    }

    /// Without a draft, which is dropped instead.
    pub(super) fn undo_material(&mut self) {
        if self.drop_material_draft() {
            return;
        }
        let open = self.materials.open.as_mut();
        let Some((back, now)) = open.and_then(|open| Some((open.undo.pop()?, open.now.clone())))
        else {
            return;
        };
        let text = self.material_text();
        let done = self.write_material(back.clone());
        if let Some(open) = &mut self.materials.open {
            if done {
                open.redo.push(now);
            } else if open.text == text {
                open.undo.push(back);
            }
        }
        self.materials.last = true;
    }

    pub(super) fn redo_material(&mut self) {
        let open = self.materials.open.as_mut();
        let Some((next, now)) = open.and_then(|open| Some((open.redo.pop()?, open.now.clone())))
        else {
            return;
        };
        let text = self.material_text();
        let done = self.write_material(next.clone());
        if let Some(open) = &mut self.materials.open {
            if done {
                open.remember(now);
            } else if open.text == text {
                open.redo.push(next);
            }
        }
        self.materials.last = true;
    }

    /// With another one, the step that was being taken back is not the last anymore.
    fn material_text(&self) -> String {
        let open = self.materials.open.as_ref();
        open.map(|open| open.text.clone()).unwrap_or_default()
    }

    /// Whether the file has it now. If not, there is a notice.
    fn write_material(&mut self, material: MaterialFile) -> bool {
        self.revision += 1;
        let Some(open) = &mut self.materials.open else {
            return false;
        };
        if let Err(problem) = self.project.check_material(&open.file, &material) {
            self.refuse(&problem.into());
            return false;
        }
        match material.save(&open.file, Some(&open.text)) {
            Ok(text) => {
                open.now = material;
                open.text = text;
                open.images = watch_images(&open.file);
                let (path, file) = (open.path.clone(), open.file.clone());
                // It is already shown.
                for used in self.scene_paths(&path) {
                    self.materials.watched.insert(used, watch(&file));
                }
                true
            }
            Err(MaterialError::Changed(_)) => {
                self.look_at_open_material();
                false
            }
            Err(error) => {
                let path = open.path.clone();
                self.tell_material(&path, &error);
                false
            }
        }
    }

    /// How the scene names a material of the project: there may be more than one way.
    fn scene_paths(&self, material: &str) -> Vec<String> {
        let used = used_paths(self);
        let is_it = |path: &String| self.material_from_scene(path).as_deref() == Some(material);
        used.into_iter().filter(is_it).collect()
    }

    /// From the folder of the project, a path of `Surface`. `None` if it leaves it.
    pub(crate) fn material_from_scene(&self, path: &str) -> Option<String> {
        self.project.from_scene(self.document.path()?, path)
    }

    /// Before the picture: shows what the file may not have yet.
    pub(super) fn show_open_material(
        &mut self,
        gpu: &Gpu,
        renderer: &mut Renderer,
    ) -> Result<(), EngineError> {
        let Some(open) = &self.materials.open else {
            return Ok(());
        };
        for path in self.scene_paths(&open.path) {
            let (shown, draft) = (open.shown(), open.is_draft());
            if shown.validate().is_ok() {
                self.preview
                    .show_material(&path, shown, draft, gpu, renderer)?;
            }
        }
        Ok(())
    }

    /// Takes what someone else wrote in the files of the materials, as an AI does
    /// through the MCP server. Waits while a value is being changed.
    pub(super) fn look_at_materials(&mut self) {
        if self
            .materials
            .open
            .as_ref()
            .is_some_and(OpenMaterial::is_draft)
        {
            return;
        }
        self.look_at_open_material();
        let folder = self.document.path().and_then(Path::parent);
        let folder = folder.unwrap_or(Path::new("")).to_owned();
        let used = used_paths(self);
        self.materials.watched.retain(|path, _| used.contains(path));
        for path in used {
            let file = folder.join(&path);
            let known = self.materials.watched.get(&path);
            if known.is_some_and(|known| known.iter().all(|(file, at)| stamp(file) == *at)) {
                continue;
            }
            // The first time, it is what the picture reads.
            if known.is_some() {
                self.preview.reload_material(&path);
                self.revision += 1;
            }
            self.materials.watched.insert(path, watch(&file));
        }
    }

    fn look_at_open_material(&mut self) {
        let Some(open) = &mut self.materials.open else {
            return;
        };
        let same = fs::read_to_string(&open.file).is_ok_and(|text| text == open.text);
        if same {
            for (file, at) in &mut open.images {
                *at = stamp(file);
            }
            return;
        }
        let path = open.path.clone();
        match MaterialFile::open(&open.file) {
            Ok((now, text)) => {
                let before = std::mem::replace(&mut open.now, now);
                open.text = text;
                open.images = watch_images(&open.file);
                if before != open.now {
                    // What was here can be taken back.
                    open.remember(before);
                    open.redo.clear();
                    self.materials.last = true;
                    self.tell(
                        Level::Info,
                        Message::of(|language| texts::material_reloaded(language, &path)),
                    );
                }
            }
            Err(error) => {
                self.close_material();
                self.tell_material(&path, &error);
            }
        }
        self.revision += 1;
    }

    /// Puts a material of the project in an entity, or in one part of its model.
    /// An empty `material` takes away what was there.
    pub(super) fn apply_material(&mut self, entity: &str, part: Option<String>, material: &str) {
        let Some(record) = self.document.entity(entity).cloned() else {
            return;
        };
        let Some(path) = self.path_of_material(material) else {
            return;
        };
        let mut surface = surface_of(&record);
        match part {
            Some(part) if path.is_empty() && surface.path.is_empty() => {
                surface.parts.remove(&part);
            }
            // An empty one keeps the material of the model.
            Some(part) => {
                surface.parts.insert(part, path);
            }
            None => {
                surface = Surface {
                    path,
                    ..Surface::default()
                };
            }
        }
        if let Some(command) = put(&record, surface) {
            self.apply(command);
        }
    }

    /// For `Surface`. `None` if there is a notice about why it cannot be.
    fn path_of_material(&mut self, material: &str) -> Option<String> {
        if material.is_empty() {
            return Some(String::new());
        }
        let Some(scene) = self.document.path() else {
            self.tell(Level::Error, note::MATERIAL_NEEDS_FILE);
            return None;
        };
        match self.project.material_path(scene, material) {
            Ok(path) => Some(path),
            Err(error) => {
                self.tell(
                    Level::Error,
                    Message::of(|language| texts::project_error(language, &error)),
                );
                None
            }
        }
    }

    /// Each material of the scene, in the order in which they are first used. The
    /// parts of a model are known once it is loaded.
    pub fn materials_in_use(&self) -> Vec<Use> {
        let mut uses: Vec<Use> = Vec::new();
        for record in self.document.entities() {
            for material in self.materials_of(record) {
                let known = uses.iter_mut().find(|known| known.material == material);
                match known {
                    Some(known) if known.entities.contains(&record.id) => {}
                    Some(known) => known.entities.push(record.id.clone()),
                    None => uses.push(Use {
                        material,
                        entities: vec![record.id.clone()],
                    }),
                }
            }
        }
        uses
    }

    fn materials_of(&self, record: &EntityRecord) -> Vec<UsedMaterial> {
        let surface = surface_of(record);
        // One that leaves the project keeps the path of the scene.
        let file = |path: &str| {
            let path = self.material_from_scene(path);
            path.map(UsedMaterial::File)
        };
        if let Some(ComponentData::Model(model)) = record.component(ComponentKind::Model) {
            let names = self.preview.part_names(&record.id);
            if names.is_empty() {
                return surface.paths().filter_map(file).collect();
            }
            let of_part = |part: String| match surface.of_part(&part) {
                Some(path) => file(path),
                None => Some(UsedMaterial::OfModel {
                    model: model.path.clone(),
                    part,
                }),
            };
            return names.into_iter().filter_map(of_part).collect();
        }
        if record.component(ComponentKind::Shape).is_none() {
            return Vec::new();
        }
        if !surface.path.is_empty() {
            return file(&surface.path).into_iter().collect();
        }
        let own = match record.component(ComponentKind::Material) {
            Some(ComponentData::Material(material)) => material.clone(),
            _ => Material::default(),
        };
        vec![UsedMaterial::Own(own)]
    }

    /// Puts another material wherever `from` is, as one step to undo.
    pub(super) fn swap_material(&mut self, from: &UsedMaterial, to: &str) {
        let Some(to) = self.path_of_material(to).filter(|to| !to.is_empty()) else {
            return;
        };
        let is_from = |path: &str| match from {
            UsedMaterial::File(from) => self.material_from_scene(path).as_ref() == Some(from),
            _ => false,
        };
        let mut commands = Vec::new();
        for record in self.document.entities() {
            if !self.materials_of(record).contains(from) {
                continue;
            }
            let mut surface = surface_of(record);
            match from {
                UsedMaterial::File(_) => {
                    let parts = surface.parts.values_mut();
                    for path in parts.chain([&mut surface.path]) {
                        if is_from(path) {
                            path.clone_from(&to);
                        }
                    }
                }
                UsedMaterial::OfModel { part, .. } => {
                    surface.parts.insert(part.clone(), to.clone());
                }
                UsedMaterial::Own(_) => surface.path.clone_from(&to),
            }
            commands.extend(put(record, surface));
        }
        if let Err(error) = self.document.apply_as_one(commands) {
            return self.refuse(&error.errors);
        }
        self.scene_was_last();
        self.follow_document();
    }
}

/// The paths of materials that the scene has, each once and always in the same
/// order.
fn used_paths(editor: &Editor) -> BTreeSet<String> {
    let records = editor.document.entities().iter();
    let surfaces = records.filter_map(|it| match it.component(ComponentKind::Surface) {
        Some(ComponentData::Surface(surface)) => Some(surface),
        _ => None,
    });
    let paths = surfaces.flat_map(Surface::paths);
    paths.map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_material_gets_its_end_once() {
        for name in ["a/oak", "a/oak.ron", "a/oak.material", "a/oak.material.ron"] {
            assert_eq!(with_material_extension(name), "a/oak.material.ron");
        }
        assert_eq!(with_material_extension(""), "");
        assert_eq!(material_name("a/oak.material.ron"), "oak");
    }
}
