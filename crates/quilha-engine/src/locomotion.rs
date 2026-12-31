//! Moves the bodies of characters by how they go: which of the clips of a
//! [`Locomotion`] show, how much of each, and where they are in their steps.
//!
//! [`advance`] looks at the walker once per step, and [`Moving::shown`] tells the
//! [`Poser`](crate::animation::Poser) what to mix. Nothing here changes where the
//! character is: it is only what is seen.

use std::path::Path;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::query::{With, Without};
use bevy_ecs::world::World;
use glam::Vec3;
use quilha_assets::{self as assets, Bones, Clip, Gait, Node, drift, gait, load_bones};

use crate::animation::find_clip;
use crate::character::{WalkerState, is_first_person};
use crate::gestures::Acting;
use crate::physics::matrix_above;
use crate::scene::{ClipFiles, Locomotion, Model, ModelFiles, Transform, Walker};

/// Meters per second below which a body stands.
const STILL: f32 = 0.05;
/// Below this, it does not turn: the way of something that slow says little.
const TURNS_FROM: f32 = 0.3;
/// Part of the way to where it goes, per second.
const TURNING: f32 = 12.0;
/// Times the pace of a clip that its steps may be hurried.
const HURRY: f32 = 2.0;
/// Seconds off the ground that are not a fall, as on the way down a step.
const GRACE: f32 = 0.1;
/// Meters per second of a jump, which is told at once.
const RISES: f32 = 0.5;

/// The places of the clips, as in [`Locomotion::clips`].
const IDLE: usize = 0;
const WALK: usize = 1;
const RUN: usize = 2;
const JUMP: usize = 3;
const FALL: usize = 4;
/// What takes the place of each clip that is not given.
const INSTEAD: [Option<usize>; 5] = [None, Some(RUN), Some(WALK), Some(FALL), Some(JUMP)];

/// A clip, and what it takes to walk with it.
#[derive(Debug, Clone)]
pub(crate) struct Part {
    /// As [`Locomotion::named`].
    pub text: String,
    pub duration: f32,
    /// Starts over at its end.
    pub repeats: bool,
    /// How far it takes the hips by itself, which is undone.
    drift: Vec3,
    gait: Option<Gait>,
}

impl Part {
    pub fn new(text: &str, clip: &Clip, nodes: &[Node], bones: &Bones) -> Self {
        Self {
            text: text.to_owned(),
            duration: clip.duration,
            repeats: true,
            drift: drift(clip, nodes, bones),
            gait: None,
        }
    }

    /// As `place` plays it.
    fn placed(place: usize, text: &str, clip: &Clip, nodes: &[Node], bones: &Bones) -> Self {
        let walks = place == WALK || place == RUN;
        Self {
            repeats: place != JUMP,
            gait: gait(clip, nodes, bones).filter(|_| walks),
            ..Self::new(text, clip, nodes, bones)
        }
    }

