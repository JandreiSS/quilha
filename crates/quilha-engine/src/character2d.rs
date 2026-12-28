//! A character that walks and jumps in the XY plane, seen from the side.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use quilha_core::FIXED_DT;

use crate::physics::{GRAVITY, matrix_above};
use crate::scene::{Transform, Walker2d};
use crate::{Action, Input, Physics2d, Stage};

/// Part of the way to the wanted speed, per second.
const GRIP: f32 = 10.0;
const GRIP_IN_AIR: f32 = 2.0;
/// Meters per second below which it stands still.
const STILL: f32 = 0.05;
/// Meters per second of the fastest fall. Faster would look like being put
/// elsewhere, and cross what is on the way.
const MAX_FALL: f32 = 50.0;
/// Times the gravity of the world: with it alone, a jump seems to float.
const PULL: f32 = 2.0;
/// Steps after walking off an edge in which it still jumps.
const COYOTE_STEPS: u8 = 6;
/// Steps a jump asked for in the air waits for the ground.
const BUFFER_STEPS: u8 = 6;
/// What is left of the way up when the key is let go during a jump.
const CUT: f32 = 0.5;
/// Meters in a step under which a falling walker is not moving.
const STUCK: f32 = 1e-4;

/// What a [`Walker2d`](crate::scene::Walker2d) is doing. [`Stage::walk2d`] adds
/// and writes it; for the rules of a game it is only to read.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct Walker2dState {
    /// Stands on something, not too steep.
    pub grounded: bool,
    /// Meters per second it really moved at in the last step. `y` is 0 on the
    /// ground, also on ramps.
    pub velocity: Vec2,
    pub facing_left: bool,
    /// Grounded, but against an edge or a ramp that keeps it above the ground.
    leaning: bool,
    /// Horizontal speed it tries to have, also against a wall.
    going: f32,
    /// Vertical speed in the air.
    rising: f32,
    /// Steps since it stood on something.
    air: u8,
    /// Steps left of a jump asked for.
    asked: u8,
    /// Jumped since it last stood on something.
    jumped: bool,
    /// Letting the key go still shortens the jump.
    cuttable: bool,
}

impl Default for Walker2dState {
    /// As one that has long left the ground: what starts or is put in the air
    /// does not jump there.
    fn default() -> Self {
        Self {
            grounded: false,
            velocity: Vec2::ZERO,
            facing_left: false,
            leaning: false,
            going: 0.0,
            rising: 0.0,
            air: u8::MAX,
            asked: 0,
            jumped: false,
            cuttable: false,
        }
    }
}

impl Stage<'_> {
    /// Walks and jumps as `input` asks, for one step: `Left` and `Right` walk,
    /// `Fast` runs, `Jump` or `Forward` jump, lower if let go on the way up. Does
    /// nothing while paused.
    pub fn walk2d(&mut self, walker: Entity, input: &Input) {
        if !*self.paused {
            walk(self.world, self.physics2d, walker, input);
        }
    }
}

fn walk(world: &mut World, physics: &mut Physics2d, entity: Entity, input: &Input) {
    let Some(walker) = world.get::<Walker2d>(entity).cloned() else {
        return;
    };
    let state = world.get::<Walker2dState>(entity);
    let mut state = state.cloned().unwrap_or_default();
    let above = matrix_above(world, entity);
    if let Some(place) = world.get::<Transform>(entity) {
        let feet = (above * place.matrix()).w_axis.truncate().truncate();
        let moved = go(&mut state, physics, entity, &walker, input, feet);
        // Not even a different rounding while it stands still.
        let local = above.inverse().transform_vector3(moved.extend(0.0));
        if local != Vec3::ZERO
            && local.is_finite()
            && let Some(mut place) = world.get_mut::<Transform>(entity)
        {
            place.position[0] += local.x;
            place.position[1] += local.y;
        }
    }
    world.entity_mut(entity).insert(state);
}

