//! A document as it is being edited, on the screen.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::name::Name;
use bevy_ecs::world::World;
use glam::{Mat4, Vec3};
use quilha_assets::{Clip, Node, RgbaImage, Skin, load_clips, load_gltf, load_image};
use quilha_render::{self as render, Gpu, RenderError, Renderer, SpriteImageId};

use super::light_file::{compare_light, read_light, static_entities, uses_light};
use super::models::{Fingerprints, ModelFiles, fit, played_files, send};
use super::pick::{Hull, Ray, hit_model, hit_shape, shape_bounds};
use super::sprites::{
    IMAGE_BUDGET, ImageKey, Mask, Masks, SpriteImages, budget_problem, extract_sprites, gpu_bytes,
    pick_sprite, wanted_images,
};
use super::surfaces::{
    MATERIAL_BUDGET, ReadMaterial, SendError, make_material, read_material, wanted_materials,
};
use super::world::held;
use super::{
    Animation, Attach, ComponentData, Document, EntityRecord, Gestures, LightStatus, Locomotion,
    MaterialFile, Materials, Model, Models, SceneId, Shape, Sprite, Transform, extract, light_path,
    spawn,
};
use crate::EngineError;
use crate::animation::{Playing, Poser};
use crate::physics::{matrix_above, outline};

/// Follows a [`Document`] without playing it: nothing falls or walks, and clips
/// are at their start. Never changes the document.
///
/// Call [`sync`](Self::sync) and [`load`](Self::load) before drawing each
/// [`scene`](Self::scene), and [`reload_light`](Self::reload_light) at the
/// beginning and after a bake.
pub struct Preview {
    world: World,
    ids: HashMap<String, Entity>,
    /// The document as last seen.
    records: Vec<EntityRecord>,
    path: Option<PathBuf>,
    /// Times the world was made again, which gives its entities to others.
    rebuilds: u64,
    /// Entities that [`Self::show`] made different from their records.
    shown: HashSet<String>,

    models: Models,
    /// Without their images.
    files: ModelFiles,
    hulls: HashMap<String, Hull>,
    fingerprints: Fingerprints,
    errors: BTreeMap<String, String>,
    reading: Option<Reading>,
    clip_errors: BTreeMap<ClipKey, String>,
    reading_clips: Option<ReadingClips>,

    images: SpriteImages,
    /// What each of them takes on the GPU.
    image_bytes: HashMap<ImageKey, u64>,
    /// Those that did not fit: tried again when others are freed.
    over_budget: BTreeSet<ImageKey>,
    /// Of another folder, to be freed by the next [`Self::load`].
    left: Vec<SpriteImageId>,
    /// Of the images that are on the GPU.
    masks: Masks,
    image_errors: BTreeMap<ImageKey, String>,
    reading_image: Option<ReadingImage>,

    materials: Materials,
    /// Materials that [`Self::show_material`] made different from their files.
    edited: BTreeMap<String, Edited>,
    /// Those to read or make again.
    stale: BTreeSet<String>,
    /// Those that did not fit: tried again when others are freed.
    heavy_materials: BTreeSet<String>,
    /// Of another folder, to be freed by the next [`Self::load`].
    left_materials: Vec<Materials>,
    material_errors: BTreeMap<String, String>,
    reading_material: Option<ReadingMaterial>,

    /// The key of the light file, and what is in it.
    light: Option<(u64, render::LightHandle)>,
    /// Without a box, a scene does not use the light file it may have.
    uses_light: bool,
}

/// A model on its way from the disk, in another thread.
struct Reading {
    path: String,
    file: PathBuf,
    result: Receiver<Result<Read, String>>,
}

/// [`Model::path`], and [`Animation::file`] or a clip of a [`Locomotion`].
type ClipKey = (String, String);

/// Clips on their way, as a [`Reading`].
struct ReadingClips {
    key: ClipKey,
    file: PathBuf,
    result: Receiver<Result<Arc<[Clip]>, String>>,
}

/// An image on its way, as a [`Reading`].
struct ReadingImage {
    key: ImageKey,
    file: PathBuf,
    result: Receiver<Result<RgbaImage, String>>,
}

/// A material on its way, as a [`Reading`].
struct ReadingMaterial {
    path: String,
    file: PathBuf,
    result: Receiver<Result<ReadMaterial, String>>,
}

#[derive(Clone, PartialEq)]
struct Edited {
    material: MaterialFile,
    draft: bool,
}

struct Read {
    model: quilha_assets::Model,
    fingerprint: u64,
    hull: Hull,
}

impl Preview {
    /// Needs no GPU. Models and images appear with [`Self::load`].
    pub fn new(document: &Document) -> Self {
        let mut world = World::new();
        let ids = spawn(&mut world, document.entities());
        Self {
            world,
            ids,
            records: document.entities().to_vec(),
            path: document.path().map(Path::to_owned),
            rebuilds: 0,
            shown: HashSet::new(),
            models: Models::new(),
            files: ModelFiles::new(),
            hulls: HashMap::new(),
            fingerprints: Fingerprints::new(),
            errors: BTreeMap::new(),
            reading: None,
            clip_errors: BTreeMap::new(),
            reading_clips: None,
            images: SpriteImages::new(),
            image_bytes: HashMap::new(),
            over_budget: BTreeSet::new(),
            left: Vec::new(),
            masks: Masks::new(),
            image_errors: BTreeMap::new(),
            reading_image: None,
            materials: Materials::default(),
            edited: BTreeMap::new(),
            stale: BTreeSet::new(),
            heavy_materials: BTreeSet::new(),
            left_materials: Vec::new(),
            material_errors: BTreeMap::new(),
            reading_material: None,
            light: None,
            uses_light: uses_light(&static_entities(document)),
        }
    }

    /// Follows the document. Only what changed is touched, so it can be called in
    /// every frame.
    ///
    /// What is [shown](Self::show) stays until its entity changes in the document,
    /// or until entities are added, removed or moved to another parent. A document
    /// that is now at another path has another light: call
    /// [`Self::reload_light`].
    pub fn sync(&mut self, document: &Document) {
        if self.path.as_deref() != document.path() {
            self.change_path(document.path());
        }
        let entities = document.entities();
        let same_tree = entities.len() == self.records.len()
            && entities
                .iter()
                .zip(&self.records)
                .all(|(new, old)| new.id == old.id && new.parent == old.parent);
        let mut changed = !same_tree;
        if same_tree {
            for (index, new) in entities.iter().enumerate() {
                let old = &self.records[index];
                if new == old {
                    continue;
                }
                changed = true;
                if new.name != old.name
                    && let Some(&entity) = self.ids.get(&new.id)
                {
                    let name = Name::new(new.name.clone());
                    self.world.entity_mut(entity).insert(name);
                }
                self.records[index] = new.clone();
                self.shown.remove(&new.id);
                self.write(index);
            }
        } else {
            self.world = World::new();
            self.ids = spawn(&mut self.world, entities);
            self.records = entities.to_vec();
            self.shown.clear();
            self.rebuilds += 1;
        }
        if changed {
            self.uses_light = uses_light(&static_entities(document));
        }
    }

    fn change_path(&mut self, path: Option<&Path>) {
        // The paths of models start at the folder of the scene.
        if self.path.as_deref().and_then(Path::parent) != path.and_then(Path::parent) {
            self.models.clear();
            self.files.clear();
            self.hulls.clear();
            self.fingerprints.clear();
            self.errors.clear();
            self.reading = None;
            self.clip_errors.clear();
            self.reading_clips = None;
            self.leave_images();
            self.image_errors.clear();
            self.reading_image = None;
            self.left_materials
                .push(std::mem::take(&mut self.materials));
            self.edited.clear();
            self.stale.clear();
            self.heavy_materials.clear();
            self.material_errors.clear();
            self.reading_material = None;
        }
        self.path = path.map(Path::to_owned);
        self.light = None;
    }