    /// What is shown of it, `time` seconds from its start.
    pub fn shown(&self, time: f32, weight: f32) -> Shown<'_> {
        let (file, clip) = Locomotion::named(&self.text);
        Shown {
            file,
            clip,
            time,
            weight,
            gone: if self.duration > 0.0 {
                self.drift * (time / self.duration)
            } else {
                Vec3::ZERO
            },
        }
    }

    /// Seconds of the clip after `time` of them.
    pub fn wrapped(&self, time: f64) -> f32 {
        let duration = f64::from(self.duration);
        if duration <= 0.0 {
            0.0
        } else if self.repeats {
            time.rem_euclid(duration) as f32
        } else {
            time.clamp(0.0, duration) as f32
        }
    }

    /// Seconds of the clip after `cycles`, of a step of each foot.
    fn stepped(&self, cycles: f64) -> f32 {
        let (phase, count) = self
            .gait
            .map_or((0.0, 1.0), |gait| (gait.phase, gait.cycles as f32));
        // The clip starts in `phase`, so that cycle comes at its start.
        let part = (cycles - f64::from(phase)).rem_euclid(f64::from(count)) as f32 / count;
        self.duration * part
    }

    /// Speed in the model, meters of a cycle and cycles per second. Without steps
    /// to measure, `speed` is the one given, and nothing says how far a cycle goes.
    fn pace(&self, speed: f32) -> Pace {
        match self.gait {
            Some(gait) => Pace {
                speed: gait.speed,
                stride: Some(gait.stride),
                cadence: gait.speed / gait.stride,
            },
            None => Pace {
                speed,
                stride: None,
                cadence: if self.duration > 0.0 {
                    1.0 / self.duration
                } else {
                    0.0
                },
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Pace {
    speed: f32,
    stride: Option<f32>,
    cadence: f32,
}

/// Where a body is in what it does.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Moment {
    /// Seconds, for standing.
    time: f64,
    /// Cycles of its steps.
    cycles: f64,
    /// Seconds since it left the ground.
    flight: f64,
    /// From standing (0) to walking or running (1).
    going: f32,
    /// From walking to running.
    running: f32,
    /// From the ground to the air.
    air: f32,
    /// From going up to falling.
    falling: f32,
    /// Where it faces, in radians around Y from `-Z`, in the world.
    yaw: f32,
}

impl Moment {
    fn between(&self, next: &Self, alpha: f32) -> Self {
        let wide = |a: f64, b: f64| a + (b - a) * f64::from(alpha);
        let mix = |a: f32, b: f32| a + (b - a) * alpha;
        Self {
            time: wide(self.time, next.time),
            cycles: wide(self.cycles, next.cycles),
            flight: wide(self.flight, next.flight),
            going: mix(self.going, next.going),
            running: mix(self.running, next.running),
            air: mix(self.air, next.air),
            falling: mix(self.falling, next.falling),
            yaw: self.yaw + turn_to(self.yaw, next.yaw) * alpha,
        }
    }
}

/// What a [`Locomotion`] is showing.
#[derive(Component, Debug)]
pub(crate) struct Moving {
    /// Made of these.
    of: Locomotion,
    model: String,
    parts: [Option<Part>; 5],
    before: Moment,
    now: Moment,
    /// Off the ground, and for how long.
    flying: bool,
    off: f32,
    /// Faces where the walker looks, whatever `of` says.
    bound: bool,
}

/// A clip to mix, from the last step or between it and the one before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shown<'a> {
    pub file: &'a str,
    pub clip: &'a str,
    /// Seconds.
    pub time: f32,
    /// All of them add up to 1.
    pub weight: f32,
    /// How far from its place the clip has the body.
    pub gone: Vec3,
}

/// How a walker goes.
#[derive(Debug, Clone, Copy, Default)]
struct Way {
    /// Meters per second.
    velocity: Vec3,
    grounded: bool,
    /// Where the walker looks, horizontally.
    ahead: Vec3,
    /// Meters of the world in one of the model.
    scale: f32,
    /// What the walker walks and runs at, for clips that do not tell.
    speeds: [f32; 2],
    sight: Sight,
}

/// What makes a body that turns to where it goes look elsewhere.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Sight {
    #[default]
    Free,
    /// It strikes or guards, which it does toward where the walker looks.
    Aims,
    /// The player looks through its eyes.
    First,
}

impl Moving {
    fn new(
        model: &str,
        of: &Locomotion,
        nodes: &[Node],
        bones: &Bones,
        clip: impl Fn(&str) -> Option<Clip>,
    ) -> Self {
        let clips = of.clips();
        let parts = std::array::from_fn(|place| {
            let own = Some(place).filter(|&place| !clips[place].1.is_empty());
            let other = INSTEAD[place].filter(|&other| !clips[other].1.is_empty());
            // One in the place of another is played as it would be there.
            let used = own.or(other)?;
            let text = clips[used].1;
            // One that is not there is told where the files are read.
            Some(Part::placed(used, text, &clip(text)?, nodes, bones))
        });
        Self {
            of: of.clone(),
            model: model.to_owned(),
            parts,
            before: Moment::default(),
            now: Moment::default(),
            flying: false,
            off: 0.0,
            bound: false,
        }
    }

    /// Starts a step that may not move it, as
    /// [`Playing::hold`](crate::animation::Playing::hold).
    pub fn hold(&mut self) {
        self.before = self.now;
    }

