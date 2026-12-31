//! A character that walks, seen in first person.

use bevy_ecs::change_detection::DetectChangesMut;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::Children;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use quilha_core::FIXED_DT;

use crate::physics::{GRAVITY, Walked, matrix_above};
use crate::scene::{Camera, Transform, Walker};
use crate::{Action, Input, Physics, Stage};

/// Degrees per pixel of mouse movement.
const SENSITIVITY: f32 = 0.1;
/// Degrees, short of straight up or down, where the view would flip.
const MAX_PITCH: f32 = 89.0;
/// Part of the way to the wanted speed, per second.
const GRIP: f32 = 10.0;
const GRIP_IN_AIR: f32 = 2.0;
/// Meters per second below which it stands still.
const STILL: f32 = 0.05;
/// Meters per second of the fastest fall. Faster would look like being put
/// elsewhere, and cross what is on the way.
const MAX_FALL: f32 = 50.0;
/// What is left after each step of the way the eyes still have to go: a tenth of
/// a second for most of it.
const EASE: f32 = 0.7;

/// Where a character's camera is and looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    pub position: Vec3,
    /// Of unit length.
    pub direction: Vec3,
}

/// What a [`Walker`] is doing. [`Stage::walk`] adds and writes it; for the rules
/// of a game it is only to read.
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct WalkerState {
    /// Stands on something, not too steep.
    pub grounded: bool,
    /// Meters per second it really moved at in the last step. `y` is 0 on the
    /// ground, also on ramps.
    pub velocity: Vec3,
    /// Grounded, but against an edge or a ramp that keeps it above the ground.
    leaning: bool,
    /// Horizontal speed it tries to have, also against a wall.
    going: Vec3,
    /// Vertical speed in the air.
    rising: f32,
    /// Meters its eyes are from their place, after a step up or down.
    shift: f32,
    shift_before: f32,
    /// In this step the rules let it look around.
    follows: bool,
    /// In this step the rules let it walk, so `velocity` is of now.
    pub(crate) walked: bool,
}

impl Stage<'_> {
    /// Looks and walks as `input` asks, for one step. Does nothing while paused.
    pub fn walk(&mut self, walker: Entity, input: &Input) {
        if !*self.paused {
            walk(self.world, self.physics, walker, input);
        }
    }

    /// Where its camera is and looks. `None` without a `Camera` below it.
    pub fn eye(&self, walker: Entity) -> Option<Eye> {
        eye(self.world, walker)
    }
}

fn walk(world: &mut World, physics: &mut Physics, entity: Entity, input: &Input) {
    let Some(walker) = world.get::<Walker>(entity).cloned() else {
        return;
    };
    let state = world.get::<WalkerState>(entity);
    let mut state = state.cloned().unwrap_or_default();
    turn(world, entity, input.look_delta(), false);
    state.follows |= input.is_of_the_step();

    let above = matrix_above(world, entity);
    if let Some(place) = world.get::<Transform>(entity) {
        let matrix = above * place.matrix();
        let ahead = matrix.transform_vector3(Vec3::NEG_Z).with_y(0.0);
        let ahead = ahead.normalize_or_zero();
        let feet = matrix.w_axis.truncate();
        let moved = go(&mut state, physics, entity, &walker, input, ahead, feet);
        // Not even a different rounding while it stands still.
        let local = above.inverse().transform_vector3(moved);
        if local != Vec3::ZERO
            && local.is_finite()
            && let Some(mut place) = world.get_mut::<Transform>(entity)
        {
            place.position = (Vec3::from_array(place.position) + local).to_array();
        }
    }
    world.entity_mut(entity).insert(state);
}