/// Moves for one step and returns the way, in world meters.
fn go(
    state: &mut Walker2dState,
    physics: &mut Physics2d,
    entity: Entity,
    walker: &Walker2d,
    input: &Input,
    feet: Vec2,
) -> Vec2 {
    let way = f32::from(u8::from(input.is_down(Action::Right)))
        - f32::from(u8::from(input.is_down(Action::Left)));
    if way != 0.0 {
        state.facing_left = way < 0.0;
    }
    let run = if input.is_down(Action::Fast) {
        walker.run
    } else {
        1.0
    };
    let wanted = way * walker.speed * run;
    let grip = if state.grounded { GRIP } else { GRIP_IN_AIR };
    let mut going = state.going + (wanted - state.going) * grip * FIXED_DT;
    if wanted == 0.0 && going.abs() < STILL {
        going = 0.0;
    }

    if input.pressed(Action::Jump) || input.pressed(Action::Forward) {
        state.asked = BUFFER_STEPS + 1;
    }
    let jumps = state.asked > 0 && !state.jumped && state.air <= COYOTE_STEPS && walker.jump > 0.0;
    state.asked = state.asked.saturating_sub(1);
    // Left leaning on something, it slides down to the ground.
    let slides = state.leaning && going == 0.0;
    let on_ground = state.grounded && !jumps && !slides;
    let gravity = GRAVITY * PULL;
    let mut rising = state.rising;
    if jumps {
        rising = (2.0 * gravity * walker.jump).sqrt();
        (state.jumped, state.cuttable, state.asked) = (true, true, 0);
    } else if state.cuttable
        && rising > 0.0
        && !input.is_down(Action::Jump)
        && !input.is_down(Action::Forward)
    {
        rising *= CUT;
        state.cuttable = false;
    }
    let mut desired = Vec2::new(going * FIXED_DT, 0.0);
    if !on_ground {
        let slower = (rising - gravity * FIXED_DT).max(-MAX_FALL);
        // The mean of both, so that a jump rises exactly as much as asked.
        desired.y = (rising + slower) / 2.0 * FIXED_DT;
        rising = slower;
    }
    if !desired.is_finite() {
        // A game wrote it.
        return Vec2::ZERO;
    }
    let Some(done) = physics.walk(entity, walker, feet, desired, on_ground) else {
        return Vec2::ZERO;
    };
    let moved = done.moved;

    let grounded = done.grounded;
    if on_ground || (grounded && !done.leaning) {
        rising = 0.0;
    } else if desired.y > 0.0 {
        if moved.y < desired.y / 2.0 {
            // The ceiling.
            rising = rising.min(0.0);
        }
    } else if desired.y < 0.0 && moved.length() < STUCK {
        // Stuck: it does not gather speed where it cannot fall.
        rising = 0.0;
    }

    if grounded {
        (state.air, state.jumped, state.cuttable) = (0, false, false);
    } else {
        state.air = state.air.saturating_add(1);
    }
    state.grounded = grounded;
    state.leaning = grounded && done.leaning;
    state.going = going;
    state.rising = rising;
    state.velocity = moved / FIXED_DT;
    state.velocity.y = if grounded { 0.0 } else { rising };
    moved
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use quilha_render::{Overlay, View};

    use super::*;
    use crate::Impact2d;
    use crate::scene::Document;
    use crate::{App, EngineError, Game, GameApp, simulate};

    /// Walks with the walker, and pauses with [`Action::Pause`]. It puts the
    /// walker where the second says, once, and keeps the hits of the last step
    /// in the third.
    #[derive(Default)]
    struct Walks(Option<Entity>, Cell<Option<Vec2>>, Vec<Impact2d>);

    impl Game for Walks {
        fn start(&mut self, stage: &mut Stage) -> Result<(), EngineError> {
            self.0 = Some(stage.entity("walker")?);
            Ok(())
        }

        fn step(&mut self, stage: &mut Stage, input: &Input) {
            if input.pressed(Action::Pause) {
                *stage.paused = !*stage.paused;
            }
            self.2 = stage.physics2d.impacts().to_vec();
            if let Some(to) = self.1.take() {
                stage.physics2d.place(stage.world, self.0.unwrap(), to, 0.0);
                return;
            }
            stage.walk2d(self.0.unwrap(), input);
        }

        fn overlay(&self) -> Overlay {
            Overlay::default()
        }
    }

    /// A walker of the size of the one of the grove, its feet at `(x, y)`, on a
    /// floor whose top is 0, with `others`.
    fn app(x: f32, y: f32, others: &str) -> GameApp<Walks> {
        let text = format!(
            "(version: 1, entities: [{}, (id: \"walker\", components: [\
             Transform(position: ({x:?}, {y:?}, 0.0)), \
             Walker2d(height: 1.5, radius: 0.28)]), {others}])",
            solid("floor", [0.0, -1.0], [80.0, 2.0])
        );
        let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
        GameApp::open("Test", &document, Walks::default()).unwrap()
    }

    fn solid(id: &str, [x, y]: [f32; 2], [width, height]: [f32; 2]) -> String {
        format!(
            "(id: \"{id}\", components: [Transform(position: ({x:?}, {y:?}, 0.0)), \
             BoxCollider2d(width: {width:?}, height: {height:?})])"
        )
    }

    fn loose(id: &str, [x, y]: [f32; 2], side: f32, mass: f32) -> String {
        format!(
            "(id: \"{id}\", components: [Transform(position: ({x:?}, {y:?}, 0.0)), \
             Body2d(Dynamic), \
             BoxCollider2d(width: {side:?}, height: {side:?}, friction: 0.5, mass: {mass:?})])"
        )
    }

    /// As a game moves what is kinematic, before a step.
    fn move_to(app: &mut GameApp<Walks>, id: &str, to: Vec2) {
        let entity = app.scene().entity(id).unwrap();
        let world = app.scene_mut().world_mut();
        let mut place = world.get_mut::<Transform>(entity).unwrap();
        (place.position[0], place.position[1]) = (to.x, to.y);
    }

    fn hold(actions: &[Action], steps: usize) -> impl Iterator<Item = Input> {
        let input = actions
            .iter()
            .fold(Input::default(), |input, &action| input.with_held(action));
        std::iter::repeat_n(input, steps)
    }

    fn at(app: &GameApp<Walks>, id: &str) -> Vec2 {
        let world = app.scene().world();
        let entity = app.scene().entity(id).unwrap();
        let place = world.get::<Transform>(entity).unwrap();
        Vec2::new(place.position[0], place.position[1])
    }

    fn feet(app: &GameApp<Walks>) -> Vec2 {
        at(app, "walker")
    }

    fn state(app: &GameApp<Walks>) -> Walker2dState {
        let entity = app.game().0.unwrap();
        let state = app.scene().world().get::<Walker2dState>(entity);
        state.unwrap().clone()
    }

    fn press(action: Action) -> Input {
        Input::default().with_pressed(action)
    }

    #[test]
    fn it_walks_runs_stops_and_faces_where_it_goes() {
        let mut app = app(0.0, 0.0, "");
        simulate(&mut app, hold(&[Action::Right], 90));
        let velocity = state(&app).velocity;
        assert!(
            (velocity.x - 4.0).abs() < 0.02 && velocity.y == 0.0,
            "{velocity}"
        );
        assert!(!state(&app).facing_left && state(&app).grounded);
        simulate(&mut app, hold(&[Action::Left, Action::Fast], 90));
        let velocity = state(&app).velocity;
        assert!((velocity.x + 6.4).abs() < 0.02, "{velocity}");
        simulate(&mut app, hold(&[], 90));
        assert_eq!(state(&app).velocity, Vec2::ZERO);
        assert!(state(&app).facing_left);
        let report = app.report().walker2d.unwrap();
        assert!(report.grounded && report.facing_left, "{report:?}");
        assert!((report.position[0] - feet(&app).x).abs() < 1e-3);
    }

    /// The highest the feet go after `first`, then `held` for a while.
    fn top_of_jump(first: Action, held: &[Action]) -> f32 {
        let mut app = app(0.0, 0.0, "");
        simulate(&mut app, hold(&[], 20));
        let start = feet(&app).y;
        simulate(&mut app, [press(first)]);
        let mut top = feet(&app).y;
        for input in hold(held, 120) {
            simulate(&mut app, [input]);
            top = top.max(feet(&app).y);
        }
        assert!(state(&app).grounded);
        top - start
    }

    #[test]
    fn a_held_jump_rises_as_much_as_it_says_and_a_tap_much_less() {
        for key in [Action::Jump, Action::Forward] {
            let full = top_of_jump(key, &[key]);
            assert!((full - 1.5).abs() < 0.01, "{full}");
            let tap = top_of_jump(key, &[]);
            assert!(tap > 0.2 && tap < 0.7 * 1.5, "{tap}");
        }
    }

    /// Whether a jump asked `after` steps past the edge of a platform is taken.
    fn jumps_past_the_edge(after: usize) -> bool {
        let platform = solid("platform", [-2.0, 2.0], [4.0, 0.5]);
        let mut app = app(-1.0, 2.25, &platform);
        simulate(&mut app, hold(&[], 10));
        let mut walked = 0;
        while state(&app).grounded {
            simulate(&mut app, hold(&[Action::Right], 1));
            walked += 1;
            assert!(walked < 100);
        }
        // The step that left it is the first in the air.
        simulate(&mut app, hold(&[Action::Right], after - 1));
        simulate(&mut app, [press(Action::Jump)]);
        state(&app).velocity.y > 0.0
    }

    #[test]
    fn it_jumps_shortly_after_walking_off_an_edge() {
        assert!(jumps_past_the_edge(5));
        assert!(!jumps_past_the_edge(8));
    }

    #[test]
    fn a_jump_asked_just_before_landing_is_taken() {
        // How many steps a fall from 2 m takes.
        let falls = |app: &mut GameApp<Walks>| {
            let mut steps = 0;
            loop {
                simulate(app, hold(&[], 1));
                steps += 1;
                if state(app).grounded {
                    break steps;
                }
                assert!(steps < 100);
            }
        };
        let total = falls(&mut app(0.0, 2.0, ""));
        for (before, taken) in [(5, true), (8, false)] {
            let mut app = app(0.0, 2.0, "");
            simulate(&mut app, hold(&[], total - before));
            simulate(&mut app, [press(Action::Jump)]);
            simulate(&mut app, hold(&[Action::Jump], before + 2));
            assert_eq!(!state(&app).grounded, taken, "{before} of {total}");
        }
    }

    #[test]
    fn it_does_not_jump_in_the_air_it_starts_or_is_put_in() {
        let jumps = |app: &mut GameApp<Walks>| {
            simulate(app, [press(Action::Jump)]);
            state(app).velocity.y > 0.0
        };
        assert!(!jumps(&mut app(0.0, 3.0, "")));

        let mut placed = app(0.0, 0.0, "");
        simulate(&mut placed, hold(&[], 20));
        let walker = placed.game().0.unwrap();
        placed.game().1.set(Some(Vec2::new(0.0, 3.0)));
        simulate(&mut placed, hold(&[], 1));
        assert!(feet(&placed).y > 2.9, "{walker:?} {}", feet(&placed));
        assert!(!jumps(&mut placed));
    }

    #[test]
    fn a_gate_that_moves_into_it_leaves_it_outside() {
        let gate = "(id: \"gate\", components: [Transform(position: (3.0, 1.5, 0.0)), \
             Body2d(Kinematic), BoxCollider2d(width: 0.5, height: 3.0)])";
        let mut app = app(0.0, 0.0, gate);
        simulate(&mut app, hold(&[], 10));
        for step in 1..=90 {
            let gate = 3.0 - step as f32 / 30.0;
            move_to(&mut app, "gate", Vec2::new(gate, 1.5));
            simulate(&mut app, hold(&[], 1));
            // A step late, it may still be in by what the gate moves in one.
            let apart = gate - 0.25 - (feet(&app).x + 0.28);
            assert!(apart > -0.05, "{step}: {apart} {}", feet(&app));
        }
        assert!(feet(&app).x < -0.4 && feet(&app).y < 0.02, "{}", feet(&app));
        assert!(state(&app).grounded);
    }

    #[test]
    fn a_rising_platform_carries_it() {
        for speed in [0.5, 2.0, 4.0] {
            let lift = "(id: \"lift\", components: [Transform(position: (0.0, 0.1, 0.0)), \
                 Body2d(Kinematic), BoxCollider2d(width: 6.0, height: 0.2)])";
            let mut app = app(0.0, 0.2, lift);
            simulate(&mut app, hold(&[], 10));
            let mut height = 0.1;
            for step in 0..120 {
                let way = if step % 40 < 20 {
                    Action::Right
                } else {
                    Action::Left
                };
                height += speed / 60.0;
                move_to(&mut app, "lift", Vec2::new(0.0, height));
                simulate(&mut app, hold(&[way], 1));
                let above = feet(&app).y - height - 0.1;
                assert!(above.abs() < 0.03 + speed / 60.0, "{speed} {step}: {above}");
            }
            assert!(state(&app).grounded);
        }
    }

    #[test]
    fn its_weight_and_its_pushes_are_no_hits_and_a_fall_still_is() {
        let hits = |app: &mut GameApp<Walks>, actions: &[Action], steps: usize| {
            let mut found = Vec::new();
            for input in hold(actions, steps) {
                simulate(app, [input]);
                found.extend_from_slice(&app.game().2);
            }
            found
        };
        // Standing on a crate.
        let mut standing = app(0.0, 0.81, &loose("crate", [0.0, 0.4], 0.8, 10.0));
        simulate(&mut standing, hold(&[], 30));
        assert_eq!(hits(&mut standing, &[], 90), []);
        assert!(state(&standing).grounded && feet(&standing).y > 0.75);

        // Pushing one against a wall, and one that is free.
        let wall = solid("wall", [1.6, 2.0], [1.0, 4.0]);
        let held = format!("{}, {wall}", loose("crate", [0.7, 0.4], 0.8, 10.0));
        for others in [held, loose("crate", [0.7, 0.4], 0.8, 10.0)] {
            let mut pushing = app(0.0, 0.0, &others);
            simulate(&mut pushing, hold(&[], 20));
            assert_eq!(hits(&mut pushing, &[Action::Right], 90), [], "{others}");
        }

        // What falls on the floor is still heard.
        let mut falling = app(-5.0, 0.0, &loose("crate", [0.0, 3.0], 0.8, 10.0));
        assert_eq!(hits(&mut falling, &[], 90).len(), 1);
    }

    #[test]
    fn standing_on_a_light_bouncy_ball_neither_throws_it_nor_shakes_it() {
        // The ball of the grove, under 70 times its weight.
        let ball = "(id: \"ball\", components: [Transform(position: (0.0, 0.35, 0.0)), \
             Body2d(Dynamic), BallCollider2d(radius: 0.35, friction: 0.7, bounce: 0.6, \
             rolling: 0.4, mass: 1.0)])";
        for (x, y) in [(0.0, 0.72), (0.05, 0.72), (0.3, 0.75), (0.1, 1.5)] {
            let mut app = app(x, y, ball);
            simulate(&mut app, hold(&[], 120));
            let settled = at(&app, "ball");
            for _ in 0..240 {
                let before = at(&app, "ball");
                simulate(&mut app, hold(&[], 1));
                let now = at(&app, "ball");
                assert!(now.distance(before) < 5e-3, "{x}: {before} {now}");
                // It sinks no more than 2 cm into the floor.
                assert!((0.33..0.36).contains(&now.y), "{x}: {now}");
            }
            assert!(at(&app, "ball").distance(settled) < 0.05, "{x}: {settled}");
            assert!(settled.x.abs() < 0.4, "{x}: {settled}");
            assert!(
                state(&app).grounded && feet(&app).y > 0.65,
                "{x}: {}",
                feet(&app)
            );
        }
    }

    #[test]
    fn it_never_hangs_in_the_air_on_the_corners_of_turned_boxes() {
        // A block, as the one of the boulder, and a turned box beside it: from
        // touching it to a gap that the walker does not fit in.
        let block = solid("block", [-1.0, 0.6], [2.0, 1.2]);
        let mut hung = Vec::new();
        let mut cases = 0;
        for degrees in (0..90).step_by(10) {
            let (sin, cos) = (degrees as f32).to_radians().sin_cos();
            let half = 0.3 * (sin + cos);
            for gap in [0.0, 0.2, 0.3, 0.45] {
                for height in [0.5, 0.8, 1.1] {
                    let other = format!(
                        "(id: \"rock\", components: [Transform(position: ({:?}, {height:?}, 0.0), \
                         rotation: (0.0, 0.0, {degrees}.0)), \
                         BoxCollider2d(width: 0.6, height: 0.6)])",
                        gap + half
                    );
                    for x in [0.2, 0.3, 0.45] {
                        let case = (degrees, gap, height, x);
                        let others = format!("{block}, {other}");
                        let mut app = app(x, 2.2, &others);
                        cases += 1;
                        simulate(&mut app, hold(&[], 120));
                        let before = feet(&app);
                        simulate(&mut app, hold(&[], 10));
                        if !state(&app).grounded {
                            if feet(&app).distance(before) < 0.01 {
                                hung.push((case, feet(&app)));
                            }
                            continue;
                        }
                        // A jump, or walking, takes it from there.
                        let from = feet(&app);
                        let mut far = 0.0_f32;
                        simulate(&mut app, [press(Action::Jump)]);
                        for way in [Action::Right, Action::Left] {
                            for input in hold(&[Action::Jump, way], 45) {
                                simulate(&mut app, [input]);
                                far = far.max(feet(&app).distance(from));
                            }
                            simulate(&mut app, [press(Action::Jump)]);
                        }
                        if far < 0.3 {
                            hung.push((case, feet(&app)));
                        }
                    }
                }
            }
        }
        assert!(
            hung.is_empty(),
            "{} of {cases}: {:?}",
            hung.len(),
            &hung[..hung.len().min(8)]
        );
    }

    /// A box of a scene that is also played mirrored.
    #[derive(Clone, Copy)]
    struct Part {
        at: [f32; 2],
        size: [f32; 2],
        degrees: f32,
        /// Dynamic with this mass.
        mass: Option<f32>,
    }

    fn part(at: [f32; 2], size: [f32; 2]) -> Part {
        Part {
            at,
            size,
            degrees: 0.0,
            mass: None,
        }
    }

    /// A ramp that rises to the right from `(foot, 0)`.
    fn ramp(foot: f32, degrees: f32) -> Part {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (long, thick) = (6.0, 0.4);
        let at = [
            foot + long / 2.0 * cos + thick / 2.0 * sin,
            long / 2.0 * sin - thick / 2.0 * cos,
        ];
        Part {
            degrees,
            ..part(at, [long, thick])
        }
    }

    fn text(parts: &[Part], way: f32) -> String {
        let parts = parts.iter().enumerate().map(|(index, part)| {
            let Part {
                at: [x, y],
                size: [width, height],
                degrees,
                mass,
            } = *part;
            let (body, mass) = mass.map_or_else(Default::default, |mass| {
                ("Body2d(Dynamic), ", format!(", mass: {mass:?}"))
            });
            format!(
                "(id: \"part-{index}\", components: [Transform(position: ({:?}, {y:?}, 0.0), \
                 rotation: (0.0, 0.0, {:?})), {body}\
                 BoxCollider2d(width: {width:?}, height: {height:?}, friction: 0.5{mass})])",
                x * way,
                degrees * way
            )
        });
        parts.collect::<Vec<_>>().join(", ")
    }

    /// One step of a mirrored scene, seen as if it were not.
    #[derive(Debug, Clone, Copy)]
    struct Seen {
        feet: Vec2,
        grounded: bool,
    }

    /// Plays `keys` (`Right` and what else is held, and pressed at first) from
    /// `from`, as it is and mirrored, checks that both go the same way and
    /// returns it.
    fn mirrored(from: [f32; 2], parts: &[Part], keys: &[(&[Action], usize)]) -> Vec<Seen> {
        let [plain, turned] = [1.0, -1.0].map(|way| {
            let mut app = app(from[0] * way, from[1], &text(parts, way));
            let mut seen = Vec::new();
            for &(held, steps) in keys {
                let held: Vec<Action> = held
                    .iter()
                    .map(|&key| match key {
                        Action::Right if way < 0.0 => Action::Left,
                        Action::Left if way < 0.0 => Action::Right,
                        key => key,
                    })
                    .collect();
                for (step, mut input) in hold(&held, steps).enumerate() {
                    if step == 0 && held.contains(&Action::Jump) {
                        input = input.with_pressed(Action::Jump);
                    }
                    simulate(&mut app, [input]);
                    seen.push(Seen {
                        feet: feet(&app) * Vec2::new(way, 1.0),
                        grounded: state(&app).grounded,
                    });
                }
            }
            seen
        });
        for (step, (a, b)) in plain.iter().zip(&turned).enumerate() {
            assert!(
                a.feet.distance(b.feet) < 0.03 && a.grounded == b.grounded,
                "step {step} from {from:?}: {a:?} and mirrored {b:?}"
            );
        }
        plain
    }

    const RIGHT: &[Action] = &[Action::Right];
    const JUMP_RIGHT: &[Action] = &[Action::Right, Action::Jump];

    #[test]
    fn a_ramp_is_climbed_up_to_the_slope_on_either_side() {
        for degrees in [10.0, 30.0, 44.0, 50.0, 60.0, 80.0, 89.0] {
            let seen = mirrored([0.0, 0.0], &[ramp(1.0, degrees)], &[(RIGHT, 90)]);
            let end = seen[seen.len() - 1];
            let highest = seen.iter().fold(0.0_f32, |y, seen| y.max(seen.feet.y));
            if degrees < 45.0 {
                assert!(highest > 0.4, "{degrees}: {highest}");
            } else {
                assert!(
                    highest < 0.1 && end.grounded,
                    "{degrees}: {end:?} {highest}"
                );
            }
        }
    }

    #[test]
    fn what_is_too_steep_is_slid_down_on_either_side() {
        for degrees in [50.0, 60.0, 80.0] {
            let seen = mirrored([1.6, 6.0], &[ramp(1.0, degrees)], &[(&[], 150)]);
            let end = seen[seen.len() - 1];
            assert!(end.feet.y < 0.05 && end.grounded, "{degrees}: {end:?}");
            // Never stood on the way down.
            assert!(
                seen.iter().all(|seen| !seen.grounded || seen.feet.y < 0.3),
                "{degrees}"
            );
        }
    }

    /// Opens `others` with a walker as `form` says, on either side.
    fn open(at: [f32; 2], form: &str, others: &str) -> GameApp<Walks> {
        let [x, y] = at;
        let text = format!(
            "(version: 1, entities: [{others}, (id: \"walker\", components: [\
             Transform(position: ({x:?}, {y:?}, 0.0)), \
             Walker2d(height: 1.5, radius: 0.28, {form})])])"
        );
        let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
        GameApp::open("Test", &document, Walks::default()).unwrap()
    }

    #[test]
    fn it_stays_on_the_ground_down_a_ramp_even_if_it_climbs_no_step() {
        for way in [1.0, -1.0] {
            let key = [if way > 0.0 {
                Action::Left
            } else {
                Action::Right
            }];
            let mut app = open(
                [4.0 * way, 1.6],
                "step: 0.0",
                &text(&[ramp(0.0, 20.0)], way),
            );
            simulate(&mut app, hold(&[], 60));
            let before = feet(&app);
            for input in hold(&key, 40) {
                simulate(&mut app, [input]);
                assert!(state(&app).grounded, "{way}: {}", feet(&app));
            }
            assert!(feet(&app).y < before.y - 0.4, "{way}: {}", feet(&app));
        }
    }

    #[test]
    fn a_step_and_a_speed_out_of_bounds_do_not_freeze() {
        let form = "step: 0.2";
        let mut app = open([0.0, 0.0], form, &solid("floor", [0.0, -1.0], [80.0, 2.0]));
        let walker = app.scene().entity("walker").unwrap();
        let ecs = app.scene_mut().world_mut();
        let mut form = ecs.get_mut::<Walker2d>(walker).unwrap();
        (form.speed, form.step) = (1e9, f32::INFINITY);
        simulate(&mut app, hold(RIGHT, 3));
    }

    #[test]
    fn a_body_of_two_colliders_is_pushed_once() {
        let moved = |parts: usize| {
            let height = 1.0 / parts as f32;
            let pieces: String = (0..parts)
                .map(|part| {
                    let y = (part as f32 + 0.5) * height - 0.5;
                    format!(
                        ", (id: \"piece-{part}\", parent: \"crate\", components: [\
                         Transform(position: (0.0, {y:?}, 0.0)), BoxCollider2d(width: 1.0, \
                         height: {height:?}, friction: 0.5, mass: {:?})])",
                        60.0 / parts as f32
                    )
                })
                .collect();
            let floor = solid("floor", [0.0, -1.0], [80.0, 2.0]);
            let others = format!(
                "{floor}, (id: \"crate\", components: [\
                 Transform(position: (1.0, 0.5, 0.0)), Body2d(Dynamic)]){pieces}"
            );
            let mut app = open([0.0, 0.0], "step: 0.2", &others);
            simulate(&mut app, hold(RIGHT, 120));
            feet(&app).x
        };
        let (one, two) = (moved(1), moved(2));
        assert!((one - two).abs() < 0.02, "{one} {two}");
    }

    #[test]
    fn a_slope_of_five_degrees_does_not_hold_on_ten() {
        let text = format!(
            "(version: 1, entities: [{}, (id: \"walker\", components: [\
             Transform(position: (1.0, 3.0, 0.0)), \
             Walker2d(height: 1.5, radius: 0.28, slope: 5.0)])])",
            text(&[ramp(-2.0, 10.0)], 1.0)
        );
        let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
        let mut app = GameApp::open("Test", &document, Walks::default()).unwrap();
        simulate(&mut app, hold(&[], 60));
        let before = feet(&app);
        simulate(&mut app, hold(&[], 30));
        assert!(feet(&app).x < before.x - 0.1, "{before} {}", feet(&app));
    }

    #[test]
    fn walls_steps_and_corners_are_the_same_on_either_side() {
        let wall = part([2.0, 2.0], [0.4, 4.0]);
        let end = *mirrored([0.0, 0.0], &[wall], &[(RIGHT, 60), (JUMP_RIGHT, 60)])
            .last()
            .unwrap();
        assert!(end.feet.x < 1.53 && end.feet.y < 0.05, "{end:?}");

        let low = part([3.0, 0.075], [3.0, 0.15]);
        let seen = mirrored([0.0, 0.0], &[low], &[(RIGHT, 45)]);
        let end = seen[seen.len() - 1];
        assert!((end.feet.y - 0.16).abs() < 0.02 && end.grounded, "{end:?}");

        let high = part([3.0, 0.4], [3.0, 0.8]);
        let end = *mirrored([0.0, 0.0], &[high], &[(RIGHT, 45)])
            .last()
            .unwrap();
        assert!(end.feet.y < 0.05 && end.feet.x < 1.23, "{end:?}");

        // Jumping into the corner of a ledge and of a ceiling.
        for x in [0.6, 0.9, 1.0, 1.1, 1.3] {
            let ledge = part([3.0, 1.2], [3.0, 0.2]);
            mirrored([x, 0.0], &[ledge], &[(JUMP_RIGHT, 60), (RIGHT, 30)]);
        }
    }

    #[test]
    fn pushing_is_the_same_on_either_side() {
        for mass in [8.0, 90.0] {
            let crate_ = Part {
                mass: Some(mass),
                ..part([1.5, 0.4], [0.8, 0.8])
            };
            let seen = mirrored([0.0, 0.0], &[crate_], &[(RIGHT, 90)]);
            let end = seen[seen.len() - 1];
            assert!(end.feet.x > 1.0 && end.feet.y < 0.05, "{mass}: {end:?}");
        }
    }

    #[test]
    fn a_notch_with_a_turned_box_is_the_same_on_either_side() {
        let block = part([-1.0, 0.6], [2.0, 1.2]);
        for degrees in [20.0_f32, 40.0, 50.0, 70.0] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let turned = Part {
                degrees,
                ..part([0.2 + 0.3 * (sin + cos), 0.8], [0.6, 0.6])
            };
            for x in [0.2, 0.3, 0.45] {
                mirrored([x, 2.2], &[block, turned], &[(&[], 120), (JUMP_RIGHT, 45)]);
            }
        }
    }

    #[test]
    fn a_kinematic_wall_that_comes_at_it_in_the_air_gives_no_jump() {
        for way in [1.0, -1.0] {
            let wall = format!(
                "(id: \"wall\", components: [Transform(position: ({:?}, 2.0, 0.0)), \
                 Body2d(Kinematic), BoxCollider2d(width: 0.4, height: 8.0)])",
                1.5 * way
            );
            let mut app = app(0.0, 0.0, &wall);
            simulate(&mut app, hold(&[], 5));
            let mut highest = 0.0_f32;
            simulate(&mut app, [press(Action::Jump).with_held(Action::Jump)]);
            for step in 0..90 {
                let x = (1.5 - 0.03 * step as f32).max(-0.5);
                move_to(&mut app, "wall", Vec2::new(x * way, 2.0));
                let mut input = Input::default().with_held(Action::Jump);
                // Asked again and again while it falls against the wall.
                if step > 20 && step % 8 == 0 {
                    input = input.with_pressed(Action::Jump);
                }
                let before = feet(&app).y;
                simulate(&mut app, [input]);
                highest = highest.max(feet(&app).y);
                if step > 25 {
                    // Down it goes, against the wall as anywhere.
                    if state(&app).grounded {
                        assert!(before < 0.3, "{way} {step}: stood at {before}");
                        break;
                    }
                    assert!(feet(&app).y < before, "{way} {step}: {}", feet(&app));
                }
            }
            let jump = Walker2d::default().jump;
            assert!(highest < jump + 0.05, "{way}: {highest}");
        }
    }

    #[test]
    fn walking_off_a_ledge_is_a_fall() {
        let block = solid("block", [-1.0, 0.6], [2.0, 1.2]);
        // Where a step lands on the corner depends on where the walk starts.
        for start in 0..12 {
            let mut app = app(-0.5 + start as f32 * 0.005, 1.2, &block);
            simulate(&mut app, hold(&[], 10));
            for input in hold(&[Action::Right], 60) {
                simulate(&mut app, [input]);
                let y = feet(&app).y;
                // The rounded foot stays on the corner for a few centimeters only.
                assert!(
                    !state(&app).grounded || !(0.1..1.05).contains(&y),
                    "{start}: {y}"
                );
            }
            assert!(feet(&app).y < 0.05, "{start}: {}", feet(&app));
        }
    }

    #[test]
    fn falling_along_a_wall_is_not_standing() {
        let wall = solid("wall", [2.0, 3.0], [0.2, 6.0]);
        let mut app = app(1.5, 4.0, &wall);
        for input in hold(&[Action::Right], 25) {
            simulate(&mut app, [input]);
            assert!(!state(&app).grounded, "{}", feet(&app));
        }
    }

    #[test]
    fn a_wall_and_a_ceiling_stop_it() {
        let wall = solid("wall", [2.0, 2.0], [0.1, 4.0]);
        let mut walled = app(0.0, 0.0, &wall);
        simulate(&mut walled, hold(&[Action::Right, Action::Fast], 120));
        assert!((feet(&walled).x - 1.66).abs() < 0.02, "{}", feet(&walled));

        let ceiling = solid("ceiling", [0.0, 2.5], [4.0, 1.0]);
        let mut low = app(0.0, 0.0, &ceiling);
        simulate(&mut low, hold(&[], 10));
        simulate(&mut low, [press(Action::Jump)]);
        let mut top = 0.0_f32;
        for input in hold(&[Action::Jump], 30) {
            simulate(&mut low, [input]);
            top = top.max(feet(&low).y);
        }
        assert!(top < 0.52, "{top}");
        assert!(state(&low).grounded, "it fell at once");
    }

    #[test]
    fn it_climbs_a_step_of_15_cm_and_not_one_of_40() {
        let climb = |height: f32| {
            let step = solid("step", [3.0, height / 2.0], [3.0, height]);
            let mut app = app(0.0, 0.0, &step);
            simulate(&mut app, hold(&[Action::Right], 60));
            assert!(state(&app).grounded);
            feet(&app)
        };
        let up = climb(0.15);
        assert!((up.y - 0.16).abs() < 0.02 && up.x > 2.0, "{up}");
        let blocked = climb(0.4);
        assert!(blocked.y < 0.02 && blocked.x < 1.3, "{blocked}");
    }

    #[test]
    fn it_climbs_a_ramp_of_20_degrees_and_not_one_of_60() {
        // A thick beam whose top goes up from (1, 0).
        let ramp = |degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let (x, y) = (1.0 + 3.0 * cos + 0.5 * sin, 3.0 * sin - 0.5 * cos);
            format!(
                "(id: \"ramp\", components: [Transform(position: ({x:?}, {y:?}, 0.0), \
                 rotation: (0.0, 0.0, {degrees:?})), BoxCollider2d(width: 6.0, height: 1.0)])"
            )
        };
        let mut up = app(0.0, 0.0, &ramp(20.0));
        simulate(&mut up, hold(&[Action::Right], 60));
        assert!(feet(&up).y > 0.6 && state(&up).grounded, "{}", feet(&up));
        let rest = feet(&up);
        simulate(&mut up, hold(&[], 60));
        let still = feet(&up);
        simulate(&mut up, hold(&[], 300));
        assert!(
            still.distance(feet(&up)) < 1e-3,
            "{rest} {still} {}",
            feet(&up)
        );
        // Down, it stays on the ground.
        for _ in 0..30 {
            simulate(&mut up, hold(&[Action::Left], 1));
            assert!(state(&up).grounded, "{}", feet(&up));
        }

        let mut blocked = app(0.0, 0.0, &ramp(60.0));
        let mut highest = 0.0_f32;
        for input in hold(&[Action::Right], 90) {
            simulate(&mut blocked, [input]);
            highest = highest.max(feet(&blocked).y);
        }
        assert!(highest < 0.2, "{highest}");
    }

    /// How far a crate of `mass` goes while it is walked into for a second.
    fn pushed(mass: f32) -> f32 {
        let mut app = app(0.0, 0.0, &loose("crate", [0.7, 0.4], 0.8, mass));
        simulate(&mut app, hold(&[], 20));
        let start = at(&app, "crate").x;
        simulate(&mut app, hold(&[Action::Right], 60));
        let end = at(&app, "crate");
        // It did not walk over it, nor through it.
        assert!(feet(&app).y < 0.05 && feet(&app).x < end.x - 0.6, "{end}");
        assert!((end.y - 0.4).abs() < 0.02, "{end}");
        end.x - start
    }

    #[test]
    fn it_pushes_a_light_crate_much_farther_than_a_heavy_one() {
        let (light, heavy, huge) = (pushed(8.0), pushed(60.0), pushed(90.0));
        println!("8 kg: {light} m, 60 kg: {heavy} m, 90 kg: {huge} m");
        assert!(light > 2.5, "{light}");
        assert!(heavy > 0.4 && light > 3.0 * heavy, "{light} {heavy}");
        assert!(huge > 0.2 && huge < heavy, "{huge}");
    }

    #[test]
    fn its_weight_tips_a_seesaw_to_the_side_it_is_on() {
        let seesaw = "(id: \"seesaw\", components: [Transform(position: (0.0, 0.8, 0.0)), \
             Body2d(Dynamic), BoxCollider2d(width: 5.0, height: 0.14, mass: 30.0), \
             Hinge2d(limit: 17.0)])";
        let turn = |app: &GameApp<Walks>| {
            let world = app.scene().world();
            let entity = app.scene().entity("seesaw").unwrap();
            world.get::<Transform>(entity).unwrap().rotation[2]
        };
        let mut app = app(1.5, 0.9, seesaw);
        simulate(&mut app, hold(&[], 120));
        assert!(turn(&app) < -10.0, "{}", turn(&app));
        assert!(state(&app).grounded, "{}", feet(&app));
        // Walking to the other half.
        simulate(&mut app, hold(&[Action::Left], 75));
        simulate(&mut app, hold(&[], 120));
        assert!(turn(&app) > 10.0, "{} at {}", turn(&app), feet(&app));
        let center = at(&app, "seesaw");
        assert!(center.distance(Vec2::new(0.0, 0.8)) < 0.01, "{center}");
    }

    #[test]
    fn it_does_not_move_while_paused() {
        let mut app = app(0.0, 1.0, "");
        simulate(&mut app, [press(Action::Pause)]);
        let before = (
            feet(&app),
            app.scene()
                .world()
                .get::<Walker2dState>(app.game().0.unwrap())
                .cloned(),
        );
        simulate(&mut app, hold(&[Action::Right, Action::Jump], 60));
        let after = (
            feet(&app),
            app.scene()
                .world()
                .get::<Walker2dState>(app.game().0.unwrap())
                .cloned(),
        );
        assert_eq!(before, after);
    }

    #[test]
    fn what_walks_and_what_falls_is_drawn_between_two_steps() {
        // A camera that rides on each one shows where it is drawn.
        for (rider, rest) in [
            ("walker", "Walker2d()"),
            ("box", "Body2d(Dynamic), BoxCollider2d()"),
        ] {
            let text = format!(
                "(version: 1, entities: [(id: \"{rider}\", components: [\
                 Transform(position: (0.0, 5.0, 0.0)), {rest}]), \
                 (id: \"eye\", parent: \"{rider}\", components: [Camera2d()])])"
            );
            let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
            let mut app = GameApp::open("Test", &document, Falls).unwrap();
            let drawn = |app: &GameApp<Falls>| match app.view() {
                View::Scene(scene) => scene.camera.position.y,
                View::Triangle => panic!("a game shows a scene"),
            };
            let height = |app: &GameApp<Falls>| {
                let world = app.scene().world();
                let entity = app.scene().entity(rider).unwrap();
                world.get::<Transform>(entity).unwrap().position[1]
            };
            simulate(&mut app, hold(&[], 20));
            let before = height(&app);
            app.update(&Input::default(), FIXED_DT / 4.0);
            let after = height(&app);
            assert!(before - after > 0.05, "{rider}: {before} {after}");
            let quarter = before + (after - before) / 4.0;
            assert!(
                (drawn(&app) - quarter).abs() < 2e-3,
                "{rider}: {}",
                drawn(&app)
            );
        }
    }

    /// Lets everything fall.
    struct Falls;

    impl Game for Falls {
        fn start(&mut self, _stage: &mut Stage) -> Result<(), EngineError> {
            Ok(())
        }

        fn step(&mut self, stage: &mut Stage, input: &Input) {
            if let Ok(walker) = stage.entity("walker") {
                stage.walk2d(walker, input);
            }
        }

        fn overlay(&self) -> Overlay {
            Overlay::default()
        }
    }

    #[test]
    fn what_is_below_a_scaled_parent_walks_in_meters_of_the_world() {
        let text = format!(
            "(version: 1, entities: [{}, (id: \"rig\", components: [\
             Transform(position: (1.0, 0.0, 0.0), scale: (2.0, 2.0, 2.0))]), \
             (id: \"walker\", parent: \"rig\", components: [Walker2d()])])",
            solid("floor", [0.0, -1.0], [80.0, 2.0])
        );
        let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
        let mut app = GameApp::open("Test", &document, Walks::default()).unwrap();
        simulate(&mut app, hold(&[Action::Right], 90));
        let report = app.report().walker2d.unwrap();
        assert!((report.position[0] - 6.6).abs() < 0.5, "{report:?}");
        assert!((feet(&app).x * 2.0 + 1.0 - report.position[0]).abs() < 2e-3);
    }
}
