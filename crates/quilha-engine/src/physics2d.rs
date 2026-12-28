//! What is solid in 2D, in the XY plane, and how it moves.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec2;

/// Where a ray first hits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit2d {
    pub entity: Entity,
    /// Meters from the start of the ray.
    pub distance: f32,
    pub point: Vec2,
    /// Away from the surface, of unit length.
    pub normal: Vec2,
}

/// Something dynamic that was hit in the last step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impact2d {
    pub entity: Entity,
    pub point: Vec2,
    /// Meters per second its speed changed by.
    pub speed: f32,
}

/// The bodies and colliders of a scene, in 2D. Angles are in radians and turn
/// from `+X` to `+Y`.
pub struct Physics2d {}

impl Physics2d {
    pub(crate) fn new() -> Self {
        Self {}
    }

    pub(crate) fn forget_impacts(&mut self) {}

    /// Makes the bodies and colliders match `world`.
    pub(crate) fn sync(&mut self, _world: &mut World) {}

    /// Advances one fixed step: what is dynamic moves and its `Transform` follows.
    pub(crate) fn step(&mut self, _world: &mut World) {}

    /// Puts a body or a walker elsewhere, at rest, with no trail between the two
    /// places.
    pub fn place(&mut self, _world: &mut World, _entity: Entity, _position: Vec2, _angle: f32) {}
}
