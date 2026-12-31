//! Runs the rules of a game over a scene, at a fixed step.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{EulerRot, Mat4, Vec2};
use quilha_core::FIXED_DT;
use quilha_render::{Gpu, Lighting, Overlay, OverlayItem, Renderer, Resolution, Upscaler, View};
use serde::Serialize;

use crate::animation::advance;
use crate::physics::{matrix_above, orientation};
use crate::scene::{
    Animation, Document, Motion, SceneApp, Transform, Walker, Walker2d, advance_sprites,
    remember_places,
};
use crate::{
    App, Audio, CursorMode, EngineError, Eye, Input, InputScript, Physics, Physics2d,
    Walker2dState, WalkerState, WindowMode, character, gestures,
};

/// The rules of a game. [`GameApp`] runs them.
pub trait Game {
    /// Finds its entities and adds its sounds. Called once, before the first step.
    fn start(&mut self, stage: &mut Stage) -> Result<(), EngineError>;

    /// The rules, 60 times per second. Also called while paused.
    ///
    /// Given the same scene and the same inputs, it must do the same: no clock
    /// and no chance from outside.
    fn step(&mut self, stage: &mut Stage, input: &Input);

    /// What is drawn over the picture now.
    fn overlay(&self) -> Overlay;
}

/// So that a program can choose the rules while it runs.
impl<G: Game + ?Sized> Game for Box<G> {
    fn start(&mut self, stage: &mut Stage) -> Result<(), EngineError> {
        (**self).start(stage)
    }

    fn step(&mut self, stage: &mut Stage, input: &Input) {
        (**self).step(stage, input);
    }

    fn overlay(&self) -> Overlay {
        (**self).overlay()
    }
}

/// What the rules of a game work with.
pub struct Stage<'a> {
    pub world: &'a mut World,
    /// As the last step left it: it follows the `world` after the rules.
    pub physics: &'a mut Physics,
    /// The same for what is 2D.
    pub physics2d: &'a mut Physics2d,
    pub audio: &'a mut Audio,
    /// Stops physics, animation and sounds, and frees the cursor.
    pub paused: &'a mut bool,
    /// Closes the window.
    pub quit: &'a mut bool,
    /// What lights the scene. Rules may change it, and must not depend on it:
    /// it is chosen by whoever plays. [`Game::start`] comes before the choice
    /// made when the game was opened, which replaces what it sets.
    pub lighting: &'a mut Lighting,
    /// How many pixels are drawn, with the same rules as the lighting.
    pub resolution: &'a mut Resolution,
    /// Who finds the others, with the same rules.
    pub upscaler: &'a mut Upscaler,
    /// Whether this GPU can trace rays. Only for telling the player. `false`
    /// only once a GPU is known not to: without one there is nothing to tell,
    /// and the same script gives the same texts.
    pub can_trace: bool,
    /// Whether this GPU seems to have DLSS, with the same rules.
    pub has_dlss: bool,
    ids: &'a [(String, Entity)],
    step: u64,
}

impl Stage<'_> {
    /// The entity with this id in the scene.
    pub fn entity(&self, id: &str) -> Result<Entity, EngineError> {
        self.ids
            .iter()
            .find(|(own, entity)| own == id && self.world.get_entity(*entity).is_ok())
            .map(|&(_, entity)| entity)
            .ok_or_else(|| EngineError::NoEntity { id: id.to_owned() })
    }

    /// The number of this step: the first is 1, and [`Game::start`] is in 0.
    pub fn step(&self) -> u64 {
        self.step
    }

    /// Says that the rules move `entity`, as with a camera that follows someone:
    /// from now on it is drawn between its places in the last two steps, as what
    /// physics moves already is. Does nothing if it was said before.
    pub fn glide(&mut self, entity: Entity) {
        if self.world.get::<Motion>(entity).is_none() {
            self.cut(entity);
        }
    }

    /// As [`Stage::glide`], for what the rules have just put in another place:
    /// it is drawn there at once, and not on the way.
    pub fn cut(&mut self, entity: Entity) {
        if let Some(before) = self.world.get::<Transform>(entity).cloned() {
            self.world.entity_mut(entity).insert(Motion { before });
        }
    }
}

/// A [`Game`] over a scene, as an [`App`].
///
/// Everything that counts happens in steps of [`FIXED_DT`], each with its own
/// [`Input`], and what is drawn is in between the last two. So the same inputs
/// give the same game at any frame rate.
pub struct GameApp<G> {
    scene: SceneApp,
    game: G,
    physics: Physics,
    physics2d: Physics2d,
    audio: Audio,
    /// In the order of the scene.
    ids: Vec<(String, Entity)>,
    paused: bool,
    quit: bool,
    steps: u64,
    /// Seconds the game is ahead of the picture, less than one step.
    ahead: f32,
    /// What no step has used yet.
    pending: Input,
    recording: Option<InputScript>,
    lighting: Lighting,
    resolution: Resolution,
    upscaler: Upscaler,
    can_trace: bool,
    has_dlss: bool,
    loaded: bool,
}