    fn step(&mut self, way: &Way, dt: f32) {
        self.before = self.now;
        let now = &mut self.now;
        let level = way.velocity.with_y(0.0);
        let meters = level.length();
        let (mut speed, mut sign) = (meters / way.scale, 1.0);
        self.bound = !self.of.turn || way.sight == Sight::First;
        if self.bound {
            now.yaw = yaw_of(way.ahead);
        } else if way.sight == Sight::Aims {
            now.yaw += turn_to(now.yaw, yaw_of(way.ahead)) * (TURNING * dt).min(1.0);
        } else if meters > TURNS_FROM {
            now.yaw += turn_to(now.yaw, yaw_of(level)) * (TURNING * dt).min(1.0);
        }
        // Sideways, it goes ahead.
        let ahead = self.bound || way.sight == Sight::Aims;
        if ahead && level.dot(way.ahead) < -0.3 * meters {
            sign = -1.0;
        }
        if meters < STILL {
            speed = 0.0;
        }

        // A part of the time to change, for most of the change.
        let rate = |times: f32| {
            if self.of.fade > 0.0 {
                (times * dt / self.of.fade).min(1.0)
            } else {
                1.0
            }
        };
        let pace = |place: usize, speed: f32| {
            let part: Option<&Part> = self.parts[place].as_ref();
            part.map(|part| part.pace(speed / way.scale))
        };
        if let (Some(walk), Some(run)) = (pace(WALK, way.speeds[0]), pace(RUN, way.speeds[1])) {
            // Between standing and walking, both the steps and their pace grow.
            let going = (speed / walk.speed.max(1e-3)).min(1.0).sqrt();
            let running = if run.speed > walk.speed * 1.05 {
                ((speed - walk.speed) / (run.speed - walk.speed)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            now.going += (going - now.going) * rate(3.0);
            now.running += (running - now.running) * rate(3.0);
            let mix = |walk: f32, run: f32| walk + (run - walk) * now.running;
            let cadence = mix(walk.cadence, run.cadence);
            let pace = match (walk.stride, run.stride) {
                (Some(walk), Some(run)) => {
                    // What is seen of a step is as long as `going` lets it be.
                    let stride = mix(walk, run) * now.going;
                    (speed / stride.max(1e-3)).min(cadence * HURRY)
                }
                _ if speed > 0.0 => cadence,
                _ => 0.0,
            };
            now.cycles += f64::from(pace * sign * dt);
        }
        now.time += f64::from(dt);

        let rises = way.velocity.y > RISES;
        self.off = if way.grounded { 0.0 } else { self.off + dt };
        let flies = !way.grounded && (self.flying || rises || self.off > GRACE);
        if flies && !self.flying {
            // From here on, and not from the last flight.
            let falling = if way.velocity.y > 0.0 { 0.0 } else { 1.0 };
            for moment in [&mut self.before, &mut *now] {
                (moment.flight, moment.falling) = (0.0, falling);
            }
        }
        self.flying = flies;
        let toward = |value: f32, there: bool| {
            let way = if there { 1.0 } else { -1.0 };
            (value + way * rate(1.0)).clamp(0.0, 1.0)
        };
        if self.parts[JUMP].is_some() {
            now.air = toward(now.air, flies);
        }
        if flies {
            now.flight += f64::from(dt);
            now.falling = toward(now.falling, way.velocity.y <= 0.0);
        }
    }

    /// The clips to mix, `alpha` of the way from the step before the last one (0)
    /// to the last one (1).
    pub fn shown(&self, alpha: f32) -> impl Iterator<Item = Shown<'_>> {
        let moment = self.before.between(&self.now, alpha);
        let ground = 1.0 - moment.air;
        // Without clips of walking, it stands.
        let going = if self.parts[WALK].is_some() {
            moment.going * ground
        } else {
            0.0
        };
        let weights = [
            ground - going,
            going * (1.0 - moment.running),
            going * moment.running,
            moment.air * (1.0 - moment.falling),
            moment.air * moment.falling,
        ];
        let parts = self.parts.iter().zip(weights).enumerate();
        parts.filter_map(move |(place, (part, weight))| {
            let part = part.as_ref().filter(|_| weight > 0.0)?;
            let time = match place {
                IDLE => part.wrapped(moment.time),
                WALK | RUN => part.stepped(moment.cycles),
                _ => part.wrapped(moment.flight),
            };
            Some(part.shown(time, weight))
        })
    }

    /// Where it faces in the world, horizontally, if that is not where its walker
    /// looks.
    pub fn facing(&self, alpha: f32) -> Option<Vec3> {
        let yaw = self.before.between(&self.now, alpha).yaw;
        let (sin, cos) = yaw.sin_cos();
        (!self.bound).then(|| Vec3::new(-sin, 0.0, -cos))
    }

    /// The clip that shows the most, for reports.
    pub fn most(&self) -> Option<Shown<'_>> {
        self.shown(1.0).max_by(|a, b| a.weight.total_cmp(&b.weight))
    }
}

