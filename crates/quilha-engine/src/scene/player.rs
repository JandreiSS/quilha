//! A scene as an [`App`]: it can be flown around in a window or captured
//! headless, and a game changes it through its `World`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::query::With;
use bevy_ecs::world::World;
use glam::Vec3;
use quilha_render::{self as render, Gpu, Renderer, SpriteSheet, View};

use super::light_file::{bake_command, find_light};
use super::models::{
    ClipFiles, Fingerprints, ModelFiles, missing_bone, missing_clip, missing_moves, read_models,
    read_moves, upload_models,
};
use super::sprites::{
    IMAGE_BUDGET, SpriteImages, advance_sprites, extract_or_tell, load_sprite_images, sheet_of,
    wanted_images,
};
use super::surfaces::{
    MATERIAL_BUDGET, load_materials, wanted_materials, warn_about_missing_parts,
};
use super::world::{FallbackCamera, active_camera, extract_placed, walk_held};
use super::{
    Animation, Attach, Camera, Camera2d, ComponentKind, Document, EntityRecord, Gestures, GpuModel,
    Locomotion, Materials, Model, Models, Sprite, Surface, Transform, extract, spawn,
};
use crate::animation::{advance, find_clip};
use crate::gestures;
use crate::locomotion::{self, Library, Moving};
use crate::{App, EngineError, FlyCamera, Input, Physics};
use quilha_core::FIXED_DT;

pub struct SceneApp {
    title: String,
    world: World,
    ids: HashMap<String, Entity>,
    fly: FlyCamera,
    scene: render::Scene,
    /// Where the paths of `Model` start.
    folder: PathBuf,
    /// Read, but without their images once `loaded`.
    files: Option<ModelFiles>,
    models: Models,
    /// Read along with `files`.
    moves: ClipFiles,
    /// Already in the log, by model, file and name.
    missing_clips: HashSet<(String, String, String)>,
    /// Already in the log, by what is wrong with them.
    missing_moves: HashSet<String>,
    materials: Materials,
    /// Already in the log.
    missing_materials: HashSet<String>,
    /// Already in the log, by model and name.
    missing_parts: HashSet<(String, String)>,
    images: SpriteImages,
    /// Already in the log.
    missing_images: HashMap<String, HashSet<SpriteSheet>>,
    /// Seconds of the sprites' animations still to be stepped.
    sprite_time: f32,
    loaded: bool,
    /// The scene as written, for its baked light.
    document: Option<Document>,
    light: Option<render::LightHandle>,
}

impl SceneApp {
    /// Plays the document. Its models are read from the folder of its file, and
    /// so is its baked light.
    pub fn from_document(title: impl Into<String>, document: &Document) -> Self {
        let mut app = Self::new(title, document.entities());
        app.document = Some(document.clone());
        if let Some(folder) = document.path().and_then(Path::parent) {
            app.folder = folder.to_owned();
        }
        app
    }

    /// The paths of models are relative to the folder of the process.
    pub fn new(title: impl Into<String>, entities: &[EntityRecord]) -> Self {
        let mut world = World::new();
        let ids = spawn(&mut world, entities);
        let models = Models::new();
        let materials = Materials::default();
        let scene = extract(&mut world, &models, &materials, 1.0);
        Self {
            title: title.into(),
            world,
            ids,
            fly: FlyCamera::default(),
            scene,
            folder: PathBuf::new(),
            files: None,
            models,
            moves: ClipFiles::new(),
            missing_clips: HashSet::new(),
            missing_moves: HashSet::new(),
            materials,
            missing_materials: HashSet::new(),
            missing_parts: HashSet::new(),
            images: SpriteImages::new(),
            missing_images: HashMap::new(),
            sprite_time: 0.0,
            loaded: false,
            document: None,
            light: None,
        }
    }