impl<G: Game> GameApp<G> {
    /// Reads the models of the scene and starts the game. Needs no GPU.
    pub fn open(
        title: impl Into<String>,
        document: &Document,
        game: G,
    ) -> Result<Self, EngineError> {
        let scene = SceneApp::from_document(title, document);
        let ids = document.entities().iter();
        let ids = ids.filter_map(|record| Some((record.id.clone(), scene.entity(&record.id)?)));
        let mut app = Self {
            ids: ids.collect(),
            scene,
            game,
            physics: Physics::new(),
            physics2d: Physics2d::new(),
            audio: Audio::silent(),
            paused: false,
            quit: false,
            steps: 0,
            ahead: 0.0,
            pending: Input::default(),
            recording: None,
            lighting: Lighting::default(),
            resolution: Resolution::default(),
            upscaler: Upscaler::default(),
            can_trace: true,
            has_dlss: true,
            loaded: false,
        };
        let (world, files) = app.scene.world_and_files()?;
        app.physics.sync(world, files);
        app.physics2d.sync(world);
        app.game.start(&mut Stage {
            world,
            physics: &mut app.physics,
            physics2d: &mut app.physics2d,
            audio: &mut app.audio,
            paused: &mut app.paused,
            quit: &mut app.quit,
            lighting: &mut app.lighting,
            resolution: &mut app.resolution,
            upscaler: &mut app.upscaler,
            can_trace: app.can_trace,
            has_dlss: app.has_dlss,
            ids: &app.ids,
            step: 0,
        })?;
        // The first step already finds what the game changed.
        app.physics.sync(world, files);
        app.physics2d.sync(world);
        character::start_views(world, &app.physics);
        app.audio.set_paused(app.paused);
        app.refresh();
        Ok(app)
    }

    pub fn game(&self) -> &G {
        &self.game
    }

    /// Keeps the input of every step from now on. To play it again from the
    /// start, call it before the first one.
    pub fn record(&mut self) {
        self.recording = Some(InputScript::default());
    }

    pub fn recording(&self) -> Option<&InputScript> {
        self.recording.as_ref()
    }

    fn step(&mut self, input: Input) {
        self.steps += 1;
        if let Some(recording) = &mut self.recording {
            recording.push(&input);
        }
        self.audio.set_step(self.steps);
        let (world, files) = match self.scene.world_and_files() {
            Ok(both) => both,
            // Only after a load that failed, which already stopped the app.
            Err(error) => return tracing::error!("the game does not advance: {error}"),
        };
        remember_places(world);
        character::remember(world);
        gestures::hold(world);
        self.game.step(
            &mut Stage {
                world,
                physics: &mut self.physics,
                physics2d: &mut self.physics2d,
                audio: &mut self.audio,
                paused: &mut self.paused,
                quit: &mut self.quit,
                lighting: &mut self.lighting,
                resolution: &mut self.resolution,
                upscaler: &mut self.upscaler,
                can_trace: self.can_trace,
                has_dlss: self.has_dlss,
                ids: &self.ids,
                step: self.steps,
            },
            &input.for_the_step(),
        );
        // Here, so that the rules see as `Changed` what physics moved.
        world.clear_trackers();
        self.audio.set_paused(self.paused);
        if self.paused {
            self.physics.forget_impacts();
            gestures::forget_strikes(world);
            self.physics2d.forget_impacts();
            return;
        }
        self.physics.step(world, files);
        self.physics2d.step(world);
        advance(world, FIXED_DT);
        advance_sprites(world);
        self.scene.advance_bodies(Some(&mut self.physics), FIXED_DT);
    }

    /// Prepares what to draw and to hear now.
    fn refresh(&mut self) {
        // Nothing is on its way while paused, not even the pose of a clip.
        let alpha = if self.paused {
            1.0
        } else {
            1.0 - self.ahead / FIXED_DT
        };
        let look = self.pending.look_delta();
        let world = self.scene.world_mut();
        let kept = character::preview(world, &self.physics, look, alpha);
        self.scene.refresh(alpha);
        character::restore(self.scene.world_mut(), kept);
        self.scene.set_overlay(self.game.overlay());
        if let View::Scene(scene) = self.scene.view() {
            // A 2D camera is only away from the plane to see it.
            let position = match scene.backdrop {
                Some(_) => scene.camera.position.with_z(0.0),
                None => scene.camera.position,
            };
            self.audio.listen(Eye {
                position,
                direction: scene.camera.forward(),
            });
        }
    }
}

impl<G: Game> App for GameApp<G> {
    fn title(&self) -> &str {
        self.scene.title()
    }