/// Radians around Y from `-Z` to a horizontal `way`.
fn yaw_of(way: Vec3) -> f32 {
    (-way.x).atan2(-way.z)
}

/// The short way from an angle to another, in radians.
fn turn_to(from: f32, to: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (to - from + PI).rem_euclid(TAU) - PI
}

/// The nearest [`Walker`], of the entity or above it.
pub(crate) fn walker_of(world: &World, entity: Entity) -> Option<Entity> {
    let mut next = Some(entity);
    while let Some(entity) = next {
        if world.get::<Walker>(entity).is_some() {
            return Some(entity);
        }
        next = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    None
}

/// Where the walker of `entity` looks now, horizontally and of unit length.
pub(crate) fn walker_ahead(world: &World, entity: Entity) -> Option<Vec3> {
    let walker = walker_of(world, entity)?;
    let matrix = matrix_above(world, walker) * world.get::<Transform>(walker)?.matrix();
    let ahead = matrix.transform_vector3(Vec3::NEG_Z).with_y(0.0);
    ahead.try_normalize()
}

/// How fast a walker goes and whether it is on the ground.
pub(crate) fn pace_of(world: &World, walker: Option<Entity>) -> (Vec3, bool) {
    let state = walker.and_then(|walker| world.get::<WalkerState>(walker));
    // A game may have written it.
    let velocity = state
        // Else it would walk in place while the rules hold it, as in a conversation.
        .filter(|state| state.walked)
        .map(|state| state.velocity)
        .filter(|velocity| velocity.is_finite());
    // Where nobody walks, as outside of a game, it stands.
    let grounded = state.is_none_or(|state| state.grounded);
    (velocity.unwrap_or_default(), grounded)
}

fn way_of(world: &World, entity: Entity) -> Way {
    let local = world.get::<Transform>(entity);
    let matrix = matrix_above(world, entity) * local.map(Transform::matrix).unwrap_or_default();
    let walker = walker_of(world, entity);
    let (velocity, grounded) = pace_of(world, walker);
    let speeds = walker.and_then(|walker| world.get::<Walker>(walker));
    let speeds = speeds.map_or([1.0, 2.0], |walker| {
        [walker.speed, walker.speed * walker.run]
    });
    let acts = world.get::<Acting>(entity).is_some_and(Acting::is_busy);
    let sight = if walker.is_some_and(|walker| is_first_person(world, walker)) {
        Sight::First
    } else if acts {
        Sight::Aims
    } else {
        Sight::Free
    };
    Way {
        velocity,
        grounded,
        sight,
        ahead: walker_ahead(world, entity).unwrap_or(Vec3::NEG_Z),
        scale: matrix.transform_vector3(Vec3::Y).length().max(1e-3),
        speeds,
    }
}

/// Where the clips of a scene are.
pub(crate) struct Library<'a> {
    pub folder: &'a Path,
    pub files: &'a ModelFiles,
    pub moves: &'a ClipFiles,
}

/// What a model has to move with.
pub(crate) struct Body<'a> {
    pub nodes: &'a [Node],
    pub bones: Bones,
    path: &'a str,
    file: &'a assets::Model,
    moves: &'a ClipFiles,
}