    /// Forgets the images on the GPU, which the next [`Self::load`] frees.
    fn leave_images(&mut self) {
        let sheets = self.images.drain().flat_map(|(_, sheets)| sheets);
        self.left.extend(sheets.map(|(_, id)| id));
        self.image_bytes.clear();
        self.over_budget.clear();
        self.masks.clear();
    }

    /// Takes the place of `old`, of which [`Self::load`] frees what was on the
    /// GPU. Without it, the images of `old` stay in the renderer.
    pub fn replace(&mut self, mut old: Preview) {
        old.leave_images();
        self.left.append(&mut old.left);
        self.left_materials.append(&mut old.left_materials);
        self.left_materials.push(old.materials);
    }

    /// Frees the images that no sprite shows, so that trying columns, rows or
    /// files does not fill the GPU. One asked for again is read again.
    fn free_images(&mut self, wanted: &BTreeSet<ImageKey>, renderer: &mut Renderer) {
        for id in self.left.drain(..) {
            renderer.remove_sprite_image(id);
        }
        let used: Vec<ImageKey> = self.image_bytes.keys().cloned().collect();
        let mut freed = false;
        for key in used.iter().filter(|key| !wanted.contains(key)) {
            let (path, sheet) = key;
            if let Some(sheets) = self.images.get_mut(path) {
                if let Some(id) = sheets.remove(sheet) {
                    renderer.remove_sprite_image(id);
                }
                if sheets.is_empty() {
                    self.images.remove(path);
                    self.masks.remove(path);
                }
            }
            self.image_bytes.remove(key);
            freed = true;
        }
        if freed {
            for key in std::mem::take(&mut self.over_budget) {
                self.image_errors.remove(&key);
            }
        }
    }

    /// Gives an entity the components of its record. It is still the same entity,
    /// in the same place among the others.
    fn write(&mut self, index: usize) {
        let record = &self.records[index];
        let Some(&entity) = self.ids.get(&record.id) else {
            return;
        };
        let mut entity = self.world.entity_mut(entity);
        ComponentData::remove_all(&mut entity);
        for data in &record.components {
            data.clone().insert_into(&mut entity);
        }
        // Else the world would remember every removal.
        self.world.clear_trackers();
    }

    /// Shows a component that is not in the document yet, as during a drag. Does
    /// nothing if there is no such entity.
    pub fn show(&mut self, entity: &str, component: ComponentData) {
        let Some(&found) = self.ids.get(entity) else {
            return;
        };
        component.insert_into(&mut self.world.entity_mut(found));
        if !self.shown.contains(entity) {
            self.shown.insert(entity.to_owned());
        }
    }

    /// Undoes every [`Self::show`] of an entity.
    pub fn restore(&mut self, entity: &str) {
        if self.shown.remove(entity)
            && let Some(index) = self.records.iter().position(|record| record.id == entity)
        {
            self.write(index);
        }
    }

