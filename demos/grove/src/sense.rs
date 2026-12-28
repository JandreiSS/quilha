//! What the rules ask of the 2D physics. Kept in one place.

use quilha_engine::ecs::entity::Entity;
use quilha_engine::glam::Vec2;
use quilha_engine::scene::Walker2d;
use quilha_engine::{Impact2d, Stage};

/// Meters above the feet that a walker feels ahead at: below the top of what is
/// low, as the ball.
const FEEL_UP: f32 = 0.3;
/// Meters past its side that it feels.
const FEEL_PAST: f32 = 0.1;

/// What overlaps a sensor.
pub fn overlaps(stage: &Stage, sensor: Entity) -> Vec<Entity> {
    stage.physics2d.overlaps(sensor)
}

/// Kilograms of a moving body.
pub fn mass(stage: &Stage, body: Entity) -> Option<f32> {
    stage.physics2d.mass(body)
}

/// What was hit in the last step.
pub fn impacts(stage: &Stage) -> Vec<Impact2d> {
    stage.physics2d.impacts().to_vec()
}

/// What the walker at `feet` touches just ahead, on the side `way` points to (1
/// is right).
pub fn ahead(stage: &Stage, walker: Entity, feet: Vec2, way: f32) -> Option<Entity> {
    let radius = stage.world.get::<Walker2d>(walker)?.radius;
    let from = feet + Vec2::new(0.0, FEEL_UP);
    let toward = Vec2::new(way, 0.0);
    let reach = radius + FEEL_PAST;
    let hit = stage
        .physics2d
        .cast_ray(from, toward, reach, Some(walker))?;
    Some(hit.entity)
}

/// Puts a body or a walker elsewhere, at rest. `angle` is in radians.
pub fn put(stage: &mut Stage, entity: Entity, at: Vec2, angle: f32) {
    stage.physics2d.place(stage.world, entity, at, angle);
}
