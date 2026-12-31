//! What the mouse buttons do with the body of a character: a strike, played once,
//! and a pose kept while the button is held. See [`Gestures`].
//!
//! [`advance`] looks once per step at what the player asked the walker for. What it
//! finds is shown over the [`Moving`](crate::locomotion::Moving) of the body, and
//! the strike pushes what is ahead of the walker when it hits.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, With, Without};
use bevy_ecs::world::World;
use quilha_assets::{Clip, Values};

use crate::Physics;
use crate::character::{WalkerState, is_first_person};
use crate::locomotion::{Body, Library, Part, Shown, pace_of, walker_ahead, walker_of};
use crate::physics::{Blow, matrix_above};
use crate::scene::{Gestures, Locomotion, Model, Transform, Walker};

/// Seconds for a strike to take over the body, and to let go of it.
const ATTACK_IN: f32 = 0.08;
const ATTACK_OUT: f32 = 0.2;
/// Seconds a strike lasts at least, or nobody would see it.
const ATTACK: f32 = 0.3;
/// Seconds to take a pose and to leave it.
const GUARD: f32 = 0.18;
/// Seconds for the legs to go from standing in the pose to walking.
const LEGS: f32 = 0.2;
/// Meters per second from which the legs walk instead.
const WALKS_FROM: f32 = 0.3;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Moment {
    /// Seconds of the strike.
    attacked: f32,
    /// How much of each shows.
    attack: f32,
    guarded: f32,
    guard: f32,
    /// How much of them the legs show, too.
    legs: f32,
}

impl Moment {
    fn between(&self, next: &Self, alpha: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * alpha;
        Self {
            attacked: mix(self.attacked, next.attacked),
            attack: mix(self.attack, next.attack),
            guarded: mix(self.guarded, next.guarded),
            guard: mix(self.guard, next.guard),
            legs: mix(self.legs, next.legs),
        }
    }
}

/// What [`Gestures`] are showing.
#[derive(Component, Debug)]
pub(crate) struct Acting {
    /// Made of these.
    of: Gestures,
    model: String,
    attack: Option<Part>,
    guard: Option<Part>,
    before: Moment,
    now: Moment,
    attacking: bool,
    guarding: bool,
}

/// What the player asks for in a step.
#[derive(Debug, Clone, Copy, Default)]
struct Ask {
    attack: bool,
    guard: bool,
    stands: bool,
}

impl Acting {
    fn new(model: &str, of: &Gestures, body: &Body<'_>) -> Self {
        let part = |text: &str, may_repeat: bool| {
            let clip = body.clip(text).filter(|_| !text.is_empty())?;
            let mut part = Part::new(text, clip, body.nodes, &body.bones);
            part.repeats = may_repeat && ends_as_it_starts(clip);
            Some(part)
        };
        Self {
            attack: part(&of.attack, false),
            // Any other is taken once, and kept as it ends.
            guard: part(&of.guard, true),
            of: of.clone(),
            model: model.to_owned(),
            before: Moment::default(),
            now: Moment::default(),
            attacking: false,
            guarding: false,
        }
    }

    /// Whether the body strikes or guards.
    pub fn is_busy(&self) -> bool {
        self.attacking || self.guarding
    }

    /// Returns whether the strike hits in this step.
    fn step(&mut self, ask: Ask, dt: f32) -> bool {
        self.before = self.now;
        let now = &mut self.now;
        if ask.attack && !self.attacking && self.attack.is_some() {
            self.attacking = true;
            now.attacked = 0.0;
            self.before.attacked = 0.0;
            if now.attack == 0.0 && now.guard == 0.0 {
                // Nothing of it shows yet, so there is nothing to pass from.
                now.legs = if ask.stands { 1.0 } else { 0.0 };
                self.before.legs = now.legs;
            }
        }
        self.guarding = ask.guard && self.guard.is_some();
        if self.guarding && now.guard == 0.0 {
            now.guarded = 0.0;
            self.before.guarded = 0.0;
        }

        let toward = |value: f32, there: bool, seconds: f32| {
            let way = if there { 1.0 } else { -1.0 };
            (value + way * dt / seconds).clamp(0.0, 1.0)
        };
        let mut hits = false;
        let mut leaves = true;
        if let Some(attack) = self.attack.as_ref().filter(|_| self.attacking) {
            let last = now.attacked;
            now.attacked += dt;
            let lasts = attack.duration.max(ATTACK);
            let moment = (self.of.moment * lasts).max(f32::MIN_POSITIVE);
            hits = last < moment && now.attacked >= moment;
            leaves = now.attacked > lasts - ATTACK_OUT;
            self.attacking = now.attacked < lasts;
        }
        let seconds = if leaves { ATTACK_OUT } else { ATTACK_IN };
        now.attack = toward(now.attack, !leaves, seconds);
        now.guarded += dt;
        now.guard = toward(now.guard, self.guarding, GUARD);
        now.legs = toward(now.legs, ask.stands, LEGS);
        hits
    }