    /// Brings the models, clips, images and materials that are missing: reads one of each at
    /// a time in another thread and sends at most one of each to the GPU per call.
    /// Returns whether there is still something on its way.
    ///
    /// What fails is not drawn, or is drawn without its material, and
    /// [`Self::model_errors`], [`Self::clip_errors`], [`Self::image_errors`] and
    /// [`Self::material_errors`] tell why. Only a lost GPU
    /// is an error.
    pub fn load(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<bool, EngineError> {
        let models = self.load_models(gpu, renderer)?;
        let images = self.load_images(gpu, renderer)?;
        let clips = self.load_clips();
        let materials = self.load_materials(gpu, renderer)?;
        Ok(models || images || clips || materials)
    }

    fn load_materials(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<bool, EngineError> {
        let wanted = wanted_materials(&mut self.world);
        self.free_materials(&wanted, renderer);

        if let Some(reading) = &self.reading_material {
            let result = match reading.result.try_recv() {
                Err(TryRecvError::Empty) => return Ok(true),
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => Err(format!(
                    "{}: reading it stopped halfway. Try again, and if it repeats, make the \
                     material again",
                    reading.file.display()
                )),
            };
            if let Some(ReadingMaterial { path, file, .. }) = self.reading_material.take()
                // Nothing may have been waiting for it anymore.
                && wanted.contains(&path)
            {
                self.receive_material(path, &file, result, gpu, renderer)?;
            }
        }

        self.material_errors.retain(|path, _| wanted.contains(path));
        self.heavy_materials.retain(|path| wanted.contains(path));
        self.stale.retain(|path| wanted.contains(path));
        let (stale, ready, failed) = (&self.stale, &self.materials, &self.material_errors);
        let missing = wanted.into_iter().find(|path| {
            stale.contains(path) || (ready.get(path).is_none() && !failed.contains_key(path))
        });
        let Some(path) = missing else {
            return Ok(false);
        };
        self.stale.remove(&path);
        let folder = self.path.as_deref().and_then(Path::parent);
        let file = folder.unwrap_or(Path::new("")).join(&path);
        match read_shown(file.clone(), self.edited.get(&path).cloned()) {
            Ok(result) => self.reading_material = Some(ReadingMaterial { path, file, result }),
            Err(error) => {
                let error = format!(
                    "{}: could not start a thread to read it ({error}). Close other programs and \
                     try again",
                    file.display()
                );
                self.material_errors.insert(path, error);
            }
        }
        Ok(true)
    }

    /// Frees the materials that nothing uses, so that trying many does not fill the
    /// GPU.
    fn free_materials(&mut self, wanted: &BTreeSet<String>, renderer: &mut Renderer) {
        for mut left in self.left_materials.drain(..) {
            let paths: Vec<String> = left.paths().map(str::to_owned).collect();
            for path in paths {
                left.remove(&path, renderer);
            }
        }
        let unused = self
            .materials
            .paths()
            .filter(|path| !wanted.contains(*path));
        let unused: Vec<String> = unused.map(str::to_owned).collect();
        for path in &unused {
            self.materials.remove(path, renderer);
            self.fingerprints.remove(path);
        }
        if !unused.is_empty() {
            for path in std::mem::take(&mut self.heavy_materials) {
                self.material_errors.remove(&path);
                // One from before may be in its place.
                self.stale.insert(path);
            }
        }
    }

    fn receive_material(
        &mut self,
        path: String,
        file: &Path,
        read: Result<ReadMaterial, String>,
        gpu: &Gpu,
        renderer: &mut Renderer,
    ) -> Result<(), EngineError> {
        let read = match read {
            Ok(read) => read,
            Err(error) => {
                self.material_errors.insert(path, error);
                return Ok(());
            }
        };
        match self
            .materials
            .send(&path, &read, MATERIAL_BUDGET, gpu, renderer)
        {
            Ok(()) => {
                self.material_errors.remove(&path);
                self.heavy_materials.remove(&path);
                self.fingerprints.insert(path, read.fingerprint());
                self.finish_material(read.draft);
            }
            Err(SendError::Render(error @ RenderError::DeviceLost(_))) => return Err(error.into()),
            Err(error) => {
                if matches!(error, SendError::Budget(_)) {
                    self.heavy_materials.insert(path.clone());
                }
                let error = format!("{}: {error}", file.display());
                self.material_errors.insert(path, error);
            }
        }
        Ok(())
    }

    /// The picture so far has the material from before. While one is being changed,
    /// it is better to see it fade.
    fn finish_material(&mut self, draft: bool) {
        if !draft {
            self.rebuilds += 1;
        }
    }

    /// Shows a material that may not be in its file yet, by the path that the
    /// `Surface` components have. A `draft` has less detail and comes sooner. Its
    /// textures come with [`Self::load`]; the values that are not of textures are
    /// changed right away. What is shown stays until [`Self::reload_material`].
    pub fn show_material(
        &mut self,
        path: &str,
        material: &MaterialFile,
        draft: bool,
        gpu: &Gpu,
        renderer: &mut Renderer,
    ) -> Result<(), EngineError> {
        let edited = Edited {
            material: material.clone(),
            draft,
        };
        if self.edited.get(path) == Some(&edited) {
            return Ok(());
        }
        self.edited.insert(path.to_owned(), edited);
        // What is on its way is of before.
        let is_reading = |reading: &ReadingMaterial| reading.path == path;
        let waiting = self.reading_material.as_ref().is_some_and(is_reading);
        // One that has to be read again has other images, even by the same names.
        let same_textures = if waiting || self.stale.contains(path) {
            None
        } else {
            self.materials
                .retouch(path, material, draft, gpu, renderer)?
        };
        if let Some(fingerprint) = same_textures {
            self.stale.remove(path);
            self.material_errors.remove(path);
            self.fingerprints.insert(path.to_owned(), fingerprint);
            self.finish_material(draft);
        } else {
            self.stale.insert(path.to_owned());
        }
        Ok(())
    }

    /// Takes a material from its file again with the next [`Self::load`], without what
    /// [`Self::show_material`] showed.
    pub fn reload_material(&mut self, path: &str) {
        self.edited.remove(path);
        self.stale.insert(path.to_owned());
    }

    /// Why each material that failed is not used, by the path in [`Surface`].
    pub fn material_errors(&self) -> &BTreeMap<String, String> {
        &self.material_errors
    }

    /// The names of the materials of the model of an entity, in the order of the
    /// file: what [`Surface::parts`] can name. Empty until the model is loaded.
    pub fn part_names(&self, entity: &str) -> Vec<String> {
        let model = self.get::<Model>(entity);
        let model = model.and_then(|model| self.files.get(&model.path));
        model.map_or_else(Vec::new, |model| model.material_names())
    }

    /// Gives the models on the GPU the clips of other files.
    fn load_clips(&mut self) -> bool {
        if let Some(reading) = &self.reading_clips {
            let result = match reading.result.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => Err(format!(
                    "{}: reading it stopped halfway. Try again, and if it repeats, import the \
                     animation again",
                    reading.file.display()
                )),
            };
            if let Some(ReadingClips { key, .. }) = self.reading_clips.take() {
                let rig = self.models.get_mut(&key.0).and_then(|m| m.rig.as_mut());
                match (result, rig) {
                    (Ok(clips), Some(rig)) => rig.add(&key.1, clips),
                    (Err(error), _) => {
                        self.clip_errors.insert(key, error);
                    }
                    (Ok(_), None) => {}
                }
            }
        }

        let mut query = self.world.query::<(
            &Model,
            Option<&Animation>,
            Option<&Locomotion>,
            Option<&Gestures>,
        )>();
        let wanted: BTreeSet<(&str, &str)> = query
            .iter(&self.world)
            .flat_map(|(model, animation, locomotion, gestures)| {
                let files = played_files(animation, locomotion, gestures).into_iter();
                files.map(move |file| (model.path.as_str(), file))
            })
            .collect();
        // What nothing uses anymore is not wrong.
        self.clip_errors
            .retain(|(path, file), _| wanted.contains(&(path, file)));
        let missing = wanted.into_iter().find_map(|(path, file)| {
            // One that bends nothing has no use for them.
            let rig = self.models.get(path)?.rig.as_ref()?;
            let key = (path.to_owned(), file.to_owned());
            let missing = !rig.has(file) && !self.clip_errors.contains_key(&key);
            missing.then(|| (key, rig.nodes.clone(), rig.skins.clone()))
        });
        let Some((key, nodes, skins)) = missing else {
            return false;
        };
        let folder = self.path.as_deref().and_then(Path::parent);
        let folder = folder.unwrap_or(Path::new(""));
        let (path, file) = (folder.join(&key.0), folder.join(&key.1));
        match read_moves(file.clone(), path, nodes, skins) {
            Ok(result) => self.reading_clips = Some(ReadingClips { key, file, result }),
            Err(error) => {
                let error = format!(
                    "{}: could not start a thread to read it ({error}). Close other programs and \
                     try again",
                    file.display()
                );
                self.clip_errors.insert(key, error);
            }
        }
        true
    }

    fn load_images(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<bool, EngineError> {
        let wanted = wanted_images(&mut self.world);
        self.free_images(&wanted, renderer);

        if let Some(reading) = &self.reading_image {
            let result = match reading.result.try_recv() {
                Err(TryRecvError::Empty) => return Ok(true),
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => Err(format!(
                    "{}: reading it stopped halfway. Try again, and if it repeats, save the image \
                     again",
                    reading.file.display()
                )),
            };
            if let Some(ReadingImage { key, file, .. }) = self.reading_image.take() {
                // Nothing may have been waiting for it anymore.
                if wanted.contains(&key) {
                    self.receive_image(key, &file, result, gpu, renderer)?;
                }
            }
        }

        // What nothing uses anymore is not wrong.
        self.image_errors.retain(|key, _| wanted.contains(key));
        self.over_budget.retain(|key| wanted.contains(key));
        let missing = wanted.into_iter().find(|key| {
            !self.image_bytes.contains_key(key) && !self.image_errors.contains_key(key)
        });
        let Some(key) = missing else {
            return Ok(false);
        };
        let folder = self.path.as_deref().and_then(Path::parent);
        let file = folder.unwrap_or(Path::new("")).join(&key.0);
        match read_image(file.clone()) {
            Ok(result) => self.reading_image = Some(ReadingImage { key, file, result }),
            Err(error) => {
                let error = format!(
                    "{}: could not start a thread to read it ({error}). Close other programs and \
                     try again",
                    file.display()
                );
                self.image_errors.insert(key, error);
            }
        }
        Ok(true)
    }

    fn receive_image(
        &mut self,
        key: ImageKey,
        file: &Path,
        read: Result<RgbaImage, String>,
        gpu: &Gpu,
        renderer: &mut Renderer,
    ) -> Result<(), EngineError> {
        let image = match read {
            Ok(image) => image,
            Err(error) => {
                self.image_errors.insert(key, error);
                return Ok(());
            }
        };
        let bytes = gpu_bytes(image.width(), image.height());
        let total = self.image_bytes.values().sum::<u64>() + bytes;
        if let Some(problem) = budget_problem(total, IMAGE_BUDGET) {
            let error = format!("{}: {problem}", file.display());
            self.over_budget.insert(key.clone());
            self.image_errors.insert(key, error);
            return Ok(());
        }
        match renderer.add_sprite_image(gpu, &image, key.1) {
            Ok(id) => {
                self.masks.insert(key.0.clone(), Mask::of(&image));
                self.image_bytes.insert(key.clone(), bytes);
                self.images.entry(key.0).or_default().insert(key.1, id);
            }
            Err(error @ RenderError::DeviceLost(_)) => return Err(error.into()),
            Err(error) => {
                let error = format!("{}: {error}", file.display());
                self.image_errors.insert(key, error);
            }
        }
        Ok(())
    }

    fn load_models(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<bool, EngineError> {
        if let Some(reading) = &self.reading {
            let result = match reading.result.try_recv() {
                Err(TryRecvError::Empty) => return Ok(true),
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => Err(format!(
                    "{}: reading it stopped halfway. Try again, and if it repeats, export the \
                     model again",
                    reading.file.display()
                )),
            };
            if let Some(Reading { path, file, .. }) = self.reading.take() {
                match result {
                    Ok(read) => self.receive(path, &file, read, gpu, renderer)?,
                    Err(error) => {
                        self.errors.insert(path, error);
                    }
                }
            }
        }

        let mut query = self.world.query::<&Model>();
        let wanted: BTreeSet<&str> = query.iter(&self.world).map(|m| m.path.as_str()).collect();
        // What nothing uses anymore is not wrong.
        self.errors.retain(|path, _| wanted.contains(path.as_str()));
        let missing = wanted
            .into_iter()
            .find(|&path| !self.models.contains_key(path) && !self.errors.contains_key(path));
        let Some(path) = missing.map(str::to_owned) else {
            return Ok(false);
        };
        let folder = self.path.as_deref().and_then(Path::parent);
        let file = folder.unwrap_or(Path::new("")).join(&path);
        match read(file.clone()) {
            Ok(result) => self.reading = Some(Reading { path, file, result }),
            Err(error) => {
                let error = format!(
                    "{}: could not start a thread to read it ({error}). Close other programs and \
                     try again",
                    file.display()
                );
                self.errors.insert(path, error);
            }
        }
        Ok(true)
    }

    fn receive(
        &mut self,
        path: String,
        file: &Path,
        read: Read,
        gpu: &Gpu,
        renderer: &mut Renderer,
    ) -> Result<(), EngineError> {
        let Read {
            mut model,
            fingerprint,
            hull,
        } = read;
        match send(&mut model, file, gpu, renderer) {
            Ok(sent) => {
                self.models.insert(path.clone(), sent);
                self.files.insert(path.clone(), model);
                self.hulls.insert(path.clone(), hull);
                self.fingerprints.insert(path, fingerprint);
            }
            Err(
                error @ EngineError::Model {
                    source: RenderError::DeviceLost(_),
                    ..
                },
            ) => return Err(error),
            Err(error) => {
                self.errors.insert(path, error.to_string());
            }
        }
        Ok(())
    }

    /// Why each model that failed is not drawn, by [`Model::path`].
    pub fn model_errors(&self) -> &BTreeMap<String, String> {
        &self.errors
    }

    /// Why the clips that failed do not play, by [`Model::path`] and
    /// [`Animation::file`].
    pub fn clip_errors(&self) -> &BTreeMap<(String, String), String> {
        &self.clip_errors
    }

    /// Lets [`Self::load`] try again the models, clips, images and materials that
    /// failed.
    pub fn retry_models(&mut self) {
        self.errors.clear();
        self.clip_errors.clear();
        self.image_errors.clear();
        self.over_budget.clear();
        // One from before may be in the place of what failed.
        let failed = std::mem::take(&mut self.material_errors);
        self.stale.extend(failed.into_keys());
        self.heavy_materials.clear();
    }

    /// Why each image that failed is not drawn, by [`Sprite::image`].
    pub fn image_errors(&self) -> BTreeMap<&str, &str> {
        let errors = self.image_errors.iter();
        errors
            .map(|((path, _), error)| (path.as_str(), error.as_str()))
            .collect()
    }

    /// Reads the light file next to the scene again. If it cannot be used, the sky
    /// lights the scene.
    pub fn reload_light(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<(), EngineError> {
        self.light = None;
        let Some(scene) = &self.path else {
            return Ok(());
        };
        if let Some(file) = read_light(&light_path(scene))? {
            self.light = Some((file.key, renderer.add_light(gpu, &file.light)?));
        }
        Ok(())
    }

    /// How the light file read by [`Self::reload_light`] stands. While a model or a
    /// material it depends on is missing, it is [`LightStatus::Unknown`]. Reads no file.
    pub fn light_status(&self, document: &Document) -> LightStatus {
        let baked = self.light.map(|(key, _)| key);
        compare_light(document, baked, &self.fingerprints)
    }

    /// The clips that the `Animation` of an entity can name: those of its file or,
    /// without a file, of its model. Empty until they are loaded.
    pub fn clip_names(&self, entity: &str) -> Vec<String> {
        let model = self.get::<Model>(entity);
        let model = model.and_then(|model| self.models.get(&model.path));
        let rig = model.and_then(|model| model.rig.as_ref());
        let animation = self.get::<Animation>(entity);
        let file = animation.map_or("", |animation| animation.file.as_str());
        rig.map_or_else(Vec::new, |rig| rig.names(file))
    }

    /// Whether the model of an entity has a skeleton, for clips to move. `None`
    /// without a model, or while it is not loaded.
    pub fn has_skeleton(&self, entity: &str) -> Option<bool> {
        let model = self.models.get(&self.get::<Model>(entity)?.path)?;
        // One that could not be read has no parts.
        (!model.parts.is_empty()).then_some(model.rig.is_some())
    }

    /// Shows the clip of the `Animation` of an entity at a time, in seconds, until
    /// the entity changes.
    pub fn hold_clip(&mut self, entity: &str, time: f32) {
        if let Some(&entity) = self.ids.get(entity)
            && let Some(animation) = self.world.get::<Animation>(entity)
        {
            let playing = Playing::at(animation, time);
            self.world.entity_mut(entity).insert(playing);
        }
    }

    /// The bones that something held to the model of an entity can name, the human
    /// ones first. Empty until it is loaded, or if it has no skeleton.
    pub fn bone_names(&self, entity: &str) -> Vec<String> {
        let model = self.get::<Model>(entity);
        let model = model.and_then(|model| self.models.get(&model.path));
        let rig = model.and_then(|model| model.rig.as_ref());
        rig.map_or_else(Vec::new, |rig| rig.bone_names())
    }

    /// What to draw now, through the camera of the scene or through `camera`,
    /// which takes the exposure and the bloom of the one of the scene.
    pub fn scene(&mut self, camera: Option<render::Camera>) -> render::Scene {
        let mut scene = extract(&mut self.world, &self.models, &self.materials, 1.0);
        scene.sprites = extract_sprites(&mut self.world, &self.images, 1.0);
        if let Some(camera) = camera {
            scene.camera = render::Camera {
                exposure: scene.camera.exposure,
                ..camera
            };
        }
        // Things may have the keys that others had in the last picture.
        scene.camera.shot ^= self.rebuilds.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let light = self.light.filter(|_| self.uses_light);
        scene.light = light.map(|(_, handle)| handle);
        scene
    }

    /// From the entity to the world.
    pub fn matrix(&self, entity: &str) -> Option<Mat4> {
        self.ids.get(entity).map(|&entity| self.place(entity))
    }

    /// What the `Transform` of an entity starts from: its parent, or the bone of
    /// it that an `Attach` holds the entity to.
    pub fn above(&self, entity: &str) -> Option<Mat4> {
        self.ids.get(entity).map(|&entity| self.base(entity))
    }

    fn base(&self, entity: Entity) -> Mat4 {
        let parent = |entity| self.world.get::<ChildOf>(entity).map(ChildOf::parent);
        let mut next = Some(entity);
        // Working out a pose takes longer than all the rest, so only if needed.
        while let Some(at) = next {
            if self.world.get::<Attach>(at).is_some() {
                let above = parent(entity).map_or(Mat4::IDENTITY, |above| self.place(above));
                let mut poser = Poser::default();
                return held(&self.world, &self.models, &mut poser, entity, above, 1.0);
            }
            next = parent(at);
        }
        matrix_above(&self.world, entity)
    }

    fn place(&self, entity: Entity) -> Mat4 {
        let above = self.base(entity);
        let local = self.world.get::<Transform>(entity);
        local.map_or(above, |local| above * local.matrix())
    }

    /// Smallest and largest corner, before [`Self::matrix`], of the shape, of the
    /// model and of the sprite of an entity. `None` if it has none of them, or
    /// only a model that is not loaded.
    pub fn bounds(&self, entity: &str) -> Option<(Vec3, Vec3)> {
        let shape = self.get::<Shape>(entity).copied().map(shape_bounds);
        let hull = self
            .get::<Model>(entity)
            .and_then(|model| self.hulls.get(&model.path));
        let model = hull.and_then(|hull| hull.bounds);
        let sprite = self.get::<Sprite>(entity).map(|sprite| {
            let half = Vec3::new(sprite.width, sprite.height, 0.0) * 0.5;
            (-half, half)
        });
        shape
            .into_iter()
            .chain(model)
            .chain(sprite)
            .reduce(|(low, high), (l, h)| (low.min(l), high.max(h)))
    }

    /// The id of the first entity that a ray hits, and how many meters away. At
    /// the same distance, the last one in the document.
    ///
    /// Sprites are drawn over everything else, so one that is hit wins, and among
    /// them the one on top. A click goes through their transparent pixels, and
    /// through one whose image is not loaded.
    pub fn pick(&self, ray: Ray) -> Option<(String, f32)> {
        if !self.masks.is_empty()
            && let Some((entity, distance)) =
                pick_sprite(&self.world, self.hierarchy(), &self.masks, &ray)
            && let Some(id) = self.world.get::<SceneId>(entity)
        {
            return Some((id.0.clone(), distance));
        }
        let mut nearest: Option<(&str, f64)> = None;
        for record in &self.records {
            let Some(&entity) = self.ids.get(&record.id) else {
                continue;
            };
            let shape = self.world.get::<Shape>(entity).copied();
            let model = self.world.get::<Model>(entity).and_then(|model| {
                let hull = self.hulls.get(&model.path)?;
                Some((self.files.get(&model.path)?, hull))
            });
            if shape.is_none() && model.is_none() {
                continue;
            }
            let matrix = self.place(entity);
            let shape = shape.and_then(|shape| hit_shape(&ray, matrix, shape));
            let model = model.and_then(|(model, hull)| hit_model(&ray, matrix, model, hull));
            for distance in shape.into_iter().chain(model) {
                if nearest.is_none_or(|(_, nearest)| distance <= nearest) {
                    nearest = Some((&record.id, distance));
                }
            }
        }
        nearest.map(|(id, distance)| (id.to_owned(), distance as f32))
    }

    /// The entities with their matrices, parents before children and siblings in
    /// the order of the document: the order of the drawing.
    fn hierarchy(&self) -> Vec<(Entity, Mat4)> {
        let mut children: HashMap<Option<&str>, Vec<&str>> = HashMap::new();
        for record in &self.records {
            let parent = record.parent.as_deref();
            children.entry(parent).or_default().push(&record.id);
        }
        let mut stack = children.get(&None).cloned().unwrap_or_default();
        stack.reverse();
        let mut placed = Vec::with_capacity(self.records.len());
        while let Some(id) = stack.pop() {
            if let Some(&entity) = self.ids.get(id) {
                placed.push((entity, self.place(entity)));
            }
            if let Some(below) = children.get(&Some(id)) {
                stack.extend(below.iter().rev().copied());
            }
        }
        placed
    }

    /// Lines in the world around what physics makes of an entity. A
    /// `MeshCollider` needs its model loaded, and one with more than 4000 edges
    /// only shows its box.
    pub fn collider_lines(&self, entity: &str) -> Vec<[Vec3; 2]> {
        self.ids.get(entity).map_or_else(Vec::new, |&entity| {
            outline(&self.world, entity, self.place(entity), &self.files)
        })
    }

    fn get<C: bevy_ecs::component::Component>(&self, entity: &str) -> Option<&C> {
        self.world.get::<C>(*self.ids.get(entity)?)
    }
}

/// Reads an image in another thread.
fn read_image(file: PathBuf) -> std::io::Result<Receiver<Result<RgbaImage, String>>> {
    let (sender, receiver) = channel();
    let work = move || {
        // Nobody waits for it once the preview is gone.
        let _ = sender.send(load_image(&file).map_err(|error| error.to_string()));
    };
    thread::Builder::new()
        .name("image reader".to_owned())
        .spawn(work)?;
    Ok(receiver)
}

/// Reads a material in another thread, or makes the one that is shown instead.
fn read_shown(
    file: PathBuf,
    shown: Option<Edited>,
) -> std::io::Result<Receiver<Result<ReadMaterial, String>>> {
    let (sender, receiver) = channel();
    let work = move || {
        let read = match shown {
            Some(Edited { material, draft }) => make_material(material, &file, draft),
            None => read_material(&file),
        };
        // Nobody waits for it once the preview is gone.
        let _ = sender.send(read.map_err(|error| error.to_string()));
    };
    thread::Builder::new()
        .name("material reader".to_owned())
        .spawn(work)?;
    Ok(receiver)
}

/// Reads the clips of `file` in another thread, for the model in `path`.
fn read_moves(
    file: PathBuf,
    path: PathBuf,
    nodes: Vec<Node>,
    skins: Vec<Skin>,
) -> std::io::Result<Receiver<Result<Arc<[Clip]>, String>>> {
    let (sender, receiver) = channel();
    let work = move || {
        let clips = load_clips(&file)
            .map_err(EngineError::from)
            .and_then(|set| fit(&set, &file, &nodes, &skins, &path));
        // Nobody waits for it once the preview is gone.
        let _ = sender.send(clips.map_err(|error| error.to_string()));
    };
    thread::Builder::new()
        .name("clip reader".to_owned())
        .spawn(work)?;
    Ok(receiver)
}

/// Reads a model in another thread, along with all that takes long to work out.
fn read(file: PathBuf) -> std::io::Result<Receiver<Result<Read, String>>> {
    let (sender, receiver) = channel();
    let work = move || {
        let read = load_gltf(&file).map(|model| Read {
            fingerprint: model.fingerprint(),
            hull: Hull::of(&model),
            model,
        });
        // Nobody waits for it once the preview is gone.
        let _ = sender.send(read.map_err(|error| error.to_string()));
    };
    thread::Builder::new()
        .name("model reader".to_owned())
        .spawn(work)?;
    Ok(receiver)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bevy_ecs::hierarchy::ChildOf;
    use quilha_render::{OffscreenTarget, View};

    use super::*;
    use crate::animation::tests::{Folder, figure, gpu};
    use crate::scene::surfaces::tests::write;
    use crate::scene::{
        Camera, Command, ComponentKind, LightFile, Material, SceneApp, SceneId, light_key,
    };
    use crate::scene::{Images, RecipeKind, Texture};
    use crate::{CaptureOptions, capture};

    fn document(entities: &str) -> Document {
        let text = format!("(version: 1, entities: [{entities}])");
        Document::from_ron(&text, "test.ron".as_ref()).unwrap()
    }

    fn set(document: &mut Document, entity: &str, component: ComponentData) {
        let entity = entity.to_owned();
        let command = Command::SetComponent { entity, component };
        document.apply(command).unwrap();
    }

    fn at(x: f32) -> ComponentData {
        ComponentData::Transform(Transform {
            position: [x, 0.0, 0.0],
            ..Default::default()
        })
    }

    /// Loads all there is, one model per call at most.
    fn finish(preview: &mut Preview, gpu: &Gpu, renderer: &mut Renderer) {
        let start = Instant::now();
        loop {
            let before = preview.models.len();
            let more = preview.load(gpu, renderer).unwrap();
            assert!(preview.models.len() <= before + 1);
            if !more {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(120), "never ends");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn renderer(gpu: &Gpu) -> Renderer {
        Renderer::new(gpu, OffscreenTarget::FORMAT)
    }

    fn down(x: f32) -> Ray {
        Ray {
            origin: Vec3::new(x, 10.0, 0.0),
            direction: Vec3::NEG_Y,
        }
    }

    #[test]
    fn the_camera_of_the_scene_gives_the_picture_of_capture() {
        let Some(gpu) = gpu() else {
            return;
        };
        let scenes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/model/scenes");
        let mut document = Document::open(scenes.join("room.ron")).unwrap();
        let size = (320, 180);
        let expected = capture(
            &mut SceneApp::from_document("Test", &document),
            CaptureOptions {
                size,
                ..Default::default()
            },
        )
        .unwrap();

        let mut renderer = renderer(&gpu);
        let target = OffscreenTarget::new(&gpu, size.0, size.1).unwrap();
        let mut preview = Preview::new(&document);
        preview.reload_light(&gpu, &mut renderer).unwrap();
        assert_eq!(preview.light_status(&document), LightStatus::Unknown);
        finish(&mut preview, &gpu, &mut renderer);
        assert!(preview.model_errors().is_empty());
        assert_eq!(preview.light_status(&document), LightStatus::Current);
        let mut draw = |preview: &mut Preview| {
            let scene = preview.scene(None);
            target
                .capture(&gpu, &mut renderer, View::Scene(&scene))
                .unwrap()
        };
        assert!(draw(&mut preview) == expected, "another picture");

        // Going away and back, both by parts and by making the world again.
        let first = document.entities()[0].id.clone();
        let model = document
            .entities()
            .iter()
            .find(|entity| entity.component(ComponentKind::Model).is_some());
        let model = model.unwrap().id.clone();
        set(&mut document, &model, at(1.0));
        preview.sync(&document);
        assert!(draw(&mut preview) != expected, "the change does not show");
        assert_eq!(preview.light_status(&document), LightStatus::Outdated);
        document.apply(Command::Undo).unwrap();
        preview.sync(&document);
        assert!(draw(&mut preview) == expected, "another picture after undo");
        document.apply(Command::Delete { entity: first }).unwrap();
        preview.sync(&document);
        document.apply(Command::Undo).unwrap();
        preview.sync(&document);
        assert!(draw(&mut preview) == expected, "another picture, rebuilt");
    }

    #[test]
    fn a_changed_component_keeps_the_entity_and_its_place() {
        let mut document = document(
            r#"(id: "group", name: "Group"),
            (id: "first", name: "First", parent: "group", components: [Shape(Cube)]),
            (id: "second", name: "Second", parent: "group",
                components: [Shape(Sphere), Material()]),
            (id: "third", name: "Third", parent: "group", components: [Shape(Plane)]),"#,
        );
        let mut preview = Preview::new(&document);
        let ids = preview.ids.clone();
        let keys = |preview: &mut Preview| -> Vec<(u64, render::Shape)> {
            let scene = preview.scene(None);
            let objects = scene.objects.iter();
            objects.map(|object| (object.key, object.shape)).collect()
        };
        let before = keys(&mut preview);

        set(&mut document, "first", at(3.0));
        let material = Material {
            roughness: 0.25,
            ..Default::default()
        };
        set(&mut document, "first", ComponentData::Material(material));
        let command = Command::RemoveComponent {
            entity: "second".to_owned(),
            component: ComponentKind::Material,
        };
        document.apply(command).unwrap();
        let (entity, name) = ("third".to_owned(), "Floor".to_owned());
        document.apply(Command::Rename { entity, name }).unwrap();
        preview.sync(&document);

        assert_eq!(preview.ids, ids);
        assert_eq!(preview.rebuilds, 0);
        assert_eq!(keys(&mut preview), before);
        let objects = preview.scene(None).objects;
        assert_eq!(objects[0].transform.w_axis.x, 3.0);
        assert_eq!(objects[0].material.roughness, 0.25);
        assert!(preview.get::<Material>("second").is_none());
        for (id, name) in [("first", "First"), ("second", "Second"), ("third", "Floor")] {
            assert_eq!(preview.get::<SceneId>(id).unwrap().0, id);
            assert_eq!(preview.get::<Name>(id).unwrap().as_str(), name);
            let above = preview.get::<ChildOf>(id).unwrap().parent();
            assert_eq!(above, ids["group"]);
        }
        // What its shape asked for is gone with it.
        set(&mut document, "second", at(5.0));
        preview.sync(&document);
        let command = Command::RemoveComponent {
            entity: "second".to_owned(),
            component: ComponentKind::Transform,
        };
        document.apply(command).unwrap();
        preview.sync(&document);
        assert_eq!(preview.matrix("second"), Some(Mat4::IDENTITY));
    }

    #[test]
    fn another_tree_is_followed_and_starts_another_shot() {
        let mut document = document(
            r#"(id: "camera", components: [Camera()]),
            (id: "a", components: [Shape(Cube)]), (id: "b", components: [Shape(Sphere)]),"#,
        );
        let mut preview = Preview::new(&document);
        let shot = preview.scene(None).camera.shot;
        preview.sync(&document);
        assert_eq!(preview.scene(None).camera.shot, shot);
        let entity = "a".to_owned();
        document.apply(Command::Delete { entity }).unwrap();
        preview.sync(&document);
        assert_eq!(preview.matrix("a"), None);
        let scene = preview.scene(None);
        assert_eq!(scene.objects.len(), 1);
        assert_eq!(scene.objects[0].shape, render::Shape::Sphere);
        assert_ne!(scene.camera.shot, shot);
        // The camera of an editor goes through the same change.
        let editor = render::Camera::default();
        assert_ne!(preview.scene(Some(editor)).camera.shot, editor.shot);
    }

    #[test]
    fn what_is_shown_is_not_in_the_document_and_can_be_undone() {
        let mut document = document(
            r#"(id: "box", components: [Shape(Cube)]), (id: "other", components: [Shape(Cube)]),"#,
        );
        let mut preview = Preview::new(&document);
        let x = |preview: &Preview| preview.matrix("box").unwrap().w_axis.x;
        preview.show("box", at(2.0));
        preview.show("box", ComponentData::Material(Material::default()));
        preview.show("nothing", at(2.0));
        // As in every frame of a drag, with someone else editing.
        preview.sync(&document);
        set(&mut document, "other", at(7.0));
        preview.sync(&document);
        assert_eq!(x(&preview), 2.0);
        assert_eq!(preview.scene(None).objects[0].transform.w_axis.x, 2.0);
        preview.restore("box");
        assert_eq!(x(&preview), 0.0);
        assert!(preview.get::<Material>("box").is_none());

        preview.show("box", at(2.0));
        set(&mut document, "box", at(3.0));
        preview.sync(&document);
        assert_eq!(x(&preview), 3.0);
        preview.restore("box");
        assert_eq!(x(&preview), 3.0);
    }

    #[test]
    fn an_editor_looks_through_its_own_camera() {
        let document = document(
            r#"(id: "camera", components: [Camera(exposure: 2.0, bloom: 0.5, fov_y: 30.0)]),"#,
        );
        let mut preview = Preview::new(&document);
        let editor = render::Camera {
            position: Vec3::new(1.0, 2.0, 3.0),
            yaw: 0.5,
            shot: 9,
            ..Default::default()
        };
        let scene = preview.scene(Some(editor));
        assert_eq!(scene.camera.position, editor.position);
        assert_eq!((scene.camera.yaw, scene.camera.shot), (0.5, 9));
        assert_eq!(scene.camera.fov_y, editor.fov_y);
        assert_eq!((scene.camera.exposure, scene.effects.bloom), (2.0, 0.5));
        assert_eq!(preview.ids.len(), 1);
        let mut cameras = preview.world.query::<&Camera>();
        assert_eq!(cameras.iter(&preview.world).count(), 1);
    }

    #[test]
    fn a_model_added_later_appears_and_nothing_is_sent_again() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut renderer = renderer(&gpu);
        let folder = Folder::new("preview-models");
        let mut document = folder.scene(r#"(id: "a"), (id: "b"),"#);
        let mut preview = Preview::new(&document);
        assert!(!preview.load(&gpu, &mut renderer).unwrap());
        let model = |path: &str| {
            let path = path.to_owned();
            ComponentData::Model(Model { path })
        };

        set(&mut document, "a", model("figure.glb"));
        preview.sync(&document);
        assert!(preview.bounds("a").is_none());
        assert!(preview.clip_names("a").is_empty());
        finish(&mut preview, &gpu, &mut renderer);
        assert_eq!(preview.clip_names("a"), ["stand", "bend"]);
        assert!(preview.bounds("a").is_some());
        let meshes = |preview: &mut Preview| -> Vec<_> {
            let meshes = preview.scene(None).meshes;
            meshes.iter().map(|part| (part.mesh, part.key)).collect()
        };
        let first = meshes(&mut preview);
        assert_eq!(first.len(), 4);

        set(&mut document, "a", at(1.0));
        preview.sync(&document);
        assert!(!preview.load(&gpu, &mut renderer).unwrap());
        assert_eq!(meshes(&mut preview), first);
        // Not even when the world is made again.
        let entity = "b".to_owned();
        document.apply(Command::Delete { entity }).unwrap();
        preview.sync(&document);
        assert!(!preview.load(&gpu, &mut renderer).unwrap());
        assert_eq!(meshes(&mut preview), first);
    }

    #[test]
    fn clips_of_another_file_come_and_say_what_is_wrong() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut renderer = renderer(&gpu);
        let folder = Folder::new("preview-moves");
        folder.write_moves("nod");
        let mut document = folder.scene(
            r#"(id: "a", components: [Model(path: "figure.glb"), Animation(file: "moves.clip")]),"#,
        );
        let mut preview = Preview::new(&document);
        finish(&mut preview, &gpu, &mut renderer);
        assert_eq!(preview.clip_names("a"), ["nod"]);
        assert!(preview.clip_errors().is_empty());
        let file = |file: &str| {
            ComponentData::Animation(Animation {
                file: file.to_owned(),
                ..Default::default()
            })
        };
        set(&mut document, "a", file("none.clip"));
        preview.sync(&document);
        finish(&mut preview, &gpu, &mut renderer);
        assert!(preview.clip_names("a").is_empty());
        let errors: Vec<_> = preview.clip_errors().values().collect();
        assert!(errors.len() == 1 && errors[0].contains("none.clip"));
        set(&mut document, "a", file(""));
        preview.sync(&document);
        finish(&mut preview, &gpu, &mut renderer);
        assert_eq!(preview.clip_names("a"), ["stand", "bend"]);
        assert!(preview.clip_errors().is_empty());
    }

    #[test]
    fn a_model_that_fails_leaves_the_others_and_can_be_tried_again() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut renderer = renderer(&gpu);
        let folder = Folder::new("preview-errors");
        std::fs::write(folder.0.join("broken.glb"), "not a model").unwrap();
        let mut document = folder.scene(
            r#"(id: "bad", components: [Model(path: "broken.glb")]),
            (id: "good", components: [Model(path: "figure.glb")]),
            (id: "late", components: [Model(path: "later.glb")]),"#,
        );
        let mut preview = Preview::new(&document);
        finish(&mut preview, &gpu, &mut renderer);
        assert_eq!(preview.scene(None).meshes.len(), 4);
        let errors: Vec<&String> = preview.model_errors().keys().collect();
        assert_eq!(errors, ["broken.glb", "later.glb"]);
        assert!(preview.model_errors()["later.glb"].contains("later.glb"));

        std::fs::write(folder.0.join("later.glb"), figure(Some(0.0))).unwrap();
        // Not by itself.
        assert!(!preview.load(&gpu, &mut renderer).unwrap());
        preview.retry_models();
        finish(&mut preview, &gpu, &mut renderer);
        assert_eq!(preview.scene(None).meshes.len(), 8);
        let errors: Vec<&String> = preview.model_errors().keys().collect();
        assert_eq!(errors, ["broken.glb"]);

        let entity = "bad".to_owned();
        document.apply(Command::Delete { entity }).unwrap();
        preview.sync(&document);
        assert!(!preview.load(&gpu, &mut renderer).unwrap());
        assert!(preview.model_errors().is_empty());
    }

    #[test]
    fn the_light_is_compared_once_its_models_are_there() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut renderer = renderer(&gpu);
        let folder = Folder::new("preview-light");
        let mut document = folder.scene(
            r#"(id: "room", components: [LightVolume()]),
            (id: "statue", components: [Model(path: "figure.glb")]),"#,
        );
        let scene = document.path().unwrap().to_owned();
        let mut preview = Preview::new(&document);
        preview.reload_light(&gpu, &mut renderer).unwrap();
        assert_eq!(preview.light_status(&document), LightStatus::Missing);

        let model = load_gltf(&folder.0.join("figure.glb")).unwrap();
        let models = HashMap::from([("figure.glb".to_owned(), model.fingerprint())]);
        let file = LightFile {
            key: light_key(&document, &models),
            light: Default::default(),
        };
        std::fs::write(light_path(&scene), file.to_bytes()).unwrap();
        preview.reload_light(&gpu, &mut renderer).unwrap();
        assert_eq!(preview.light_status(&document), LightStatus::Unknown);
        assert!(preview.scene(None).light.is_some());
        finish(&mut preview, &gpu, &mut renderer);
        assert_eq!(preview.light_status(&document), LightStatus::Current);
        // What moves has no part in it, even if its model is not there.
        let command = Command::Create {
            id: None,
            name: "Crate".to_owned(),
            parent: None,
            components: vec![
                ComponentData::Model(Model {
                    path: "missing.glb".to_owned(),
                }),
                ComponentKind::Animation.default_data(),
            ],
        };
        document.apply(command).unwrap();
        preview.sync(&document);
        assert_eq!(preview.light_status(&document), LightStatus::Current);
        set(&mut document, "statue", at(1.0));
        preview.sync(&document);
        assert_eq!(preview.light_status(&document), LightStatus::Outdated);

        // Without a box, the file is there but not used.
        let command = Command::RemoveComponent {
            entity: "room".to_owned(),
            component: ComponentKind::LightVolume,
        };
        document.apply(command).unwrap();
        preview.sync(&document);
        assert_eq!(preview.light_status(&document), LightStatus::NotUsed);
        assert!(preview.scene(None).light.is_none());
        document.apply(Command::Undo).unwrap();
        preview.sync(&document);
        assert!(preview.scene(None).light.is_some());

        std::fs::write(light_path(&scene), "broken").unwrap();
        assert!(preview.reload_light(&gpu, &mut renderer).is_err());
        assert!(preview.scene(None).light.is_none());
        assert_eq!(preview.light_status(&document), LightStatus::Missing);
    }

    #[test]
    fn a_scene_saved_in_another_folder_has_other_models_and_light() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut renderer = renderer(&gpu);
        let folder = Folder::new("preview-folder");
        let mut document = folder.scene(
            r#"(id: "room", components: [LightVolume()]),
            (id: "statue", components: [Model(path: "figure.glb")]),"#,
        );
        let file = LightFile {
            key: 0,
            light: Default::default(),
        };
        let light = light_path(document.path().unwrap());
        std::fs::write(light, file.to_bytes()).unwrap();
        let mut preview = Preview::new(&document);
        preview.reload_light(&gpu, &mut renderer).unwrap();
        finish(&mut preview, &gpu, &mut renderer);
        let elsewhere = folder.0.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let command = Command::Save {
            path: Some(elsewhere.join("scene.ron")),
            overwrite: false,
        };
        document.apply(command).unwrap();
        preview.sync(&document);
        finish(&mut preview, &gpu, &mut renderer);
        assert!(preview.model_errors().contains_key("figure.glb"));
        assert!(preview.scene(None).meshes.is_empty());
        assert_eq!(preview.light_status(&document), LightStatus::Missing);
    }

    #[test]
    fn a_click_hits_what_is_in_front() {
        let document = document(
            r#"(id: "floor", components: [Transform(scale: (50.0, 1.0, 50.0)), Shape(Plane)]),
            (id: "rig", components: [Transform(position: (4.0, 0.0, 0.0),
                rotation: (0.0, 0.0, 90.0), scale: (2.0, 1.0, 1.0))]),
            (id: "arm", parent: "rig", components: [Transform(position: (1.0, 0.0, 0.0),
                scale: (1.0, 3.0, 1.0)), Shape(Cube)]),
            (id: "twin", components: [Transform(position: (-4.0, 1.0, 0.0)), Shape(Cube)]),
            (id: "same", components: [Transform(position: (-4.0, 1.0, 0.0)), Shape(Cube)]),
            (id: "flat", components: [Transform(position: (-8.0, 1.0, 0.0),
                scale: (1.0, 0.0001, 1.0)), Shape(Cube)]),
            (id: "lamp", components: [Transform(position: (0.0, 5.0, 0.0)), PointLight()]),"#,
        );
        let mut preview = Preview::new(&document);
        let check = |preview: &Preview, x: f32, id: &str, meters: f32| {
            let (hit, distance) = preview.pick(down(x)).unwrap();
            assert_eq!(hit, id, "at {x}");
            assert!((distance - meters).abs() < 1e-3, "{hit} at {distance}");
        };
        check(&preview, 0.0, "floor", 10.0);
        // The rig turns its X up: the arm is 3 m along the X of the world and
        // from 1 to 3 m high.
        check(&preview, 4.0, "arm", 7.0);
        check(&preview, 5.4, "arm", 7.0);
        check(&preview, 5.6, "floor", 10.0);
        check(&preview, -8.0, "flat", 9.0);
        // The same every time.
        check(&preview, -4.0, "same", 8.5);
        assert_eq!(preview.pick(down(100.0)), None);

        // Where it is seen, not where the document says.
        preview.show("twin", at(0.0));
        check(&preview, 0.0, "twin", 9.5);
        assert_eq!(
            preview.bounds("floor"),
            Some((Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 0.0, 0.5)))
        );
        assert_eq!(preview.bounds("lamp"), None);
        assert_eq!(preview.bounds("nothing"), None);
    }

    #[test]
    fn a_click_hits_the_triangles_of_a_model() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut renderer = renderer(&gpu);
        let folder = Folder::new("preview-pick");
        std::fs::write(folder.0.join("bent.glb"), figure(Some(1.2))).unwrap();
        let document = folder.scene(
            r#"(id: "wall", components: [Transform(position: (0.0, 1.0, -3.0),
                scale: (9.0, 9.0, 1.0)), Shape(Cube)]),
            (id: "statue", components: [Model(path: "bent.glb"), MeshCollider()]),"#,
        );
        let mut preview = Preview::new(&document);
        assert!(preview.collider_lines("statue").is_empty());
        finish(&mut preview, &gpu, &mut renderer);
        let hit = |x: f32, y: f32| {
            let ray = Ray {
                origin: Vec3::new(x, y, 5.0),
                direction: Vec3::NEG_Z,
            };
            preview.pick(ray).unwrap().0
        };
        assert_eq!(hit(0.25, 0.5), "statue");
        // Inside of its box, but its upper half leans to the other side.
        let (low, high) = preview.bounds("statue").unwrap();
        assert!(low.x < 0.7 && 0.7 < high.x && 1.8 < high.y + 0.5);
        assert_eq!(hit(0.7, high.y - 0.05), "wall");
        assert!(!preview.collider_lines("statue").is_empty());
        assert!(preview.collider_lines("wall").is_empty());
    }

    #[test]
    fn a_material_is_seen_while_it_changes_and_freed_when_nothing_has_it() {
        let Some(gpu) = gpu() else { return };
        let folder = Folder::new("preview-material");
        let bark = MaterialFile::from_recipe(RecipeKind::Bark);
        for name in ["a", "b"] {
            write(&folder, &format!("{name}.material.ron"), &bark);
        }
        let has = |name: &str| {
            let surface = format!("Surface(path: \"{name}.material.ron\")");
            folder.scene(&format!(
                "(id: \"box\", components: [Shape(Cube), {surface}]),"
            ))
        };
        let document = has("a");
        let mut renderer = renderer(&gpu);
        let mut preview = Preview::new(&document);
        // Without its material until it comes.
        assert_eq!(preview.scene(None).objects.len(), 1);
        finish(&mut preview, &gpu, &mut renderer);
        let first = preview.scene(None).meshes[0].material;
        let shot = preview.scene(None).camera.shot;
        let print = preview.fingerprints.clone();

        let mut show = |preview: &mut Preview, material: &MaterialFile, draft: bool| {
            let path = "a.material.ron";
            let shown = preview.show_material(path, material, draft, &gpu, &mut renderer);
            shown.unwrap();
            // Whether something has to be made for it.
            let waits = preview.stale.contains(path);
            finish(preview, &gpu, &mut renderer);
            waits
        };
        // As it is in the file already.
        assert!(!show(&mut preview, &bark, false));
        let tinted = MaterialFile {
            color: [0.5, 0.1, 0.1],
            ..bark.clone()
        };
        assert!(!show(&mut preview, &tinted, true));
        assert_ne!(preview.fingerprints, print);
        let mut other = tinted.clone();
        if let Texture::Recipe(recipe) = &mut other.texture {
            recipe.seed += 1.0;
        }
        assert!(show(&mut preview, &other, true));
        // The draft does not stay.
        assert!(show(&mut preview, &other, false));
        assert!(!show(&mut preview, &other, true));
        let scene = preview.scene(None);
        assert_eq!(scene.meshes[0].material, first);
        assert_ne!(scene.camera.shot, shot);
        let mut broken = other.clone();
        broken.texture = Texture::Images(Images {
            color: "none.png".to_owned(),
            ..Images::default()
        });
        assert!(show(&mut preview, &broken, false));
        assert!(preview.material_errors()["a.material.ron"].contains("none.png"));
        assert_eq!(preview.scene(None).meshes[0].material, first);
        assert!(!show(&mut preview, &other, false));
        assert!(preview.material_errors().is_empty());

        preview.reload_material("a.material.ron");
        finish(&mut preview, &gpu, &mut renderer);
        assert_eq!(preview.fingerprints, print);

        // What failed is tried again also with one from before in its place.
        let file = folder.0.join("a.material.ron");
        let good = std::fs::read(&file).unwrap();
        std::fs::write(&file, "(version: 1, color: 3)").unwrap();
        preview.reload_material("a.material.ron");
        finish(&mut preview, &gpu, &mut renderer);
        preview.retry_models();
        finish(&mut preview, &gpu, &mut renderer);
        assert_eq!(preview.material_errors().len(), 1);
        std::fs::write(&file, good).unwrap();
        preview.retry_models();
        finish(&mut preview, &gpu, &mut renderer);
        assert!(preview.material_errors().is_empty());
        assert_eq!(preview.fingerprints, print);

        preview.sync(&has("b"));
        finish(&mut preview, &gpu, &mut renderer);
        let paths: Vec<_> = preview.materials.paths().collect();
        assert_eq!(paths, ["b.material.ron"]);
        assert_ne!(preview.scene(None).meshes[0].material, first);
    }
}