    /// Changes show in [`App::view`] after the next update. A [`Model`] added
    /// after [`App::load`] only shows if its file was already in the scene.
    ///
    /// Each update ends with [`World::clear_trackers`], so between updates
    /// `Changed`, `Added` and removal queries report what happened since the
    /// last one.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// The entity spawned from the record with this id.
    pub fn entity(&self, id: &str) -> Option<Entity> {
        self.ids.get(id).copied()
    }

    /// The world and its models on the CPU, for physics. Needs no GPU: reads the
    /// files the first time, which [`App::load`] then does not repeat.
    pub(crate) fn world_and_files(&mut self) -> Result<(&mut World, &ModelFiles), EngineError> {
        let files = match self.files.take() {
            Some(files) => files,
            None => self.read_files()?,
        };
        Ok((&mut self.world, self.files.insert(files)))
    }

    fn read_files(&mut self) -> Result<ModelFiles, EngineError> {
        let files = read_models(&mut self.world, &self.folder)?;
        self.moves = read_moves(&mut self.world, &self.folder, &files)?;
        Ok(files)
    }

    /// The clip that `animation`, of `entity`, names: an empty name is the first
    /// one of its file or, without a file, of its model.
    pub(crate) fn clip_name(&self, entity: Entity, animation: &Animation) -> String {
        self.name_of(entity, &animation.file, &animation.clip)
    }

    /// The clip that shows the most in the [`Locomotion`] of `entity`.
    pub(crate) fn move_name(&self, entity: Entity) -> Option<String> {
        let shown = self.world.get::<Moving>(entity)?.most()?;
        Some(self.name_of(entity, shown.file, shown.clip))
    }

    fn name_of(&self, entity: Entity, file: &str, clip: &str) -> String {
        let clips = self.world.get::<Model>(entity).and_then(|model| {
            if file.is_empty() {
                let model = self.files.as_ref()?.get(&model.path)?;
                return Some(&model.clips[..]);
            }
            let key = (model.path.clone(), file.to_owned());
            self.moves.get(&key).map(|clips| &**clips)
        });
        match clips.and_then(|clips| find_clip(clips, clip)) {
            Some(clip) => clip.name.clone(),
            None => clip.to_owned(),
        }
    }

    /// Advances every [`Locomotion`] by `dt` seconds, by how its walker goes.
    ///
    /// The strikes of their [`Gestures`] push the bodies of `physics`.
    pub(crate) fn advance_bodies(&mut self, physics: Option<&mut Physics>, dt: f32) {
        // Before they are read, there is nothing to move.
        if let Some(files) = &self.files {
            let from = Library {
                folder: &self.folder,
                files,
                moves: &self.moves,
            };
            gestures::advance(&mut self.world, &from, physics, dt);
            locomotion::advance(&mut self.world, &from, dt);
        }
    }

    /// Sends the baked light of the scene to the GPU. A scene that cannot have
    /// its own is still played, lit by the sky, and the log tells why.
    fn load_light(
        &mut self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        loaded: Fingerprints,
    ) -> Result<(), EngineError> {
        self.light = None;
        let Some(document) = &self.document else {
            return Ok(());
        };
        let Some(scene) = document.path() else {
            return Ok(());
        };
        match find_light(document, loaded) {
            Ok((status, file)) => {
                if let Some(advice) = status.advice(scene) {
                    tracing::warn!("{advice}");
                }
                if let Some(file) = file {
                    self.light = Some(renderer.add_light(gpu, &file.light)?);
                }
            }
            Err(error) => tracing::warn!(
                "{error}. The sky lights the scene until then. The command is `{}`",
                bake_command(scene)
            ),
        }
        Ok(())
    }

    /// What to draw now. `alpha` as in [`extract`].
    pub(crate) fn refresh(&mut self, alpha: f32) {
        self.warn_about_missing_clips();
        self.warn_about_missing_moves();
        self.warn_about_missing_materials();
        // One walk for both: it is most of the cost of many entities.
        let placed = walk_held(&mut self.world, &self.models, alpha);
        self.scene = extract_placed(
            &mut self.world,
            &self.models,
            &self.materials,
            &placed,
            alpha,
        );
        let (told, loaded) = (&mut self.missing_images, self.loaded);
        self.scene.sprites = extract_or_tell(&mut self.world, &self.images, &placed, |sprite| {
            if loaded {
                warn_about_missing_image(told, sprite);
            }
        });
        self.scene.light = self.light;
    }