/// Moves for one step and returns the way, in world meters.
fn go(
    state: &mut WalkerState,
    physics: &mut Physics,
    entity: Entity,
    walker: &Walker,
    input: &Input,
    ahead: Vec3,
    feet: Vec3,
) -> Vec3 {
    let axis = |positive, negative| {
        f32::from(u8::from(input.is_down(positive))) - f32::from(u8::from(input.is_down(negative)))
    };
    let direction = ahead * axis(Action::Forward, Action::Back)
        + ahead.cross(Vec3::Y) * axis(Action::Right, Action::Left);
    let run = if input.is_down(Action::Fast) {
        walker.run
    } else {
        1.0
    };
    let wanted = direction.clamp_length_max(1.0) * walker.speed * run;
    let grip = if state.grounded { GRIP } else { GRIP_IN_AIR };
    let mut going = state.going + (wanted - state.going) * grip * FIXED_DT;
    if wanted == Vec3::ZERO && going.length() < STILL {
        going = Vec3::ZERO;
    }

    let jumps = state.grounded && walker.jump > 0.0 && input.pressed(Action::Jump);
    // Left leaning on something, it slides down to the ground.
    let slides = state.leaning && going == Vec3::ZERO;
    let on_ground = state.grounded && !jumps && !slides;
    let mut rising = if jumps {
        (2.0 * GRAVITY * walker.jump).sqrt()
    } else {
        state.rising
    };
    let mut desired = going * FIXED_DT;
    if !on_ground {
        let slower = (rising - GRAVITY * FIXED_DT).max(-MAX_FALL);
        // The mean of both, so that a jump rises exactly as much as asked.
        desired.y = (rising + slower) / 2.0 * FIXED_DT;
        rising = slower;
    }
    if !desired.is_finite() {
        // A game wrote it.
        return Vec3::ZERO;
    }
    let Some(mut done) = physics.walk(entity, walker, feet, desired, on_ground) else {
        return Vec3::ZERO;
    };
    let hangs = |done: &Walked| !done.grounded && done.moved.y > desired.y / 10.0;
    if !on_ground && desired.y < 0.0 && hangs(&done) {
        // Walking against an edge would hold it up in the air: gravity wins.
        let down = desired.with_x(0.0).with_z(0.0);
        done = physics
            .walk(entity, walker, feet, down, on_ground)
            .unwrap_or(done);
    }
    let moved = done.moved;

    // On its way up, what it touches is not what it stands on.
    let grounded = done.grounded && desired.y <= 0.0;
    if on_ground || (grounded && !done.leaning) {
        rising = 0.0;
    } else if desired.y > 0.0 {
        if moved.y < desired.y / 2.0 {
            // The ceiling.
            rising = rising.min(0.0);
        }
    } else if moved.y > desired.y / 10.0 {
        // Stuck, as between two ramps too steep to stand on.
        rising = 0.0;
    }

    // The eyes lag behind the ground, which takes the edge off steps.
    state.shift *= EASE;
    if on_ground && grounded {
        // Or `clamp` would panic with what a game may have written.
        let most = walker.step.max(0.0);
        state.shift = (state.shift - moved.y).clamp(-most, most);
    } else if state.shift.abs() < 1e-4 {
        state.shift = 0.0;
    }
    state.grounded = grounded;
    state.leaning = grounded && done.leaning;
    state.going = going;
    state.rising = rising;
    state.walked = true;
    state.velocity = (moved / FIXED_DT).with_y(if grounded { 0.0 } else { rising });
    moved
}

/// Turns the walker sideways and its camera up and down. What is only `shown`
/// does not count as a change.
fn turn(world: &mut World, walker: Entity, look: Vec2, shown: bool) {
    let look = look * SENSITIVITY;
    if look.x != 0.0
        && let Some(mut place) = world.get_mut::<Transform>(walker)
    {
        let place = if shown {
            place.bypass_change_detection()
        } else {
            &mut *place
        };
        let yaw = place.rotation[1] - look.x;
        // Kept small: turning around for hours would lose precision.
        place.rotation[1] = (yaw + 180.0).rem_euclid(360.0) - 180.0;
    }
    if look.y != 0.0
        && let Some(camera) = camera_of(world, walker)
        && let Some(mut place) = world.get_mut::<Transform>(camera)
    {
        let place = if shown {
            place.bypass_change_detection()
        } else {
            &mut *place
        };
        place.rotation[0] = (place.rotation[0] - look.y).clamp(-MAX_PITCH, MAX_PITCH);
    }
}