    /// The clips that cover the body, in order, and how much of each the legs
    /// take. `alpha` as in [`Moving::shown`](crate::locomotion::Moving::shown).
    pub fn shown(&self, alpha: f32) -> impl Iterator<Item = (Shown<'_>, f32)> {
        let moment = self.before.between(&self.now, alpha);
        let parts = [
            (&self.guard, moment.guarded, moment.guard),
            (&self.attack, moment.attacked, moment.attack),
        ];
        parts.into_iter().filter_map(move |(part, time, weight)| {
            let part = part.as_ref().filter(|_| weight > 0.0)?;
            let time = part.wrapped(f64::from(time));
            Some((part.shown(time, weight), moment.legs))
        })
    }
}

/// Whether nothing jumps when the clip starts over.
fn ends_as_it_starts(clip: &Clip) -> bool {
    clip.channels.iter().all(|channel| match &channel.values {
        Values::Rotation(turns) => match (turns.first(), turns.last()) {
            (Some(first), Some(last)) => first.angle_between(*last) < 0.02,
            _ => true,
        },
        // Where the hips end is where it walked to.
        _ => true,
    })
}

/// Starts a step in which nothing may move, as
/// [`Moving::hold`](crate::locomotion::Moving::hold).
pub(crate) fn hold(world: &mut World) {
    for mut acting in world.query::<&mut Acting>().iter_mut(world) {
        acting.before = acting.now;
    }
}

/// Without a step nobody strikes, and the last ones do not count twice.
pub(crate) fn forget_strikes(world: &mut World) {
    for mut state in world.query::<&mut WalkerState>().iter_mut(world) {
        state.strike = None;
    }
}