    /// What is drawn over the scene until the next [`Self::refresh`].
    pub(crate) fn set_overlay(&mut self, overlay: render::Overlay) {
        self.scene.overlay = overlay;
    }

    /// Says once that a clip does not exist, or that its file was not loaded: the
    /// model stays at rest.
    fn warn_about_missing_clips(&mut self) {
        let mut query = self.world.query::<(&Model, &Animation)>();
        for (Model { path }, animation) in query.iter(&self.world) {
            let rig = self.models.get(path).and_then(|model| model.rig.as_ref());
            let Some(rig) = rig else { continue };
            let Animation { file, clip, .. } = animation;
            let problem = if rig.has(file) {
                missing_clip(rig, animation, path).map(|problem| problem.to_string())
            } else {
                Some(format!(
                    "{path:?} is still: the animations of {file:?} were not loaded with it. An \
                     entity of the scene has to use both from the start. To change clips while \
                     running, keep them in one file, with `quilha import --together`"
                ))
            };
            if let Some(problem) = problem {
                let key = (path.clone(), file.clone(), clip.clone());
                if self.missing_clips.insert(key) {
                    tracing::warn!("{problem}");
                }
            }
        }
    }

    /// The same for the clips of a [`Locomotion`] and [`Gestures`], and the bone of an [`Attach`].
    fn warn_about_missing_moves(&mut self) {
        let mut problems = Vec::new();
        let mut query = self
            .world
            .query::<(&Model, &Locomotion, Option<&Gestures>)>();
        let players = query
            .iter(&self.world)
            .flat_map(|(Model { path }, moves, gestures)| {
                let gestures = gestures.map(|gestures| gestures.clips().to_vec());
                let gestures = gestures.map(|clips| (path, ComponentKind::Gestures, clips));
                let moves = (path, ComponentKind::Locomotion, moves.clips().to_vec());
                std::iter::once(moves).chain(gestures)
            });
        for (path, kind, clips) in players {
            let rig = self.models.get(path).and_then(|model| model.rig.as_ref());
            let Some(rig) = rig else { continue };
            let missing = missing_moves(rig, kind, &clips, path);
            problems.extend(missing.iter().map(ToString::to_string));
            for (field, text) in clips {
                if !rig.has(Locomotion::named(text).0) {
                    problems.push(format!(
                        "{kind}.{field} of {path:?} does nothing: {text:?} was not loaded with \
                         it. An entity of the scene has to use both from the start"
                    ));
                }
            }
        }
        let mut query = self.world.query::<(&Attach, &ChildOf)>();
        for (attach, parent) in query.iter(&self.world) {
            let Some(Model { path }) = self.world.get(parent.parent()) else {
                continue;
            };
            // One that is not loaded is told by itself.
            if let Some(model) = self
                .models
                .get(path)
                .filter(|model| !model.parts.is_empty())
            {
                let missing = missing_bone(model.rig.as_ref(), &attach.bone, path);
                problems.extend(missing.map(|problem| problem.to_string()));
            }
        }
        for problem in problems {
            if !self.missing_moves.contains(&problem) {
                tracing::warn!("{problem}");
                self.missing_moves.insert(problem);
            }
        }
    }

    /// Says once that a material that something changed to while running was not
    /// loaded, or that a model has no such part.
    fn warn_about_missing_materials(&mut self) {
        if !self.loaded {
            return;
        }
        let mut query = self.world.query::<&Surface>();
        for path in query.iter(&self.world).flat_map(Surface::paths) {
            if self.materials.get(path).is_none() && !self.missing_materials.contains(path) {
                tracing::warn!(
                    "the material {path:?} is not used: it was not loaded. Put it in an entity of \
                     the scene from the start"
                );
                self.missing_materials.insert(path.to_owned());
            }
        }
        warn_about_missing_parts(&mut self.world, &self.models, &mut self.missing_parts);
    }