    fn load(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<(), EngineError> {
        self.scene.load(gpu, renderer)?;
        self.lighting = renderer.lighting();
        self.resolution = renderer.resolution();
        self.upscaler = renderer.upscaler();
        self.can_trace = gpu.no_ray_tracing().is_none();
        self.has_dlss = gpu.no_dlss().is_none();
        self.loaded = true;
        self.refresh();
        Ok(())
    }

    /// Takes as many steps as it needs to reach the moment to show: exactly one
    /// if `dt` is [`FIXED_DT`].
    fn update(&mut self, input: &Input, dt: f32) {
        self.pending.absorb(input);
        if self.paused {
            // Or leaving the pause would turn the view at once.
            self.pending = std::mem::take(&mut self.pending).with_look(Vec2::ZERO);
        }
        if dt.is_finite() {
            self.ahead -= dt.max(0.0);
        }
        while self.ahead < 0.0 {
            let input = self.pending.take_step();
            self.step(input);
            self.ahead += FIXED_DT;
        }
        if self.loaded {
            self.scene.warn_about_missing_models();
        }
        self.refresh();
    }

    fn view(&self) -> View<'_> {
        self.scene.view()
    }

    /// Once loaded, what the window chose or the rules changed it to.
    fn lighting(&self) -> Option<Lighting> {
        self.loaded.then_some(self.lighting)
    }

    fn resolution(&self) -> Option<Resolution> {
        self.loaded.then_some(self.resolution)
    }

    fn upscaler(&self) -> Option<Upscaler> {
        self.loaded.then_some(self.upscaler)
    }

    fn window_mode(&self) -> WindowMode {
        WindowMode {
            cursor: if self.paused {
                CursorMode::Free
            } else {
                CursorMode::Captured
            },
            escape_closes: false,
            quit: self.quit,
        }
    }

    fn window_opened(&mut self) {
        self.audio.open();
    }

    fn window_minimized(&mut self) {
        // The next step sets it back.
        self.audio.set_paused(true);
    }
}