/// Moves every [`Gestures`] by `dt` seconds. Without `physics`, strikes hit
/// nothing.
pub(crate) fn advance(
    world: &mut World,
    from: &Library<'_>,
    mut physics: Option<&mut Physics>,
    dt: f32,
) {
    forget_strikes(world);
    let mut stopped = world
        .query_filtered::<Entity, (With<Acting>, Or<(Without<Gestures>, Without<Locomotion>)>)>();
    let stopped: Vec<Entity> = stopped.iter(world).collect();
    for entity in stopped {
        world.entity_mut(entity).remove::<Acting>();
    }
    let mut bodies =
        world.query_filtered::<(Entity, &Model, &Gestures, Option<&Acting>), With<Locomotion>>();
    let mut entities = Vec::new();
    let mut made = Vec::new();
    for (entity, model, gestures, acting) in bodies.iter(world) {
        if !from.bends(&model.path) {
            continue;
        }
        entities.push(entity);
        if acting.is_some_and(|acting| acting.of == *gestures && acting.model == model.path) {
            continue;
        }
        if let Some(body) = from.body(&model.path) {
            made.push((entity, Acting::new(&model.path, gestures, &body)));
        }
    }
    for (entity, new) in made {
        world.entity_mut(entity).insert(new);
    }
    // One may push what the next one hits.
    entities.sort_unstable();
    for entity in entities {
        let walker = walker_of(world, entity);
        let state = walker.and_then(|walker| world.get::<WalkerState>(walker));
        let (velocity, grounded) = pace_of(world, walker);
        let ask = Ask {
            attack: state.is_some_and(|state| state.attacks),
            guard: state.is_some_and(|state| state.guards),
            // One that bends its knees would take the arms away from its eyes.
            stands: grounded
                && velocity.with_y(0.0).length() < WALKS_FROM
                && !walker.is_some_and(|walker| is_first_person(world, walker)),
        };
        let Some(mut acting) = world.get_mut::<Acting>(entity) else {
            continue;
        };
        if !acting.step(ask, dt) {
            continue;
        }
        let (reach, push) = (acting.of.reach, acting.of.push);
        let hit = walker
            .zip(physics.as_deref_mut())
            .and_then(|(walker, physics)| {
                let size = world.get::<Walker>(walker)?;
                let place = matrix_above(world, walker) * world.get::<Transform>(walker)?.matrix();
                let blow = Blow {
                    feet: place.w_axis.truncate(),
                    ahead: walker_ahead(world, walker)?,
                    height: size.height,
                    reach,
                    push,
                };
                Some(physics.strike(walker, &blow))
            });
        if let Some(mut state) = walker.and_then(|walker| world.get_mut::<WalkerState>(walker)) {
            state.strike = Some(hit.unwrap_or_default());
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use glam::{Mat4, Quat, Vec3};
    use quilha_assets::{Channel, Node, Placement};
    use quilha_core::FIXED_DT;

    use super::*;
    use crate::animation::tests::Folder;
    use crate::animation::{Poser, Rig};
    use crate::game::tests::{FLOOR, Walks, walker};
    use crate::locomotion;
    use crate::scene::{ClipFiles, Document, ModelFiles, spawn};
    use crate::{Action, GameApp, Input, simulate};

    const CRATE: &str = r#"(id: "crate", components: [
        Transform(position: (0.0, 0.26, -1.2), scale: (0.5, 0.5, 0.5)),
        Body(Dynamic), BoxCollider()]),"#;

    /// `bend` takes 2 s, and hits at half of it.
    fn open(name: &str, gestures: &str, others: &str) -> (Folder, GameApp<Walks>) {
        let folder = Folder::new(name);
        let document = folder.scene(&format!(
            "{FLOOR}{}(id: \"body\", parent: \"walker\", components: [\
             Model(path: \"figure.glb\"), Locomotion(idle: \"stand\"), \
             Gestures(attack: \"bend\", guard: \"stand\", moment: 0.5, {gestures})]),{others}",
            walker(0.0, 0.0)
        ));
        let mut app = GameApp::open("Test", &document, Walks::default()).unwrap();
        simulate(&mut app, vec![Input::default(); 30]);
        (folder, app)
    }

    /// The steps after the click in which something was struck, and what.
    fn strikes(app: &mut GameApp<Walks>, steps: usize) -> Vec<(usize, Vec<Entity>)> {
        let mut found = Vec::new();
        for step in 0..steps {
            let input = Input::default();
            // Once more while it still strikes, which does nothing.
            let input = match step {
                0 | 20 => input.with_pressed(Action::Attack),
                _ => input,
            };
            simulate(app, [input]);
            let walker = app.scene().entity("walker").unwrap();
            let state = app.scene().world().get::<WalkerState>(walker).unwrap();
            found.extend(state.strike.clone().map(|hit| (step, hit)));
        }
        found
    }

    fn place(app: &GameApp<Walks>, id: &str) -> Vec3 {
        let entity = app.scene().entity(id).unwrap();
        let place = app.scene().world().get::<Transform>(entity).unwrap();
        Vec3::from_array(place.position)
    }

    #[test]
    fn a_strike_hits_once_at_its_moment_and_pushes_what_is_ahead() {
        let behind = CRATE.replace("crate", "behind").replace("-1.2", "1.2");
        let (_folder, mut app) = open("strike", "push: 40.0", &format!("{CRATE}{behind}"));
        let still = place(&app, "crate");
        let found = strikes(&mut app, 180);
        let hit = app.scene().entity("crate").unwrap();
        let [(step, hits)] = found.as_slice() else {
            panic!("{found:?}");
        };
        assert!((59..=61).contains(step), "{step}");
        assert_eq!(hits, &[hit]);
        let gone = place(&app, "crate") - still;
        assert!(gone.z < -0.5, "{gone}");
        assert!((place(&app, "behind").z - 1.2).abs() < 0.01);
        // And again, once it is over.
        assert_eq!(strikes(&mut app, 180).len(), 1);
    }

    #[test]
    fn a_strike_tells_who_it_hit_without_pushing_and_stops_at_a_wall() {
        let (_folder, mut app) = open("strike-soft", "push: 0.0", CRATE);
        let still = place(&app, "crate");
        assert_eq!(strikes(&mut app, 120)[0].1.len(), 1);
        assert!(place(&app, "crate").distance(still) < 1e-3);

        let (_folder, mut app) = open("strike-short", "reach: 0.5", CRATE);
        assert_eq!(strikes(&mut app, 120)[0].1, []);

        for body in ["", ", Body(Kinematic)"] {
            let wall = format!(
                "(id: \"wall\", components: [Transform(position: (0.0, 1.0, -0.7)), \
                 BoxCollider(size: (3.0, 2.0, 0.1)){body}]),"
            );
            let (_folder, mut app) = open("strike-wall", "", &format!("{CRATE}{wall}"));
            let still = place(&app, "crate");
            let hit = strikes(&mut app, 120).remove(0).1;
            let hidden = app.scene().entity("crate").unwrap();
            assert!(!hit.contains(&hidden), "{body}");
            assert!(place(&app, "crate").distance(still) < 1e-3, "{body}");
        }
    }

    #[test]
    fn a_heavy_push_does_not_shoot_small_things_away() {
        let (_folder, mut app) = open("strike-hard", "push: 10000.0", CRATE);
        let before = place(&app, "crate");
        let step = strikes(&mut app, 62)[0].0;
        let speed = (place(&app, "crate") - before).length() / ((62 - step) as f32 * FIXED_DT);
        assert!((3.0..12.0).contains(&speed), "{speed}");
    }

    #[test]
    fn a_paused_game_forgets_the_strike() {
        let (_folder, mut app) = open("strike-pause", "", CRATE);
        let step = strikes(&mut app, 120)[0].0;
        simulate(&mut app, vec![Input::default(); 60]);
        strikes(&mut app, step + 1);
        let walker = app.scene().entity("walker").unwrap();
        let struck = |app: &GameApp<Walks>| {
            let state = app.scene().world().get::<WalkerState>(walker).unwrap();
            state.strike.is_some()
        };
        assert!(struck(&app));
        simulate(&mut app, [Input::default().with_pressed(Action::Pause)]);
        assert!(!struck(&app));
    }

    /// The body of [`locomotion::tests`], with a chest that holds the hand and a
    /// head. `swing` turns the chest and lifts the feet, and `hold` turns it more.
    pub(crate) fn body() -> quilha_assets::Model {
        let mut body = locomotion::tests::body();
        let node = |name: &str, parent, y: f32| Node {
            name: name.to_owned(),
            parent: Some(parent),
            rest: Placement {
                translation: Vec3::Y * y,
                ..Placement::IDENTITY
            },
        };
        let chest = body.nodes.len();
        body.nodes.push(node("Spine", 0, 0.1));
        body.nodes.push(node("Head", chest, 0.5));
        body.nodes.push(node("LeftHand", chest, 0.2));
        for (name, angle, lift) in [("swing", 1.0, 0.5), ("hold", 0.5, 0.0)] {
            let turn = Quat::from_rotation_y(angle);
            let mut channels = vec![Channel {
                node: chest,
                times: vec![0.0],
                values: Values::Rotation(vec![turn]),
                steps: false,
            }];
            channels.extend([3, 6].map(|node| Channel {
                node,
                times: vec![0.0],
                values: Values::Translation(vec![Vec3::new(0.0, -0.5 + lift, 0.0)]),
                steps: false,
            }));
            body.clips.push(Clip {
                name: name.to_owned(),
                duration: 1.0,
                channels,
            });
        }
        body
    }

    /// The height of the left foot and the angle of the chest, step after step.
    fn shown(gestures: &str, velocity: Vec3, attack: bool, guard: bool) -> Vec<(f32, f32)> {
        shown_by(body(), gestures, velocity, attack, guard)
    }

    fn shown_by(
        model: quilha_assets::Model,
        gestures: &str,
        velocity: Vec3,
        attack: bool,
        guard: bool,
    ) -> Vec<(f32, f32)> {
        let text = format!(
            "(version: 1, entities: [(id: \"walker\", components: [Walker()]), \
             (id: \"body\", parent: \"walker\", components: [Model(path: \"body.glb\"), \
             Locomotion(idle: \"idle\", walk: \"walk\", turn: false), Gestures({gestures})])])"
        );
        let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
        let mut world = World::new();
        let ids = spawn(&mut world, document.entities());
        let rig = Rig::of(&model).unwrap();
        let files = ModelFiles::from([("body.glb".to_owned(), model)]);
        let moves = ClipFiles::new();
        let from = Library {
            folder: "".as_ref(),
            files: &files,
            moves: &moves,
        };
        let mut poser = Poser::default();
        (0..120)
            .map(|step| {
                let mut state = WalkerState::default();
                (state.velocity, state.walked, state.grounded) = (velocity, true, true);
                state.attacks = attack && step == 40;
                state.guards = guard && (40..80).contains(&step);
                world.entity_mut(ids["walker"]).insert(state);
                advance(&mut world, &from, None, FIXED_DT);
                locomotion::advance(&mut world, &from, FIXED_DT);
                poser.pose(&rig, &world, ids["body"], Mat4::IDENTITY, 1.0);
                let chest = poser.node(8).to_scale_rotation_translation().1;
                // A model looks at `+Z`, and is turned to where the walker does.
                let ahead = chest * Vec3::NEG_Z;
                (poser.node(3).w_axis.y, ahead.x.atan2(ahead.z))
            })
            .collect()
    }

    #[test]
    fn it_strikes_with_all_of_the_body_only_if_it_stands() {
        const STRIKE: &str = "attack: \"swing\"";
        let standing = shown(STRIKE, Vec3::ZERO, true, false);
        let (foot, chest) = standing[70];
        assert!(
            (foot - 0.5).abs() < 1e-3 && (chest - 1.0).abs() < 1e-3,
            "{:?}",
            standing[70]
        );
        for at in [39, 119] {
            let (foot, chest) = standing[at];
            assert!(
                foot.abs() < 1e-3 && chest.abs() < 1e-3,
                "{at}: {:?}",
                standing[at]
            );
        }
        // The legs go on as if there was no strike.
        let ahead = Vec3::NEG_Z * 1.4;
        let walking = shown(STRIKE, ahead, true, false);
        let without = shown(STRIKE, ahead, false, false);
        assert!((walking[70].1 - 1.0).abs() < 1e-3, "{:?}", walking[70]);
        for (step, (walks, walked)) in walking.iter().zip(&without).enumerate() {
            assert!(
                (walks.0 - walked.0).abs() < 1e-5,
                "step {step}: {walks:?} {walked:?}"
            );
        }
    }

    #[test]
    fn a_strike_of_a_single_pose_is_seen() {
        let mut body = body();
        for clip in &mut body.clips {
            clip.duration = 0.0;
        }
        let strike = "attack: \"swing\"";
        let seen = shown_by(body, strike, Vec3::ZERO, true, false);
        let most = seen.iter().map(|(_, chest)| *chest).fold(0.0, f32::max);
        assert!(most > 0.9, "{most}");
    }

    #[test]
    fn a_pose_is_kept_while_it_is_held_and_nothing_jumps() {
        let clips = "attack: \"swing\", guard: \"hold\"";
        let held = shown(clips, Vec3::ZERO, false, true);
        assert!((held[70].1 - 0.5).abs() < 1e-3, "{:?}", held[70]);
        assert!(held[110].1.abs() < 1e-3);
        // The strike goes over the pose.
        let both = shown(clips, Vec3::ZERO, true, true);
        assert!((both[60].1 - 1.0).abs() < 1e-3, "{:?}", both[60]);
        for moves in [held, both] {
            for pair in moves.windows(2) {
                let (foot, chest) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
                assert!(foot.abs() < 0.13 && chest.abs() < 0.25, "{pair:?}");
            }
        }
    }
}