/// The first camera below `walker`.
fn camera_of(world: &World, walker: Entity) -> Option<Entity> {
    let children = world.get::<Children>(walker)?;
    children.iter().find_map(|&child| {
        let own = world.get::<Camera>(child).map(|_| child);
        own.or_else(|| camera_of(world, child))
    })
}

pub(crate) fn eye(world: &World, walker: Entity) -> Option<Eye> {
    let camera = camera_of(world, walker)?;
    let matrix = matrix_above(world, camera) * world.get::<Transform>(camera)?.matrix();
    let shift = world.get::<WalkerState>(walker).map_or(0.0, |s| s.shift);
    Some(Eye {
        position: matrix.w_axis.truncate() + Vec3::Y * shift,
        direction: matrix
            .transform_vector3(Vec3::NEG_Z)
            .normalize_or(Vec3::NEG_Z),
    })
}

/// Starts a step, as [`remember_places`](crate::scene::remember_places) does.
pub(crate) fn remember(world: &mut World) {
    for mut state in world.query::<&mut WalkerState>().iter_mut(world) {
        state.shift_before = state.shift;
        state.follows = false;
        state.walked = false;
    }
}

/// Puts the cameras of walkers where they are drawn: `alpha` of the way between
/// two steps, and turned by the mouse movement that no step has used yet, so
/// that looking has no delay. Returns what to give to [`restore`] afterwards:
/// none of this belongs to the state of the game.
///
/// A walker that the rules did not let look around in the last step is not turned.
pub(crate) fn preview(world: &mut World, pending: Vec2, alpha: f32) -> Vec<(Entity, Transform)> {
    let mut walkers = world.query::<(Entity, &WalkerState)>();
    let walkers: Vec<(Entity, f32, bool)> = walkers
        .iter(world)
        .map(|(entity, state)| {
            let shift = state.shift_before + (state.shift - state.shift_before) * alpha;
            (entity, shift, state.follows)
        })
        .collect();
    let mut kept = Vec::new();
    for (walker, shift, follows) in walkers {
        let camera = camera_of(world, walker);
        for entity in [Some(walker), camera].into_iter().flatten() {
            kept.extend(world.get::<Transform>(entity).map(|t| (entity, t.clone())));
        }
        if follows {
            turn(world, walker, pending, true);
        }
        if shift != 0.0
            && let Some(camera) = camera
        {
            let up = matrix_above(world, camera).inverse();
            let up = up.transform_vector3(Vec3::Y * shift);
            if let Some(mut place) = world.get_mut::<Transform>(camera) {
                let place = place.bypass_change_detection();
                place.position = (Vec3::from_array(place.position) + up).to_array();
            }
        }
    }
    kept
}

pub(crate) fn restore(world: &mut World, kept: Vec<(Entity, Transform)>) {
    for (entity, transform) in kept {
        if let Some(mut place) = world.get_mut::<Transform>(entity) {
            *place.bypass_change_detection() = transform;
        }
    }
}