    /// Advances the sprites by the fixed steps that fit in the time gone by.
    fn animate_sprites(&mut self, dt: f32) {
        if dt.is_finite() {
            // A long stall is not caught up with.
            self.sprite_time = (self.sprite_time + dt.max(0.0)).min(0.25);
        }
        while self.sprite_time >= FIXED_DT {
            advance_sprites(&mut self.world);
            self.sprite_time -= FIXED_DT;
        }
    }

    /// Says once that a model added while running is not on the GPU.
    pub(crate) fn warn_about_missing_models(&mut self) {
        let mut query = self.world.query::<&Model>();
        for model in query.iter(&self.world) {
            if !self.models.contains_key(&model.path) {
                let cause = if self.loaded {
                    "was added after loading. Put it in the scene from the start"
                } else {
                    "was not loaded. Call SceneApp::load from the load of your App"
                };
                tracing::warn!("model {:?} is not drawn: it {cause}", model.path);
                self.models.insert(model.path.clone(), GpuModel::default());
            }
        }
    }

    /// Flies the local transform of the camera. Under a parent, movement and
    /// rotation are therefore in the parent's frame: "forward" and "up" are
    /// seen rotated on screen as much as the parent is.
    fn fly_camera(&mut self, input: &Input, dt: f32) {
        // A 2D camera looks straight at its plane: there is nothing to fly.
        let mut flat = self.world.query::<&Camera2d>();
        if flat.iter(&self.world).next().is_some() {
            return;
        }
        let camera = active_camera(&mut self.world).unwrap_or_else(|| {
            let transform = Transform {
                position: render::Camera::default().position.to_array(),
                ..Default::default()
            };
            let fallback = (Camera::default(), transform, FallbackCamera);
            self.world.spawn(fallback).id()
        });
        if self.world.get::<FallbackCamera>(camera).is_none() {
            let mut fallbacks = self.world.query_filtered::<Entity, With<FallbackCamera>>();
            let fallbacks: Vec<Entity> = fallbacks.iter(&self.world).collect();
            for fallback in fallbacks {
                self.world.despawn(fallback);
            }
        }
        let Some(mut transform) = self.world.get_mut::<Transform>(camera) else {
            return;
        };
        let [pitch, yaw, _] = transform.rotation.map(f32::to_radians);
        let before = render::Camera {
            position: Vec3::from_array(transform.position),
            yaw,
            pitch,
            ..Default::default()
        };
        let mut after = before;
        self.fly.update(&mut after, input, dt);
        // Only what changed: converting to radians and back would drift.
        if after.position != before.position {
            transform.position = after.position.to_array();
        }
        if after.pitch != before.pitch {
            transform.rotation[0] = after.pitch.to_degrees();
        }
        if after.yaw != before.yaw {
            transform.rotation[1] = after.yaw.to_degrees();
        }
    }
}

/// Says once that the image or the grid a sprite changed to while running is not
/// on the GPU. Those of the scene were told when loading.
fn warn_about_missing_image(told: &mut HashMap<String, HashSet<SpriteSheet>>, sprite: &Sprite) {
    let sheet = sheet_of(sprite);
    let sheets = told.get(sprite.image.as_str());
    if sheets.is_some_and(|sheets| sheets.contains(&sheet)) {
        return;
    }
    tracing::warn!(
        "a sprite is not drawn: {:?} in {} columns and {} rows was not loaded. Put it in the \
         scene from the start",
        sprite.image,
        sheet.columns,
        sheet.rows
    );
    told.entry(sprite.image.clone()).or_default().insert(sheet);
}

impl App for SceneApp {
    fn title(&self) -> &str {
        &self.title
    }