impl Library<'_> {
    /// Whether the model in `path` is read and has a skeleton.
    pub fn bends(&self, path: &str) -> bool {
        let file = self.files.get(path);
        file.is_some_and(|file| !file.skins.is_empty())
    }

    pub fn body<'a>(&'a self, path: &'a str) -> Option<Body<'a>> {
        let file = self.files.get(path)?;
        // One with a broken map was already refused by whoever drew it.
        let bones = load_bones(&self.folder.join(path), &file.nodes)
            .unwrap_or_else(|_| Bones::recognize(&file.nodes));
        Some(Body {
            nodes: &file.nodes,
            bones,
            path,
            file,
            moves: self.moves,
        })
    }
}

impl Body<'_> {
    /// Written as [`Locomotion::named`].
    pub fn clip(&self, text: &str) -> Option<&Clip> {
        let (from, name) = Locomotion::named(text);
        let clips = if from.is_empty() {
            &self.file.clips[..]
        } else {
            let key = (self.path.to_owned(), from.to_owned());
            &**self.moves.get(&key)?
        };
        find_clip(clips, name)
    }
}

/// Moves every [`Locomotion`] by `dt` seconds. The clips of `from` are measured
/// the first time, and again if the component changes.
pub(crate) fn advance(world: &mut World, from: &Library<'_>, dt: f32) {
    let mut stopped = world.query_filtered::<Entity, (With<Moving>, Without<Locomotion>)>();
    let stopped: Vec<Entity> = stopped.iter(world).collect();
    for entity in stopped {
        world.entity_mut(entity).remove::<Moving>();
    }
    let mut bodies = world.query::<(Entity, &Model, &Locomotion, Option<&Moving>)>();
    let mut entities = Vec::new();
    let mut made = Vec::new();
    for (entity, model, locomotion, moving) in bodies.iter(world) {
        if !from.bends(&model.path) {
            continue;
        }
        entities.push(entity);
        if moving.is_some_and(|moving| moving.of == *locomotion && moving.model == model.path) {
            continue;
        }
        let Some(body) = from.body(&model.path) else {
            continue;
        };
        let new = Moving::new(&model.path, locomotion, body.nodes, &body.bones, |text| {
            body.clip(text).cloned()
        });
        made.push((entity, new));
    }
    for (entity, mut new) in made {
        // It goes on from what it was doing.
        if let Some(old) = world.get::<Moving>(entity) {
            (new.now, new.flying, new.off) = (old.now, old.flying, old.off);
        } else if let Some(ahead) = walker_ahead(world, entity) {
            new.now.yaw = yaw_of(ahead);
        }
        world.entity_mut(entity).insert(new);
    }
    for entity in entities {
        let way = way_of(world, entity);
        if let Some(mut moving) = world.get_mut::<Moving>(entity) {
            moving.step(&way, dt);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;

    use glam::Mat4;
    use quilha_assets::{Channel, Placement, Skin, Values};
    use quilha_core::FIXED_DT;

    use super::*;
    use crate::animation::tests::Folder;
    use crate::animation::{Poser, Rig};
    use crate::game::tests::{FLOOR, Walks, walker};
    use crate::scene::{Document, spawn};
    use crate::{Action, GameApp, Input, simulate};

    /// The feet, among the nodes of [`body`].
    const FEET: [usize; 2] = [3, 6];
    const SIDE: f32 = 0.1;

    /// Legs of 1 m that look at `+Z`, and a hand 1.2 m up. The clips are `idle`,
    /// with the feet together, `walk` at 1.4 m/s with two cycles in it, `run` at 4
    /// m/s, which starts with the other foot, and `jump` and `fall`, that lift the
    /// feet by 0.3 and 0.1 m.
    pub(crate) fn body() -> quilha_assets::Model {
        let node = |name: &str, parent, place: [f32; 3]| Node {
            name: name.to_owned(),
            parent,
            rest: Placement {
                translation: Vec3::from(place),
                ..Placement::IDENTITY
            },
        };
        let nodes = vec![
            node("Hips", None, [0.0, 1.0, 0.0]),
            node("LeftUpperLeg", Some(0), [SIDE, 0.0, 0.0]),
            node("LeftLowerLeg", Some(1), [0.0, -0.5, 0.0]),
            node("LeftFoot", Some(2), [0.0, -0.5, 0.0]),
            node("RightUpperLeg", Some(0), [-SIDE, 0.0, 0.0]),
            node("RightLowerLeg", Some(4), [0.0, -0.5, 0.0]),
            node("RightFoot", Some(5), [0.0, -0.5, 0.0]),
            node("mixamorig:RightHand", Some(0), [-0.4, 0.2, 0.0]),
        ];
        let still = |name: &str, lift: f32| Clip {
            name: name.to_owned(),
            duration: 1.0,
            channels: FEET
                .map(|node| Channel {
                    node,
                    times: vec![0.0],
                    values: Values::Translation(vec![Vec3::new(0.0, -0.5 + lift, 0.0)]),
                    steps: false,
                })
                .into(),
        };
        let clips = vec![
            still("idle", 0.0),
            steps("walk", 1.4, 1.0, 2, 0.0),
            steps("run", 4.0, 0.6, 1, 0.5),
            still("jump", 0.3),
            still("fall", 0.1),
        ];
        quilha_assets::Model {
            nodes,
            skins: vec![Skin {
                joints: vec![0],
                inverse_binds: vec![Mat4::IDENTITY],
            }],
            clips,
            ..Default::default()
        }
    }

    /// Each foot is half of the cycle on the ground, going back.
    fn steps(name: &str, speed: f32, cycle: f32, cycles: usize, start: f32) -> Clip {
        const KEYS: usize = 60;
        let keys = KEYS * cycles;
        let reach = speed * cycle / 2.0;
        let foot = |node, late: f32| {
            let place = |key: usize| {
                let part = (key as f32 / KEYS as f32 + start + late).rem_euclid(1.0);
                let (z, lift) = if part < 0.5 {
                    (reach * (0.5 - 2.0 * part), 0.0)
                } else {
                    let up = (part - 0.5) * 2.0;
                    (reach * (up - 0.5), 0.2 * (up * std::f32::consts::PI).sin())
                };
                Vec3::new(0.0, -0.5 + lift, z)
            };
            Channel {
                node,
                times: (0..=keys)
                    .map(|key| key as f32 * cycle / KEYS as f32)
                    .collect(),
                values: Values::Translation((0..=keys).map(place).collect()),
                steps: false,
            }
        };
        Clip {
            name: name.to_owned(),
            duration: cycle * cycles as f32,
            channels: vec![foot(FEET[0], 0.0), foot(FEET[1], 0.5)],
        }
    }

    /// A [`body`] that is told how it goes, with no rules nor physics.
    struct Stand {
        world: World,
        body: Entity,
        walker: Entity,
        files: ModelFiles,
        rig: Rig,
    }

    impl Stand {
        fn new(locomotion: &str) -> Self {
            let text = format!(
                "(version: 1, entities: [(id: \"walker\", components: [Walker()]), \
                 (id: \"body\", parent: \"walker\", components: [Model(path: \"body.glb\"), \
                 Locomotion({locomotion})])])"
            );
            let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
            let mut world = World::new();
            let ids: HashMap<String, Entity> = spawn(&mut world, document.entities());
            let model = body();
            Self {
                world,
                body: ids["body"],
                walker: ids["walker"],
                rig: Rig::of(&model).unwrap(),
                files: ModelFiles::from([("body.glb".to_owned(), model)]),
            }
        }

        fn all() -> Self {
            Self::new(
                r#"idle: "idle", walk: "walk", run: "run", jump: "jump", fall: "fall", fade: 0.1"#,
            )
        }

        fn step(&mut self, velocity: Vec3, grounded: bool) {
            let mut state = WalkerState::default();
            state.velocity = velocity;
            state.walked = true;
            state.grounded = grounded;
            self.world.entity_mut(self.walker).insert(state);
            let moves = ClipFiles::new();
            let from = Library {
                folder: "".as_ref(),
                files: &self.files,
                moves: &moves,
            };
            advance(&mut self.world, &from, FIXED_DT);
        }

        fn steps(&mut self, count: usize, velocity: Vec3, grounded: bool) {
            for _ in 0..count {
                self.step(velocity, grounded);
            }
        }

        /// Where the feet are, from the walker.
        fn feet(&self) -> [Vec3; 2] {
            let mut poser = Poser::default();
            poser.pose(&self.rig, &self.world, self.body, Mat4::IDENTITY, 1.0);
            FEET.map(|foot| poser.node(foot).w_axis.truncate())
        }

        fn most(&self) -> &str {
            self.world
                .get::<Moving>(self.body)
                .unwrap()
                .most()
                .unwrap()
                .clip
        }
    }

    /// The most that a foot on the ground moves over it in a second, in meters.
    fn slide(stand: &mut Stand, velocity: Vec3) -> f32 {
        let mut most: f32 = 0.0;
        for _ in 0..240 {
            let before = stand.feet();
            stand.step(velocity, true);
            for (before, after) in before.into_iter().zip(stand.feet()) {
                if before.y.max(after.y) < 1e-4 {
                    let over = velocity * FIXED_DT + after - before;
                    most = most.max(over.with_y(0.0).length() / FIXED_DT);
                }
            }
        }
        most
    }

    #[test]
    fn no_foot_slides_at_any_pace() {
        for speed in [0.4, 0.9, 1.4, 2.0, 3.0, 4.0, 5.0] {
            let mut stand = Stand::all();
            let velocity = Vec3::NEG_Z * speed;
            stand.steps(120, velocity, true);
            let slide = slide(&mut stand, velocity);
            assert!(slide < 0.06 * speed + 0.02, "{slide} m/s at {speed} m/s");
        }
    }

    /// A model twice as large takes steps twice as long.
    #[test]
    fn the_size_of_the_body_counts() {
        let mut stand = Stand::all();
        let mut place = stand.world.get_mut::<Transform>(stand.body).unwrap();
        place.scale = [2.0; 3];
        stand.steps(120, Vec3::NEG_Z * 2.8, true);
        assert_eq!(stand.most(), "walk");
        let moving = stand.world.get::<Moving>(stand.body).unwrap();
        assert!(moving.now.running < 0.01, "{:?}", moving.now);
        let pace = (moving.now.cycles - moving.before.cycles) as f32 / FIXED_DT;
        assert!((pace - 1.0).abs() < 0.03, "{pace} cycles per second");
    }

    #[test]
    fn it_faces_where_it_goes_and_stays_there() {
        let mut stand = Stand::all();
        // The left foot is to the left of where it looks.
        let left = |stand: &Stand| {
            let [left, right] = stand.feet();
            (left - right).with_y(0.0).normalize()
        };
        stand.steps(60, Vec3::ZERO, true);
        assert!(left(&stand).abs_diff_eq(Vec3::NEG_X, 1e-3));
        stand.steps(90, Vec3::X * 1.4, true);
        stand.steps(90, Vec3::ZERO, true);
        assert!(
            left(&stand).abs_diff_eq(Vec3::NEG_Z, 0.02),
            "{}",
            left(&stand)
        );
    }

    #[test]
    fn without_turning_it_walks_backwards_and_does_not_slide() {
        let clips = r#"idle: "idle", walk: "walk", run: "run", turn: false"#;
        let mut stand = Stand::new(clips);
        let velocity = Vec3::Z * 1.4;
        stand.steps(120, velocity, true);
        let moving = stand.world.get::<Moving>(stand.body).unwrap();
        assert!(moving.now.cycles < moving.before.cycles);
        let slide = slide(&mut stand, velocity);
        assert!(slide < 0.1, "{slide}");
        // It still looks where the walker does.
        let [left, right] = stand.feet();
        assert!(left.x < right.x);
    }

    #[test]
    fn it_jumps_falls_and_lands() {
        let mut stand = Stand::all();
        stand.steps(30, Vec3::ZERO, true);
        assert_eq!(stand.most(), "idle");
        stand.steps(12, Vec3::Y * 4.0, false);
        assert_eq!(stand.most(), "jump");
        assert!((stand.feet()[0].y - 0.3).abs() < 1e-3);
        stand.steps(12, Vec3::Y * -2.0, false);
        assert_eq!(stand.most(), "fall");
        stand.steps(12, Vec3::ZERO, true);
        assert_eq!(stand.most(), "idle");
        assert!(stand.feet()[0].y.abs() < 1e-3);

        // Going down a step is not a fall, but going over an edge is.
        stand.steps(4, Vec3::Y * -0.5, false);
        assert_eq!(stand.most(), "idle");
        stand.steps(20, Vec3::Y * -3.0, false);
        assert_eq!(stand.most(), "fall");
    }

    #[test]
    fn what_is_missing_is_made_up_for() {
        let ahead = Vec3::NEG_Z * 4.0;
        let mut stand = Stand::new(r#"idle: "idle", walk: "walk""#);
        stand.steps(60, ahead, true);
        assert_eq!(stand.most(), "walk");
        // Without clips for the air, the ground goes on.
        stand.steps(60, ahead - Vec3::Y * 3.0, false);
        assert_eq!(stand.most(), "walk");
        let mut stand = Stand::new(r#"idle: "idle", jump: "jump""#);
        stand.steps(60, ahead, true);
        assert_eq!(stand.most(), "idle");
        stand.steps(60, Vec3::Y * -3.0, false);
        assert_eq!(stand.most(), "jump");
        // Nothing at all, or a name that is not there, leaves it at rest.
        for clips in ["", r#"idle: "sleep""#] {
            let mut stand = Stand::new(clips);
            stand.steps(60, ahead, true);
            assert!(stand.feet().iter().all(|foot| foot.y.abs() < 1e-5));
        }
    }

    #[test]
    fn changing_a_clip_goes_on_from_where_it_was() {
        let mut stand = Stand::all();
        stand.steps(100, Vec3::X * 1.4, true);
        let yaw = |stand: &Stand| stand.world.get::<Moving>(stand.body).unwrap().now.yaw;
        let before = yaw(&stand);
        let mut locomotion = stand.world.get_mut::<Locomotion>(stand.body).unwrap();
        locomotion.walk = "run".to_owned();
        stand.step(Vec3::X * 1.4, true);
        assert!((yaw(&stand) - before).abs() < 0.01);
        assert_eq!(stand.most(), "run");
        stand.world.entity_mut(stand.body).remove::<Locomotion>();
        stand.step(Vec3::ZERO, true);
        assert!(stand.world.get::<Moving>(stand.body).is_none());
    }

    #[test]
    fn the_same_way_gives_the_same_poses() {
        let run = || {
            let mut stand = Stand::all();
            for step in 0..200 {
                let speed = (step % 50) as f32 * 0.1;
                let way = Vec3::new(speed, 0.0, -speed * 0.5);
                stand.step(way, step % 70 < 60);
            }
            stand.feet().map(|foot| foot.to_array().map(f32::to_bits))
        };
        assert_eq!(run(), run());
    }

    /// With the walker, the physics and the files of a game.
    #[test]
    fn a_scene_without_rules_of_its_own_moves_its_character() {
        let folder = Folder::new("locomotion");
        folder.write_moves("hop");
        let document = folder.scene(&format!(
            "{FLOOR}{}(id: \"body\", parent: \"walker\", components: [\
             Model(path: \"figure.glb\"), \
             Locomotion(idle: \"stand\", walk: \"bend\", jump: \"moves.clip\", fade: 0.05)]),",
            walker(0.0, 0.0)
        ));
        let mut app = GameApp::open("Test", &document, Walks::default()).unwrap();
        let clip = |app: &GameApp<Walks>| {
            let report = app.report();
            assert_eq!(report.animations[0].id, "body");
            report.animations[0].clip.clone()
        };
        simulate(&mut app, vec![Input::default(); 30]);
        assert_eq!(clip(&app), "stand");
        simulate(
            &mut app,
            vec![Input::default().with_held(Action::Forward); 60],
        );
        assert_eq!(clip(&app), "bend");
        simulate(&mut app, [Input::default().with_pressed(Action::Jump)]);
        simulate(&mut app, vec![Input::default(); 8]);
        assert_eq!(clip(&app), "hop");
        simulate(&mut app, vec![Input::default(); 120]);
        assert_eq!(clip(&app), "stand");
    }
}