/// Where a game is, to be read by a person or a program. Places are in the
/// world, in meters and degrees, rounded to thousandths.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// How many were taken.
    pub step: u64,
    pub paused: bool,
    pub walker: Option<WalkerReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub walker2d: Option<Walker2dReport>,
    /// What physics or the game moves, in the order of the scene. What was not
    /// in it from the start is left out.
    pub entities: Vec<EntityReport>,
    /// In the order of the scene.
    pub animations: Vec<AnimationReport>,
    /// The texts over the picture, in the order they are drawn.
    pub texts: Vec<String>,
    /// Every sound played so far.
    pub sounds: Vec<SoundReport>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WalkerReport {
    pub id: String,
    /// Of its feet.
    pub position: [f32; 3],
    /// 0 looks along `-Z`; positive turns left.
    pub yaw: f32,
    /// Positive looks up.
    pub pitch: f32,
    pub grounded: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Walker2dReport {
    pub id: String,
    /// Of its feet.
    pub position: [f32; 2],
    pub facing_left: bool,
    pub grounded: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EntityReport {
    pub id: String,
    pub position: [f32; 3],
    /// As in `Transform`.
    pub rotation: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnimationReport {
    pub id: String,
    /// The one it plays, or passes to.
    pub clip: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SoundReport {
    /// The step it was played in.
    pub step: u64,
    pub name: &'static str,
    /// The step in which the game stopped it, if it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<u64>,
}

impl<G: Game> GameApp<G> {
    pub fn report(&self) -> Report {
        let world = self.scene.world();
        let mut report = Report {
            step: self.steps,
            paused: self.paused,
            walker: None,
            walker2d: None,
            entities: Vec::new(),
            animations: Vec::new(),
            texts: Vec::new(),
            sounds: Vec::new(),
        };
        for (id, entity) in &self.ids {
            let entity = *entity;
            let Some(transform) = world.get::<Transform>(entity) else {
                continue;
            };
            let (position, rotation) = place(matrix_above(world, entity) * transform.matrix());
            if world.get::<Walker>(entity).is_some() {
                let direction = character::eye(world, entity).map(|eye| eye.direction);
                let pitch = direction.map_or(0.0, |direction| {
                    direction.y.clamp(-1.0, 1.0).asin().to_degrees()
                });
                let state = world.get::<WalkerState>(entity);
                report.walker.get_or_insert(WalkerReport {
                    id: id.clone(),
                    position,
                    yaw: rotation[1],
                    pitch: rounded(pitch),
                    grounded: state.is_some_and(|state| state.grounded),
                });
            } else if world.get::<Walker2d>(entity).is_some() {
                let state = world.get::<Walker2dState>(entity);
                report.walker2d.get_or_insert(Walker2dReport {
                    id: id.clone(),
                    position: [position[0], position[1]],
                    facing_left: state.is_some_and(|state| state.facing_left),
                    grounded: state.is_some_and(|state| state.grounded),
                });
            } else if world.get::<Motion>(entity).is_some() {
                report.entities.push(EntityReport {
                    id: id.clone(),
                    position,
                    rotation,
                });
            }
            if let Some(animation) = world.get::<Animation>(entity) {
                report.animations.push(AnimationReport {
                    id: id.clone(),
                    clip: self.scene.clip_name(entity, animation),
                });
            } else if let Some(clip) = self.scene.move_name(entity) {
                let id = id.clone();
                report.animations.push(AnimationReport { id, clip });
            }
        }
        for item in self.game.overlay().items {
            if let OverlayItem::Text { text, .. } = item {
                report.texts.push(text);
            }
        }
        let sounds = self.audio.log().iter();
        report.sounds = sounds
            .map(|played| SoundReport {
                step: played.step,
                name: played.name,
                stopped: played.stopped,
            })
            .collect();
        report
    }
}

fn place(matrix: Mat4) -> ([f32; 3], [f32; 3]) {
    let (yaw, pitch, roll) = orientation(matrix).to_euler(EulerRot::YXZ);
    (
        matrix.w_axis.truncate().to_array().map(rounded),
        [pitch, yaw, roll].map(|angle| rounded(angle.to_degrees())),
    )
}

fn rounded(value: f32) -> f32 {
    // Adding 0 turns -0 into 0.
    (value * 1000.0).round() / 1000.0 + 0.0
}

#[cfg(test)]
pub(crate) mod tests {
    use quilha_render::{Place, Scene};

    use super::*;
    use crate::animation::Playing;
    use crate::animation::tests::Folder;
    use crate::{Action, Play, Sound, SoundData, rays, simulate};

    pub(crate) const FLOOR: &str = r#"(id: "floor", components: [
        Transform(position: (0.0, -0.5, 0.0), scale: (40.0, 1.0, 40.0)), BoxCollider(),
    ]),"#;

    pub(crate) fn walker(x: f32, z: f32) -> String {
        format!(
            "(id: \"walker\", components: [Transform(position: ({x:?}, 0.01, {z:?})), \
             Walker()]),\
             (id: \"eyes\", parent: \"walker\", components: [\
             Transform(position: (0.0, 1.65, 0.0)), Camera()]),"
        )
    }

    fn crates(count: usize) -> String {
        let of = |i: usize| {
            let (x, y) = ((i % 3) as f32 * 0.3 - 0.3, 0.3 + i as f32 * 0.6);
            format!(
                "(id: \"crate-{i}\", components: [Transform(position: ({x:?}, {y:?}, -2.0), \
                 scale: (0.5, 0.5, 0.5)), Body(Dynamic), BoxCollider()]),"
            )
        };
        (0..count).map(of).collect()
    }

    /// Walks, and pauses with [`Action::Pause`].
    #[derive(Default)]
    pub(crate) struct Walks {
        /// The rules do not let it look around.
        staring: bool,
        pub walker: Option<Entity>,
        jump: Option<Sound>,
        steps: Vec<u64>,
    }

    impl Game for Walks {
        fn start(&mut self, stage: &mut Stage) -> Result<(), EngineError> {
            assert_eq!(stage.step(), 0);
            self.walker = Some(stage.entity("walker")?);
            let data = SoundData {
                rate: 1000,
                samples: vec![0.0],
            };
            self.jump = Some(stage.audio.add("jump", data));
            Ok(())
        }

        fn step(&mut self, stage: &mut Stage, input: &Input) {
            self.steps.push(stage.step());
            if input.pressed(Action::Pause) {
                *stage.paused = !*stage.paused;
            }
            *stage.quit = input.pressed(Action::Confirm);
            if self.staring {
                stage.walk(self.walker.unwrap(), &input.clone().with_look(Vec2::ZERO));
            } else {
                stage.walk(self.walker.unwrap(), input);
            }
            if input.pressed(Action::Jump) {
                stage.audio.play(self.jump.unwrap(), Play::default());
            }
        }

        fn overlay(&self) -> Overlay {
            let text = OverlayItem::Text {
                place: Place::default(),
                size: 20.0,
                color: glam::Vec4::ONE,
                text: format!("{} steps", self.steps.len()),
            };
            Overlay { items: vec![text] }
        }
    }

    impl<G> GameApp<G> {
        pub(crate) fn scene(&self) -> &SceneApp {
            &self.scene
        }

        pub(crate) fn scene_mut(&mut self) -> &mut SceneApp {
            &mut self.scene
        }
    }

    pub(crate) fn app(entities: &str) -> GameApp<Walks> {
        open(entities).unwrap()
    }

    fn open(entities: &str) -> Result<GameApp<Walks>, EngineError> {
        let text = format!("(version: 1, entities: [{entities}])");
        let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
        GameApp::open("Test", &document, Walks::default())
    }

    fn drawn(app: &GameApp<Walks>) -> &Scene {
        match app.view() {
            View::Scene(scene) => scene,
            View::Triangle => panic!("a game shows a scene"),
        }
    }

    /// Everything that moves, by its bits.
    fn bits(app: &GameApp<Walks>) -> Vec<[[u32; 3]; 2]> {
        let world = app.scene.world();
        let places = app.ids.iter().map(|&(_, entity)| {
            let place = world.get::<Transform>(entity).unwrap();
            [place.position, place.rotation].map(|v| v.map(f32::to_bits))
        });
        places.collect()
    }

    /// Runs, turns, jumps, hits the crates.
    fn tour(steps: usize) -> Vec<Input> {
        (0..steps)
            .map(|step| {
                let mut input = Input::default().with_look(Vec2::new((step % 5) as f32 - 1.9, 0.3));
                if step % 90 < 70 {
                    input = input.with_held(Action::Forward).with_held(Action::Fast);
                }
                if step % 50 == 20 {
                    input = input.with_pressed(Action::Jump);
                }
                input
            })
            .collect()
    }

    #[test]
    fn the_same_inputs_give_the_same_game_at_any_frame_rate() {
        let scene = format!("{FLOOR}{}{}", walker(0.0, 0.0), crates(8));
        let inputs = tour(300);
        let mut fixed = app(&scene);
        fixed.record();
        simulate(&mut fixed, inputs.iter().cloned());
        assert_eq!(fixed.game().steps, (1..=300).collect::<Vec<_>>());
        assert_ne!(bits(&fixed), bits(&app(&scene)));

        // Each input is there when its step is taken.
        let mut smooth = app(&scene);
        let mut frames = 0;
        while smooth.steps < 300 {
            let next = &inputs[smooth.steps as usize];
            // Only the frame that takes the step gets it; the ones before have
            // the same keys and nothing new.
            let input = if smooth.ahead - 1.0 / 144.0 < 0.0 {
                next.clone()
            } else {
                Input::default()
            };
            smooth.update(&input, 1.0 / 144.0);
            frames += 1;
        }
        assert!((715..=725).contains(&frames), "{frames}");
        assert_eq!(bits(&smooth), bits(&fixed));
        assert_eq!(smooth.report(), fixed.report());

        // Two steps per frame: the second keeps the keys, and nothing else.
        let recorded: Vec<Input> = fixed.recording().unwrap().inputs().collect();
        assert_eq!(recorded, inputs);
        let mut slow = app(&scene);
        slow.record();
        for input in inputs.iter().step_by(2) {
            slow.update(input, 1.0 / 30.0);
        }
        assert_eq!(slow.steps, 300);
        let recorded: Vec<Input> = slow.recording().unwrap().inputs().collect();
        assert_eq!(recorded[1].look_delta(), Vec2::ZERO);
        assert!(recorded[1].is_down(Action::Forward));
        let mut again = app(&scene);
        simulate(&mut again, recorded);
        assert_eq!(bits(&slow), bits(&again));
        assert_eq!(slow.report(), again.report());
    }

    #[test]
    fn a_tap_between_steps_counts_once() {
        let mut app = app(&format!("{FLOOR}{}", walker(0.0, 0.0)));
        app.update(&Input::default(), 0.001);
        assert_eq!(app.steps, 1);
        app.update(&Input::default().with_pressed(Action::Jump), 0.001);
        assert_eq!(app.steps, 1);
        app.update(&Input::default(), 0.05);
        assert_eq!(app.steps, 4);
        let sounds = app.report().sounds;
        let jump = SoundReport {
            step: 2,
            name: "jump",
            stopped: None,
        };
        assert_eq!(sounds, [jump]);
        // Not a time.
        app.update(&Input::default(), f32::NAN);
        app.update(&Input::default(), -1.0);
        assert_eq!(app.steps, 4);
    }

    #[test]
    fn looking_has_no_delay_and_walking_is_drawn_in_between() {
        let mut app = app(&format!("{FLOOR}{}", walker(0.0, 0.0)));
        let ahead = Input::default().with_held(Action::Forward);
        simulate(&mut app, std::iter::repeat_n(ahead.clone(), 30));
        let start = drawn(&app).camera.position.z;
        let look = ahead.with_look(Vec2::new(10.0, 20.0));
        app.update(&look, FIXED_DT / 4.0);
        let end = app.report().walker.unwrap().position[2];
        let quarter = start + (end - start) / 4.0;
        assert!((drawn(&app).camera.position.z - quarter).abs() < 2e-3);
        // A step used that movement; the next does not have one yet.
        let before = bits(&app);
        app.update(&look, FIXED_DT / 4.0);
        assert_eq!(app.steps, 31);
        assert_eq!(bits(&app), before);
        let camera = drawn(&app).camera;
        assert!((camera.yaw.to_degrees() + 2.0).abs() < 1e-3);
        assert!((camera.pitch.to_degrees() + 4.0).abs() < 1e-3);
        app.update(&Input::default(), FIXED_DT);
        let camera = drawn(&app).camera;
        assert!((camera.yaw.to_degrees() + 2.0).abs() < 1e-3);
    }

    #[test]
    fn looking_that_the_rules_deny_is_not_drawn() {
        let mut app = app(&format!("{FLOOR}{}", walker(0.0, 0.0)));
        app.game.staring = true;
        // Still, so both looks are zero, and then the mouse moves.
        simulate(&mut app, vec![Input::default(); 3]);
        let look = Input::default().with_look(Vec2::new(50.0, 50.0));
        let (before, steps) = (drawn(&app).camera, app.steps);
        app.update(&look, FIXED_DT / 4.0);
        app.update(&look, FIXED_DT / 4.0);
        assert_eq!(app.steps, steps + 1);
        let now = drawn(&app).camera;
        assert_eq!([now.yaw, now.pitch], [before.yaw, before.pitch]);
    }

    #[test]
    fn drawing_is_not_a_change() {
        type Moved = bevy_ecs::query::Changed<Transform>;
        let mut app = app(&format!("{FLOOR}{}", walker(0.0, 0.0)));
        simulate(&mut app, vec![Input::default(); 90]);
        app.update(&Input::default(), FIXED_DT / 4.0);
        // As if its eyes were still climbing a step.
        let entity = app.game.walker.unwrap();
        let world = app.scene.world_mut();
        world.get_mut::<WalkerState>(entity).unwrap().climb(0.1);
        world.clear_trackers();
        let yaw = drawn(&app).camera.yaw;
        let steps = app.steps;
        let look = Input::default().with_look(Vec2::new(50.0, 50.0));
        app.update(&look, FIXED_DT / 4.0);
        assert_eq!(app.steps, steps);
        assert_ne!(drawn(&app).camera.yaw, yaw);
        let world = app.scene.world_mut();
        let mut moved = world.query_filtered::<Entity, Moved>();
        assert_eq!(moved.iter(world).count(), 0);
    }

    #[test]
    fn sounds_stop_while_minimized() {
        let mut app = app(&format!("{FLOOR}{}", walker(0.0, 0.0)));
        simulate(&mut app, [Input::default()]);
        assert!(!app.audio.is_paused());
        app.window_minimized();
        assert!(app.audio.is_paused());
        simulate(&mut app, [Input::default()]);
        assert!(!app.audio.is_paused());
        // Losing the focus may have asked for a pause before that.
        app.window_minimized();
        simulate(&mut app, [Input::default().with_pressed(Action::Pause)]);
        assert!(app.audio.is_paused());
    }

    #[test]
    fn nothing_moves_while_paused_but_the_rules_go_on() {
        let mut app = app(&format!("{FLOOR}{}{}", walker(0.0, 0.0), crates(3)));
        let ahead = Input::default()
            .with_held(Action::Forward)
            .with_look(Vec2::new(5.0, 5.0));
        simulate(&mut app, std::iter::repeat_n(ahead.clone(), 10));
        assert_eq!(app.window_mode().cursor, CursorMode::Captured);
        let pause = ahead.clone().with_pressed(Action::Pause);
        simulate(&mut app, [pause.clone()]);
        assert!(app.report().paused);
        assert_eq!(app.window_mode().cursor, CursorMode::Free);
        let (paused, camera) = (bits(&app), drawn(&app).camera);
        for _ in 0..50 {
            app.update(&ahead, 0.007);
            let now = drawn(&app).camera;
            assert_eq!(now.position, camera.position);
            assert_eq!([now.yaw, now.pitch], [camera.yaw, camera.pitch]);
        }
        assert_eq!(bits(&app), paused);
        assert_eq!(app.game().steps.len() as u64, app.steps);
        assert!(app.steps > 25);

        // Leaving it does not turn the view, also between two steps.
        app.update(&pause, FIXED_DT);
        assert!(!app.report().paused);
        assert_ne!(bits(&app), paused);
        assert_eq!(drawn(&app).camera.yaw, camera.yaw);
        assert_eq!(drawn(&app).camera.pitch, camera.pitch);
        simulate(&mut app, [ahead]);
        assert_ne!(drawn(&app).camera.yaw, camera.yaw);
    }

    /// Switches the light with a jump, and keeps what it saw.
    #[derive(Default)]
    struct Lights(Option<(Lighting, bool)>);

    impl Game for Lights {
        fn start(&mut self, _: &mut Stage) -> Result<(), EngineError> {
            Ok(())
        }

        fn step(&mut self, stage: &mut Stage, input: &Input) {
            if input.pressed(Action::Jump) {
                *stage.lighting = match *stage.lighting {
                    Lighting::Baked => Lighting::Traced,
                    Lighting::Traced => Lighting::Baked,
                };
                *stage.resolution = Resolution::Performance;
                *stage.upscaler = Upscaler::Dlss;
            }
            self.0 = Some((*stage.lighting, stage.can_trace));
        }

        fn overlay(&self) -> Overlay {
            Overlay::default()
        }
    }

    #[test]
    fn the_rules_find_what_the_window_draws_with_and_may_change_it() {
        let text = format!("(version: 1, entities: [{FLOOR}])");
        let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
        let mut app = GameApp::open("Test", &document, Lights::default()).unwrap();
        simulate(&mut app, [Input::default()]);
        // Without a window there is no choice to keep, nor a GPU to blame.
        assert_eq!(app.game().0, Some((Lighting::Baked, true)));
        assert_eq!((app.lighting(), app.resolution()), (None, None));
        assert_eq!(app.upscaler(), None);

        let gpu = match Gpu::headless() {
            Ok(gpu) => gpu,
            Err(quilha_render::RenderError::NoAdapter { .. })
                if std::env::var("QUILHA_REQUIRE_GPU").is_err() =>
            {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let mut renderer = Renderer::new(&gpu, quilha_render::OffscreenTarget::FORMAT);
        renderer.set_lighting(Lighting::Traced);
        renderer.set_resolution(Resolution::Quality);
        app.load(&gpu, &mut renderer).unwrap();
        assert_eq!(app.lighting(), Some(Lighting::Traced));
        assert_eq!(app.resolution(), Some(Resolution::Quality));
        assert_eq!(app.upscaler(), Some(Upscaler::Own));
        simulate(&mut app, [Input::default()]);
        let can = rays::can_trace(gpu.no_ray_tracing());
        assert_eq!(app.game().0, Some((Lighting::Traced, can)));
        simulate(&mut app, [Input::default().with_pressed(Action::Jump)]);
        assert_eq!(app.lighting(), Some(Lighting::Baked));
        assert_eq!(app.resolution(), Some(Resolution::Performance));
        assert_eq!(app.upscaler(), Some(Upscaler::Dlss));
    }

    #[test]
    fn the_window_closes_only_when_the_game_says() {
        let mut app = app(&format!("{FLOOR}{}", walker(0.0, 0.0)));
        let mode = app.window_mode();
        assert!(!mode.quit && !mode.escape_closes);
        simulate(&mut app, [Input::default().with_pressed(Action::Confirm)]);
        assert!(app.window_mode().quit);
    }

    #[test]
    fn a_missing_entity_is_named() {
        let error = open(FLOOR).err().unwrap().to_string();
        assert!(
            error.contains("\"walker\"") && error.contains("add it"),
            "{error}"
        );
    }

    #[test]
    fn the_report_tells_where_everything_is() {
        let scene = format!(
            "{FLOOR}(id: \"rig\", components: [Transform(position: (5.0, 0.0, 0.0))]),
            (id: \"door\", parent: \"rig\", components: [
                Transform(position: (0.0, 1.0, 0.0), rotation: (0.0, 30.0, 0.0)),
                Body(Kinematic), BoxCollider(),
            ]),{}{}
            (id: \"ball\", components: [Transform(position: (1.0, 0.5, 0.0)), Body(Dynamic),
                BallCollider()]),",
            walker(0.0, 0.0),
            crates(1),
        );
        let mut app = app(&scene);
        let jump = Input::default()
            .with_pressed(Action::Jump)
            .with_look(Vec2::new(-100.0, -200.0));
        simulate(&mut app, [Input::default(), jump, Input::default()]);
        let report = app.report();
        let ids: Vec<&str> = report.entities.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["door", "crate-0", "ball"]);
        assert_eq!(report.entities[0].position, [5.0, 1.0, 0.0]);
        assert_eq!(report.entities[0].rotation, [0.0, 30.0, 0.0]);
        let walker = report.walker.as_ref().unwrap();
        assert_eq!((walker.yaw, walker.pitch), (10.0, 20.0));
        assert!(!walker.grounded && walker.position[1] > 0.1);
        assert_eq!(report.texts, ["3 steps"]);
        assert_eq!(drawn(&app).overlay, app.game().overlay());
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.starts_with(r#"{"step":3,"paused":false,"walker":{"id":"walker","#));
        assert!(
            json.ends_with(r#""sounds":[{"step":2,"name":"jump"}]}"#),
            "{json}"
        );
    }

    #[test]
    fn clips_go_on_with_the_steps_and_are_reported_by_name() {
        let folder = Folder::new("game");
        let document = folder.scene(&format!(
            "{FLOOR}{}(id: \"hero\", components: [Model(path: \"figure.glb\"), Animation()]),",
            walker(0.0, 0.0)
        ));
        let mut app = GameApp::open("Test", &document, Walks::default()).unwrap();
        let hero = app.scene.entity("hero").unwrap();
        let clip = |app: &GameApp<Walks>| app.report().animations[0].clip.clone();
        let clock = |app: &GameApp<Walks>| {
            let playing = app.scene.world().get::<Playing>(hero);
            format!("{playing:?}")
        };
        assert_eq!(clip(&app), "stand");
        app.scene
            .world_mut()
            .get_mut::<Animation>(hero)
            .unwrap()
            .clip = "bend".to_owned();
        simulate(&mut app, vec![Input::default(); 3]);
        assert_eq!(clip(&app), "bend");
        let playing = clock(&app);
        simulate(&mut app, [Input::default()]);
        assert_ne!(clock(&app), playing);
        simulate(&mut app, [Input::default().with_pressed(Action::Pause)]);
        let paused = clock(&app);
        simulate(&mut app, vec![Input::default(); 9]);
        assert_eq!(clock(&app), paused);
    }

    #[test]
    fn the_rules_see_what_physics_changed() {
        #[derive(Default)]
        struct Sees(usize);
        impl Game for Sees {
            fn start(&mut self, _: &mut Stage) -> Result<(), EngineError> {
                Ok(())
            }
            fn step(&mut self, stage: &mut Stage, _: &Input) {
                type Falls = bevy_ecs::query::Changed<Transform>;
                let mut changed = stage.world.query_filtered::<Entity, Falls>();
                self.0 = changed.iter(stage.world).count();
            }
            fn overlay(&self) -> Overlay {
                Overlay::default()
            }
        }
        let text = format!("(version: 1, entities: [{FLOOR}{}])", crates(1));
        let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
        let mut app = GameApp::open("Test", &document, Sees::default()).unwrap();
        simulate(&mut app, vec![Input::default(); 3]);
        assert_eq!(app.game().0, 1);
    }

    #[test]
    fn what_the_rules_move_is_drawn_in_between_and_a_cut_is_not() {
        struct Slides;
        impl Game for Slides {
            fn start(&mut self, _: &mut Stage) -> Result<(), EngineError> {
                Ok(())
            }
            fn step(&mut self, stage: &mut Stage, input: &Input) {
                let eye = stage.entity("eye").unwrap();
                stage.glide(eye);
                let far = input.is_down(Action::Jump);
                let mut place = stage.world.get_mut::<Transform>(eye).unwrap();
                place.position[0] += if far { 100.0 } else { 1.0 };
                if far {
                    stage.cut(eye);
                }
            }
            fn overlay(&self) -> Overlay {
                Overlay::default()
            }
        }
        let text = r#"(version: 1, entities: [(id: "eye", name: "Eye", components: [Transform(), Camera()])])"#;
        let document = Document::from_ron(text, "test.ron".as_ref()).unwrap();
        let mut app = GameApp::open("Slides", &document, Slides).unwrap();
        let x = |app: &GameApp<Slides>| match app.view() {
            View::Scene(scene) => scene.camera.position.x,
            _ => panic!("no scene"),
        };
        app.update(&Input::default(), FIXED_DT);
        assert_eq!(x(&app), 1.0);
        app.update(&Input::default(), FIXED_DT / 4.0);
        assert!((x(&app) - 1.25).abs() < 1e-3, "{}", x(&app));
        app.update(&Input::default(), FIXED_DT * 0.75);
        let far = Input::default().with_held(Action::Jump);
        app.update(&far, FIXED_DT / 4.0);
        assert!((x(&app) - 102.0).abs() < 1e-3, "{}", x(&app));
    }

    /// `cargo test -p quilha-engine --lib -- --ignored --nocapture cost`
    #[test]
    #[ignore = "measures time"]
    fn the_cost_of_a_step_with_20_bodies() {
        // Next to a kinematic body, a walker needs a copy of all bodies.
        for body in ["", "Body(Kinematic),"] {
            let floor = FLOOR.replace("BoxCollider", &format!("{body} BoxCollider"));
            let mut app = app(&format!("{floor}{}{}", walker(0.0, 0.0), crates(20)));
            let mut times: Vec<f64> = tour(600)
                .iter()
                .map(|input| {
                    let start = std::time::Instant::now();
                    app.update(input, FIXED_DT);
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            let at = |part: usize| times[times.len() * part / 100];
            println!(
                "update {body}: median {:.3} ms, p95 {:.3} ms, worst {:.3} ms",
                at(50),
                at(95),
                times[times.len() - 1]
            );
        }
    }
}