    fn load(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<(), EngineError> {
        // Loading again needs the images again.
        let read = self.files.take().filter(|_| !self.loaded);
        let mut files = match read {
            Some(files) => files,
            None => self.read_files()?,
        };
        let (mut models, fingerprints) = upload_models(&mut files, &self.folder, gpu, renderer)?;
        for ((path, file), clips) in &self.moves {
            if let Some(rig) = models.get_mut(path).and_then(|model| model.rig.as_mut()) {
                rig.add(file, clips.clone());
            }
        }
        self.files = Some(files);
        self.models = models;
        let budget = MATERIAL_BUDGET;
        let (materials, more) =
            load_materials(&mut self.world, &self.folder, budget, gpu, renderer)?;
        self.materials = materials;
        let fingerprints = fingerprints.into_iter().chain(more).collect();
        // What did not load is already in the log.
        let mut missing = wanted_materials(&mut self.world);
        missing.retain(|path| self.materials.get(path).is_none());
        self.missing_materials = missing.into_iter().collect();
        let budget = IMAGE_BUDGET;
        self.images = load_sprite_images(&mut self.world, &self.folder, budget, gpu, renderer)?;
        // What did not load is already in the log.
        self.missing_images = HashMap::new();
        for (path, sheet) in wanted_images(&mut self.world) {
            let sheets = self.images.get(&path);
            if !sheets.is_some_and(|sheets| sheets.contains_key(&sheet)) {
                self.missing_images.entry(path).or_default().insert(sheet);
            }
        }
        self.loaded = true;
        self.load_light(gpu, renderer, fingerprints)?;
        self.refresh(1.0);
        Ok(())
    }

    fn update(&mut self, input: &Input, dt: f32) {
        self.fly_camera(input, dt);
        self.warn_about_missing_models();
        advance(&mut self.world, dt);
        self.advance_bodies(None, dt);
        self.animate_sprites(dt);
        self.refresh(1.0);
        self.world.clear_trackers();
    }

    fn view(&self) -> View<'_> {
        View::Scene(&self.scene)
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::query::Changed;
    use quilha_render::{BakedLight, OffscreenTarget, RenderError};
    use winit::event::ElementState;
    use winit::keyboard::{KeyCode, PhysicalKey};

    use super::*;
    use crate::scene::sprites::shown_frame;
    use crate::scene::world::tests::{placed, record};
    use crate::scene::{
        ComponentData, Document, LightFile, Shape, Sprite, SpriteAnimation, light_key, light_path,
    };

    fn app(position: [f32; 3], rotation: [f32; 3]) -> SceneApp {
        let camera = ComponentData::Camera(Camera::default());
        SceneApp::new(
            "Test",
            &[record(
                "camera",
                None,
                vec![placed(position, rotation), camera],
            )],
        )
    }

    fn scene(app: &SceneApp) -> &render::Scene {
        match app.view() {
            View::Scene(scene) => scene,
            View::Triangle => panic!("a scene app shows a scene"),
        }
    }

    fn local(app: &mut SceneApp) -> Transform {
        let camera = app.entity("camera").unwrap();
        app.world_mut().get::<Transform>(camera).unwrap().clone()
    }

    fn bits(transform: &Transform) -> [[u32; 3]; 3] {
        [transform.position, transform.rotation, transform.scale].map(|v| v.map(f32::to_bits))
    }

    fn holding(code: KeyCode) -> Input {
        let mut input = Input::default();
        input.key_event(PhysicalKey::Code(code), ElementState::Pressed);
        input
    }

    fn mouse(x: f64, y: f64) -> Input {
        let mut input = Input::default();
        input.set_looking(true);
        input.mouse_motion((x, y));
        input
    }

    #[test]
    fn sprites_step_once_per_fixed_step_and_a_2d_scene_does_not_fly() {
        let sprite = Sprite {
            columns: 8.0,
            ..Default::default()
        };
        let animation = SpriteAnimation {
            count: 8.0,
            ..Default::default()
        };
        let components = vec![
            ComponentData::Sprite(sprite.clone()),
            ComponentData::SpriteAnimation(animation),
        ];
        let eye = vec![ComponentData::Camera2d(Camera2d::default())];
        let entities = [record("eye", None, eye), record("hero", None, components)];
        let mut app = SceneApp::new("Test", &entities);
        let hero = app.entity("hero").unwrap();
        let frame = |app: &SceneApp| shown_frame(app.world(), hero, &sprite);
        // At 12 frames a second, one every 5 steps, however long the updates are.
        for _ in 0..5 {
            app.update(&holding(KeyCode::KeyE), FIXED_DT);
        }
        assert_eq!(frame(&app), 1);
        app.update(&Input::default(), 0.0);
        for _ in 0..10 {
            app.update(&Input::default(), FIXED_DT / 2.0);
        }
        assert_eq!(frame(&app), 2);
        let mut cameras = app.world_mut().query::<&Camera>();
        assert_eq!(cameras.iter(app.world()).count(), 0);
        assert!(scene(&app).backdrop.is_some());
    }

    #[test]
    fn a_missing_model_is_remembered_so_it_warns_once() {
        let model = ComponentData::Model(Model {
            path: "a.glb".to_owned(),
        });
        let mut app = SceneApp::new("Test", &[record("ship", None, vec![model])]);
        assert!(app.models.is_empty());
        app.update(&Input::default(), 0.016);
        assert!(app.models["a.glb"].parts.is_empty());
        assert!(scene(&app).meshes.is_empty());
    }

    #[test]
    fn models_are_read_for_physics_before_any_gpu() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/model/scenes");
        let document = Document::open(folder.join("harbor.ron")).unwrap();
        let mut app = SceneApp::from_document("Test", &document);
        let (_, files) = app.world_and_files().unwrap();
        assert!(!files.is_empty());
        let has_images = |app: &SceneApp| {
            let mut files = app.files.iter().flat_map(|files| files.values());
            files.any(|model| !model.images.is_empty())
        };
        let textured = has_images(&app);

        let gpu = match Gpu::headless() {
            Ok(gpu) => gpu,
            Err(RenderError::NoAdapter { .. }) if std::env::var("QUILHA_REQUIRE_GPU").is_err() => {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        // Twice, as when two pictures are taken of the same app.
        for _ in 0..2 {
            let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
            app.load(&gpu, &mut renderer).unwrap();
            assert!(!scene(&app).meshes.is_empty());
            assert!(!has_images(&app));
        }
        assert!(textured, "a scene without textures tests nothing");
    }

    #[test]
    fn without_input_the_camera_stays_bit_identical() {
        let rotations = [
            [-90.0, 30.0, 0.0],
            [90.0, -0.0, 0.0],
            [-15.387351, 26.565052, 0.0],
            [89.999, 400.0, 0.0],
        ];
        for rotation in rotations {
            let mut app = app([-0.0, 0.1, 1e-7], rotation);
            let before = bits(&local(&mut app));
            for _ in 0..3 {
                app.update(&Input::default(), 0.016);
            }
            assert_eq!(bits(&local(&mut app)), before, "{rotation:?}");
        }
    }

    #[test]
    fn keys_move_the_camera_and_leave_its_rotation_alone() {
        let mut app = app([0.0, 1.0, 0.0], [-15.387351, 90.0, 0.0]);
        let rotation = local(&mut app).rotation;
        app.update(&holding(KeyCode::KeyE), 0.5);
        assert_eq!(local(&mut app).position, [0.0, 3.0, 0.0]);
        app.update(&holding(KeyCode::KeyD), 0.5);
        let position = Vec3::from_array(local(&mut app).position);
        assert!(position.abs_diff_eq(Vec3::new(0.0, 3.0, -2.0), 1e-5));
        assert_eq!(local(&mut app).rotation, rotation);
        assert_eq!(scene(&app).camera.position, position);
    }

    #[test]
    fn the_mouse_turns_the_camera() {
        let mut app = app([0.0; 3], [10.0, 20.0, 0.0]);
        // 0.0025 radians per pixel: a bit over 14 degrees right and 7 down.
        app.update(&mouse(100.0, 50.0), 0.016);
        let [pitch, yaw, roll] = local(&mut app).rotation;
        assert!((pitch - (10.0 - 0.125_f32.to_degrees())).abs() < 1e-4);
        assert!((yaw - (20.0 - 0.25_f32.to_degrees())).abs() < 1e-4);
        assert_eq!(roll, 0.0);
        assert!((scene(&app).camera.yaw.to_degrees() - yaw).abs() < 1e-4);
    }

    #[test]
    fn a_parented_camera_flies_in_its_parents_frame() {
        let camera = ComponentData::Camera(Camera::default());
        let mut app = SceneApp::new(
            "Test",
            &[
                record("rig", None, vec![placed([5.0, 0.0, 0.0], [0.0, 90.0, 0.0])]),
                record(
                    "camera",
                    Some("rig"),
                    vec![placed([0.0, 1.0, 0.0], [0.0; 3]), camera],
                ),
            ],
        );
        app.update(&holding(KeyCode::KeyW), 0.5);
        assert_eq!(local(&mut app).position, [0.0, 1.0, -2.0]);
        assert_eq!(local(&mut app).rotation, [0.0; 3]);
        let world = scene(&app).camera.position;
        assert!(world.abs_diff_eq(Vec3::new(3.0, 1.0, 0.0), 1e-5), "{world}");
    }

    #[test]
    fn a_scene_without_a_camera_can_still_be_flown() {
        let cube = ComponentData::Shape(Shape::Cube);
        let mut app = SceneApp::new("Test", &[record("cube", None, vec![cube])]);
        assert_eq!(app.title(), "Test");
        assert_eq!(scene(&app).objects.len(), 1);
        let start = render::Camera::default().position;
        app.update(&holding(KeyCode::KeyE), 0.5);
        app.update(&holding(KeyCode::KeyE), 0.5);
        assert_eq!(scene(&app).camera.position, start + Vec3::Y * 4.0);
        let mut cameras = app.world_mut().query::<&Camera>();
        assert_eq!(cameras.iter(app.world_mut()).count(), 1);
    }

    #[test]
    fn a_camera_spawned_later_replaces_the_fallback() {
        let mut app = SceneApp::new("Test", &[]);
        app.update(&Input::default(), 0.016);
        let transform = Transform {
            position: [0.0, 7.0, 0.0],
            ..Default::default()
        };
        let real = app.world_mut().spawn((Camera::default(), transform)).id();
        app.update(&holding(KeyCode::KeyE), 0.5);
        assert_eq!(scene(&app).camera.position, Vec3::new(0.0, 9.0, 0.0));
        let mut cameras = app.world_mut().query_filtered::<Entity, With<Camera>>();
        let cameras: Vec<_> = cameras.iter(app.world_mut()).collect();
        assert_eq!(cameras, [real]);
    }

    #[test]
    fn the_camera_that_flies_is_the_one_looked_through() {
        let camera = || ComponentData::Camera(Camera::default());
        // "first" comes first in the hierarchy, though spawned after "second".
        let mut app = SceneApp::new(
            "Test",
            &[
                record("rig", None, Vec::new()),
                record(
                    "second",
                    None,
                    vec![placed([5.0, 0.0, 0.0], [0.0; 3]), camera()],
                ),
                record(
                    "first",
                    Some("rig"),
                    vec![placed([1.0, 0.0, 0.0], [0.0; 3]), camera()],
                ),
            ],
        );
        app.update(&holding(KeyCode::KeyE), 0.5);
        assert_eq!(scene(&app).camera.position, Vec3::new(1.0, 2.0, 0.0));
        let second = app.entity("second").unwrap();
        let untouched = app.world_mut().get::<Transform>(second).unwrap();
        assert_eq!(untouched.position, [5.0, 0.0, 0.0]);
    }

    #[test]
    fn each_update_forgets_what_happened_before_it() {
        let mut app = app([0.0; 3], [0.0; 3]);
        for _ in 0..10 {
            let entity = app.world_mut().spawn(Transform::default()).id();
            app.world_mut().despawn(entity);
            app.update(&Input::default(), 0.016);
        }
        // Bevy keeps removals for one more update.
        let removals = app.world_mut().removed_components().iter();
        let removals: usize = removals.map(|(_, log)| log.len()).sum();
        assert_eq!(removals, 1);

        let camera = app.entity("camera").unwrap();
        let mut changed = app
            .world_mut()
            .query_filtered::<Entity, Changed<Transform>>();
        assert_eq!(changed.iter(app.world_mut()).count(), 0);
        app.world_mut()
            .get_mut::<Transform>(camera)
            .unwrap()
            .position = [1.0; 3];
        assert_eq!(changed.iter(app.world_mut()).next(), Some(camera));
    }

    #[test]
    fn changes_to_the_world_are_drawn() {
        let cube = ComponentData::Shape(Shape::Cube);
        let mut app = SceneApp::new("Test", &[record("cube", None, vec![cube])]);
        let entity = app.entity("cube").unwrap();
        app.world_mut()
            .get_mut::<Transform>(entity)
            .unwrap()
            .position = [0.0, 7.0, 0.0];
        app.update(&Input::default(), 0.016);
        let position = scene(&app).objects[0]
            .transform
            .transform_point3(Vec3::ZERO);
        assert_eq!(position, Vec3::new(0.0, 7.0, 0.0));
        assert_eq!(app.entity("missing"), None);
    }

    #[test]
    fn the_baked_light_of_a_scene_is_drawn_in_every_frame() {
        let gpu = match Gpu::headless() {
            Ok(gpu) => gpu,
            Err(RenderError::NoAdapter { .. }) if std::env::var("QUILHA_REQUIRE_GPU").is_err() => {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let folder = std::env::temp_dir().join(format!("quilha-play-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("room.ron");
        let text = "(version: 1, entities: [(id: \"room\", components: [LightVolume()])])";
        std::fs::write(&path, text).unwrap();
        let document = Document::open(&path).unwrap();
        let mut lit = || {
            let mut app = SceneApp::from_document("Test", &document);
            app.load(&gpu, &mut renderer).unwrap();
            let loaded = scene(&app).light;
            app.update(&Input::default(), 0.016);
            assert_eq!(scene(&app).light, loaded);
            loaded.is_some()
        };

        let missing = lit();
        let mut file = LightFile {
            key: 0,
            light: BakedLight::default(),
        };
        std::fs::write(light_path(&path), file.to_bytes()).unwrap();
        let outdated = lit();
        file.key = light_key(&document, &HashMap::new());
        std::fs::write(light_path(&path), file.to_bytes()).unwrap();
        let current = lit();
        std::fs::write(light_path(&path), "broken").unwrap();
        let broken = lit();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            [missing, outdated, current, broken],
            [false, true, true, false]
        );
    }

    #[test]
    fn playing_does_not_touch_the_document() {
        let text = "(version: 1, entities: [(id: \"box\", components: [Shape(Cube)])])";
        let document = Document::from_ron(text, "test.ron".as_ref()).unwrap();
        let before = document.to_ron().unwrap();
        let mut app = SceneApp::new("test", document.entities());
        let entity = app.entity("box").unwrap();
        app.world_mut()
            .get_mut::<Transform>(entity)
            .unwrap()
            .position = [9.0; 3];
        app.update(&Input::default(), 0.016);
        assert_eq!(app.scene.objects[0].transform.w_axis.x, 9.0);
        assert_eq!(document.to_ron().unwrap(), before);
        assert!(!document.is_modified());
    }
}
