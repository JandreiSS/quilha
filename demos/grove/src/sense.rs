//! What the rules ask of the 2D physics. Kept in one place: most of it is not in
//! the engine yet, and each function then answers that nothing happens.

use quilha_engine::ecs::entity::Entity;
use quilha_engine::glam::Vec2;
use quilha_engine::scene::Transform;
use quilha_engine::{Impact2d, Stage};

/// What overlaps a sensor. Waits for `Physics2d::overlaps`.
pub fn overlaps(_stage: &Stage, _sensor: Entity) -> Vec<Entity> {
    Vec::new()
}

/// Kilograms of a moving body. Waits for `Physics2d::mass`.
pub fn mass(_stage: &Stage, _body: Entity) -> Option<f32> {
    None
}

/// What was hit in the last step. Waits for `Physics2d::impacts`.
pub fn impacts(_stage: &Stage) -> Vec<Impact2d> {
    Vec::new()
}

/// What the walker at `feet` touches just ahead, on the side `way` points to (1
/// is right). Waits for `Physics2d::cast_ray`.
pub fn ahead(_stage: &Stage, _walker: Entity, _feet: Vec2, _way: f32) -> Option<Entity> {
    None
}

/// Says that the rules move `entity` in every step, so that it is drawn between
/// two steps. The engine has no way to ask for that without a body yet, so for
/// now the camera and what follows it jump from step to step.
pub fn glide(_stage: &mut Stage, _entity: Entity) {}

/// Puts a body or a walker elsewhere, at rest. `angle` is in radians.
pub fn put(stage: &mut Stage, entity: Entity, at: Vec2, angle: f32) {
    stage.physics2d.place(stage.world, entity, at, angle);
    // Also without physics, and it agrees with what `place` writes.
    if let Some(mut place) = stage.world.get_mut::<Transform>(entity) {
        place.position[0] = at.x;
        place.position[1] = at.y;
        place.rotation[2] = angle.to_degrees();
    }
}