#[cfg(test)]
impl WalkerState {
    /// Leaves its eyes this far below, as a step up does.
    pub(crate) fn climb(&mut self, meters: f32) {
        (self.shift, self.shift_before) = (-meters, -meters);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::tests::{FLOOR, Walks, app, walker};
    use crate::{App, GameApp, simulate};

    /// A box by its center.
    fn solid(id: &str, center: [f32; 3], size: [f32; 3]) -> String {
        let ([x, y, z], [w, h, d]) = (center, size);
        format!(
            "(id: \"{id}\", components: [Transform(position: ({x:?}, {y:?}, {z:?})), \
             BoxCollider(size: ({w:?}, {h:?}, {d:?}))]),"
        )
    }

    /// Goes up along `-Z` from the origin, by `degrees`.
    fn ramp(degrees: f32) -> String {
        let angle = degrees.to_radians();
        // The middle of its lower edge, on top, is at the origin.
        let (y, z) = (
            angle.sin() * 2.0 - angle.cos() * 0.1,
            -angle.cos() * 2.0 - angle.sin() * 0.1,
        );
        format!(
            "(id: \"ramp\", components: [Transform(position: (0.0, {y:?}, {z:?}), \
             rotation: ({degrees:?}, 0.0, 0.0)), BoxCollider(size: (4.0, 0.2, 4.0))]),"
        )
    }

    fn hold(actions: &[Action], steps: usize) -> impl Iterator<Item = Input> {
        let input = actions
            .iter()
            .fold(Input::default(), |input, &action| input.with_held(action));
        std::iter::repeat_n(input, steps)
    }

    fn feet(app: &GameApp<Walks>) -> Vec3 {
        let world = app.scene().world();
        let place = world.get::<Transform>(app.game().walker.unwrap());
        Vec3::from_array(place.unwrap().position)
    }

    fn place(app: &GameApp<Walks>, id: &str) -> Transform {
        let world = app.scene().world();
        let entity = app.scene().entity(id).unwrap();
        world.get::<Transform>(entity).unwrap().clone()
    }

    fn state(app: &GameApp<Walks>) -> WalkerState {
        let entity = app.game().walker.unwrap();
        let state = app.scene().world().get::<WalkerState>(entity);
        state.unwrap().clone()
    }

    fn look_from(app: &GameApp<Walks>) -> Eye {
        eye(app.scene().world(), app.scene().entity("walker").unwrap()).unwrap()
    }

    #[test]
    fn it_reaches_its_speed_and_stops() {
        let mut app = app(&format!("{FLOOR}{}", walker(0.0, 5.0)));
        simulate(&mut app, hold(&[Action::Forward, Action::Right], 60));
        let velocity = state(&app).velocity;
        assert!((velocity.length() - 3.0).abs() < 0.02, "{velocity}");
        assert!(
            (velocity.x + velocity.z).abs() < 1e-3 && velocity.x > 0.0,
            "{velocity}"
        );
        simulate(&mut app, hold(&[Action::Forward, Action::Fast], 60));
        let velocity = state(&app).velocity;
        assert!((velocity.length() - 5.1).abs() < 0.02, "{velocity}");
        simulate(&mut app, hold(&[], 60));
        assert_eq!(state(&app).velocity, Vec3::ZERO);
    }

    #[test]
    fn it_climbs_a_step_of_20_cm_and_not_one_of_50() {
        let climb = |height: f32| {
            let step = solid("step", [0.0, height / 2.0, -3.0], [2.0, height, 4.0]);
            let mut app = app(&format!("{FLOOR}{}{step}", walker(0.0, 0.0)));
            simulate(&mut app, hold(&[Action::Forward], 60));
            assert!(state(&app).grounded);
            feet(&app)
        };
        let up = climb(0.2);
        assert!((up.y - 0.21).abs() < 0.02 && up.z < -2.0, "{up}");
        let blocked = climb(0.5);
        assert!(blocked.y < 0.02 && blocked.z > -0.75, "{blocked}");
    }

    #[test]
    fn it_climbs_a_ramp_of_20_degrees_and_not_one_of_60() {
        let climb = |degrees: f32| {
            let scene = format!("{FLOOR}{}{}", walker(0.0, 0.5), ramp(degrees));
            let mut app = app(&scene);
            simulate(&mut app, hold(&[Action::Forward, Action::Fast], 40));
            app
        };
        let up = climb(20.0);
        assert!(feet(&up).y > 0.6, "{}", feet(&up));
        assert!(state(&up).grounded);
        let highest = |mut app: GameApp<Walks>| {
            let mut highest = 0.0_f32;
            for _ in 0..90 {
                simulate(&mut app, hold(&[Action::Forward, Action::Fast], 1));
                highest = highest.max(feet(&app).y);
            }
            highest
        };
        let blocked = highest(climb(60.0));
        assert!(blocked < 0.1, "{blocked}");
    }

    #[test]
    fn it_stays_on_the_ground_down_a_ramp_and_stands_still_on_it() {
        let scene = format!("{FLOOR}{}{}", walker(0.0, 0.5), ramp(20.0));
        let mut app = app(&scene);
        simulate(&mut app, hold(&[Action::Forward, Action::Fast], 45));
        simulate(&mut app, hold(&[], 60));
        let rest = place(&app, "walker");
        assert!(rest.position[1] > 0.4, "{rest:?}");
        simulate(&mut app, hold(&[], 600));
        let drift = Vec3::from_array(rest.position).distance(feet(&app));
        assert!(drift < 1e-3, "{drift}");
        for _ in 0..40 {
            simulate(&mut app, hold(&[Action::Back, Action::Fast], 1));
            assert!(state(&app).grounded, "{}", feet(&app));
        }
        assert!(feet(&app).y < 0.02, "{}", feet(&app));
    }

    #[test]
    fn it_slides_off_what_is_too_steep() {
        let start = "(id: \"walker\", components: [Transform(position: (0.0, 3.0, -1.0)), \
                     Walker()]),";
        let mut app = app(&format!("{FLOOR}{start}{}", ramp(60.0)));
        simulate(&mut app, hold(&[], 180));
        let end = feet(&app);
        assert!(end.y < 0.02 && state(&app).grounded, "{end}");
    }

    #[test]
    fn it_does_not_cross_walls_running() {
        // Thin, and hit at an angle too.
        let wall = solid("wall", [0.0, 1.5, -2.0], [20.0, 3.0, 0.02]);
        for side in [&[][..], &[Action::Right]] {
            let mut app = app(&format!("{FLOOR}{}{wall}", walker(0.0, 0.0)));
            let actions = [&[Action::Forward, Action::Fast], side].concat();
            simulate(&mut app, hold(&actions, 90));
            let end = feet(&app);
            assert!((end.z + 1.68).abs() < 0.02, "{end}");
            assert_eq!(end.x > 1.0, !side.is_empty(), "it slides along: {end}");
        }
    }

    #[test]
    fn a_jump_rises_as_much_as_it_says() {
        let mut app = app(&format!("{FLOOR}{}", walker(0.0, 0.0)));
        simulate(&mut app, hold(&[], 10));
        let start = feet(&app).y;
        let jump = Input::default().with_pressed(Action::Jump);
        simulate(&mut app, [jump.clone()]);
        assert!(!state(&app).grounded);
        let mut top = 0.0_f32;
        let mut steps = 0;
        while !state(&app).grounded {
            // Again in the air does nothing.
            simulate(&mut app, [jump.clone()]);
            top = top.max(feet(&app).y - start);
            steps += 1;
            assert!(steps < 100);
        }
        assert!((top - 0.9).abs() < 0.05, "{top}");
        // 2 * sqrt(2 * 0.9 / 9.81) seconds.
        assert!((48..=53).contains(&steps), "{steps}");
    }

    #[test]
    fn a_ceiling_ends_a_jump() {
        let ceiling = solid("ceiling", [0.0, 2.5, 0.0], [4.0, 1.0, 4.0]);
        let mut app = app(&format!("{FLOOR}{}{ceiling}", walker(0.0, 0.0)));
        simulate(&mut app, hold(&[], 10));
        simulate(&mut app, [Input::default().with_pressed(Action::Jump)]);
        let mut top = 0.0_f32;
        let mut steps = 1;
        while !state(&app).grounded {
            simulate(&mut app, hold(&[], 1));
            top = top.max(feet(&app).y);
            steps += 1;
            assert!(steps < 100);
        }
        assert!((0.15..0.2).contains(&top), "{top}");
        // It falls at once: 0.2 m take 12 steps.
        assert!(steps < 20, "{steps}");
    }

    #[test]
    fn it_pushes_a_crate() {
        let scene = format!(
            "{FLOOR}{}(id: \"crate\", components: [Transform(position: (0.0, 0.225, -1.0), \
             scale: (0.45, 0.45, 0.45)), Body(Dynamic), BoxCollider(mass: 12.0)]),",
            walker(0.0, 0.0)
        );
        let mut app = app(&scene);
        simulate(&mut app, hold(&[Action::Forward], 90));
        let pushed = Vec3::from_array(place(&app, "crate").position);
        assert!(pushed.z < -1.3, "{pushed}");
        // It did not walk over it.
        assert!(feet(&app).y < 0.02 && feet(&app).z > pushed.z);
    }

    #[test]
    fn it_looks_around_up_to_almost_straight_up() {
        let mut app = app(&format!("{FLOOR}{}", walker(0.0, 0.0)));
        simulate(
            &mut app,
            [Input::default().with_look(Vec2::new(900.0, 300.0))],
        );
        assert_eq!(place(&app, "walker").rotation, [0.0, -90.0, 0.0]);
        assert_eq!(place(&app, "eyes").rotation, [-30.0, 0.0, 0.0]);
        let eye = look_from(&app);
        let expected = Vec3::new(0.75_f32.sqrt(), -0.5, 0.0);
        assert!(eye.direction.abs_diff_eq(expected, 1e-5), "{eye:?}");
        // Forward is where it looks, and level.
        simulate(&mut app, hold(&[Action::Forward], 60));
        let end = feet(&app);
        assert!(end.x > 2.0 && end.z.abs() < 1e-3, "{end}");
        simulate(
            &mut app,
            [Input::default().with_look(Vec2::new(0.0, -9999.0))],
        );
        assert_eq!(place(&app, "eyes").rotation[0], MAX_PITCH);
    }

    #[test]
    fn the_eyes_climb_a_step_smoothly() {
        let step = solid("step", [0.0, 0.14, -3.0], [2.0, 0.28, 4.0]);
        let mut app = app(&format!("{FLOOR}{}{step}", walker(0.0, 0.0)));
        let run = [Action::Forward, Action::Fast];
        simulate(&mut app, hold(&run, 5));
        let (mut feet_jump, mut eye_jump) = (0.0_f32, 0.0_f32);
        for _ in 0..60 {
            let before = (feet(&app).y, look_from(&app).position.y);
            simulate(&mut app, hold(&run, 1));
            feet_jump = feet_jump.max(feet(&app).y - before.0);
            eye_jump = eye_jump.max(look_from(&app).position.y - before.1);
        }
        assert!(feet_jump > 0.07, "{feet_jump}");
        assert!(eye_jump < 0.05, "{eye_jump}");
        let height = look_from(&app).position.y - feet(&app).y;
        assert!((height - 1.65).abs() < 1e-3, "{height}");
        // The camera of the scene was only borrowed to draw it.
        assert_eq!(place(&app, "eyes").position, [0.0, 1.65, 0.0]);
    }

    #[test]
    fn under_a_turned_parent_it_still_walks_where_it_looks() {
        let scene = format!(
            "{FLOOR}(id: \"rig\", components: [Transform(position: (1.0, 0.0, 0.0), \
             rotation: (0.0, 90.0, 0.0), scale: (2.0, 2.0, 2.0))]),\
             (id: \"walker\", parent: \"rig\", components: [Walker()]),"
        );
        let mut app = app(&scene);
        simulate(&mut app, hold(&[Action::Forward], 60));
        // Along the -X of the world, in units of 2 m.
        let end = feet(&app);
        assert!((-1.5..-1.2).contains(&end.z) && end.x.abs() < 1e-3, "{end}");
        app.update(&Input::default(), 0.0);
    }

    /// Jumps against `wall` and slides along it, in many ways, from a floor.
    /// Returns the way of each: how far it went to the side, the steps it spent
    /// in the air and where it ended.
    fn against(wall: &str) -> Vec<(f32, usize, Vec3)> {
        let mut ways = Vec::new();
        for start in 0..12 {
            for (index, side) in [&[][..], &[Action::Right]].into_iter().enumerate() {
                for fast in [false, true] {
                    let z = -1.0 - start as f32 * 0.03;
                    let scene = format!("{FLOOR}{}{wall}", walker(0.0, z));
                    let mut app = app(&scene);
                    let mut actions = [&[Action::Forward], side].concat();
                    if fast {
                        actions.push(Action::Fast);
                    }
                    simulate(&mut app, hold(&actions, start * 2 + 2));
                    let input = hold(&actions, 1).next().unwrap();
                    simulate(&mut app, [input.with_pressed(Action::Jump)]);
                    let mut air = 1;
                    for _ in 0..120 {
                        simulate(&mut app, hold(&actions, 1));
                        air += usize::from(!state(&app).grounded);
                    }
                    let end = feet(&app);
                    assert_eq!(end.x > 1.0, index == 1, "{end}");
                    ways.push((end.x, air, end));
                }
            }
        }
        ways
    }

    #[test]
    fn a_kinematic_wall_is_like_any_other() {
        let wall = |body: &str| {
            format!(
                "(id: \"wall\", components: [Transform(position: (0.0, 1.5, -2.0)), {body} \
                 BoxCollider(size: (30.0, 3.0, 0.045))]),"
            )
        };
        let fixed = against(&wall(""));
        let kinematic = against(&wall("Body(Kinematic),"));
        for (fixed, kinematic) in fixed.iter().zip(&kinematic) {
            let near = (fixed.0 - kinematic.0).abs() < 0.1 && fixed.1.abs_diff(kinematic.1) <= 1;
            assert!(near, "{fixed:?} {kinematic:?}");
            assert!(kinematic.1 < 60 && kinematic.2.y < 0.02, "{kinematic:?}");
        }
    }

    #[test]
    fn a_rising_platform_carries_who_walks_on_it() {
        for speed in [0.5, 2.0, 4.0] {
            let scene = format!(
                "{}(id: \"lift\", components: [Transform(position: (0.0, -0.1, 0.0)), \
                 Body(Kinematic), BoxCollider(size: (6.0, 0.2, 6.0))]),",
                walker(0.0, 0.0)
            );
            let mut app = app(&scene);
            for step in 0..120 {
                let way = if step % 40 < 20 {
                    Action::Forward
                } else {
                    Action::Back
                };
                let entity = app.scene().entity("lift").unwrap();
                let world = app.scene_mut().world_mut();
                let mut lift = world.get_mut::<Transform>(entity).unwrap();
                lift.position[1] += speed / 60.0;
                simulate(&mut app, hold(&[way], 1));
            }
            let height = feet(&app).y - place(&app, "lift").position[1] - 0.1;
            // It follows a step later.
            assert!(height.abs() < 0.03 + speed / 60.0, "{speed}: {height}");
        }
    }

    #[test]
    fn walking_against_an_edge_does_not_hold_it_in_the_air() {
        // Against the edge along a ramp, and the corners of a vise on a bench.
        let slope = ramp(20.0);
        let vise = [
            solid("bench", [0.0, 0.425, -2.0], [4.0, 0.85, 0.65]),
            solid("vise", [0.0, 0.765, -1.6], [0.22, 0.14, 0.18]),
        ]
        .concat();
        let mut longest = 0;
        for (wall, x) in [(&slope, 2.8), (&vise, 0.0)] {
            for start in 0..8 {
                for turn in 0..8 {
                    let x = x + start as f32 * 0.08;
                    let scene = format!("{FLOOR}{}{wall}", walker(x, -0.6));
                    let mut app = app(&scene);
                    let turn = Vec2::new(turn as f32 * -100.0, 0.0);
                    simulate(&mut app, [Input::default().with_look(turn)]);
                    simulate(&mut app, hold(&[Action::Forward], 5));
                    let ahead = Input::default().with_held(Action::Forward);
                    simulate(&mut app, [ahead.with_pressed(Action::Jump)]);
                    let mut hanging = 0;
                    for _ in 0..120 {
                        let before = feet(&app).y;
                        simulate(&mut app, hold(&[Action::Forward], 1));
                        let still = (feet(&app).y - before).abs() < 1e-3;
                        let hangs = still && !state(&app).grounded;
                        hanging = if hangs { hanging + 1 } else { 0 };
                        longest = longest.max(hanging);
                    }
                }
            }
        }
        assert!(longest < 5, "{longest} steps");
    }
}
