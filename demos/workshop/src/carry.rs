//! Taking light things in the hands, which stay solid to everything else.

use quilha_engine::ecs::entity::Entity;
use quilha_engine::glam::{EulerRot, Quat, Vec3};
use quilha_engine::scene::Transform;
use quilha_engine::{Eye, Stage, WalkerState};

use crate::{DT, SECOND};

/// Kilograms.
const HEAVIEST: f32 = 15.0;
/// Meters from the eyes to its center.
const DISTANCE: f32 = 1.3;
/// Part of the way to its place, per second, for what weighs nothing.
const PULL: f32 = 12.0;
/// Meters per second, besides those of who carries it.
const FASTEST: f32 = 6.0;
/// Radians per second.
const FASTEST_TURN: f32 = 10.0;
/// Meters per second of change in one step: enough to follow the hands, and not
/// to squeeze things into each other.
const STRENGTH: f32 = 1.5;
/// Meters from its place at which it slips, if it lasts for `SLIP` steps:
/// turning around fast leaves it behind for a moment. So does losing sight of
/// it, or it would follow from the other side of a wall.
const TOO_FAR: f32 = 0.9;
const SLIP: u32 = SECOND / 3;
/// Kilograms up to which the weight is not felt.
const EASY: f32 = 3.0;
/// Of the pull, for the heaviest things.
const WEAKEST: f32 = 0.5;
/// Kilograms times meters per second it keeps when let go, and the most meters
/// per second: light things fly farther.
const THROW: f32 = 36.0;
const FASTEST_THROW: f32 = 7.0;

#[derive(Default)]
pub struct Carry {
    held: Option<Held>,
}

struct Held {
    entity: Entity,
    /// How it is turned, seen by who carries it.
    turn: Quat,
    /// Steps in a row it was too far, or behind something.
    lost: u32,
}

/// Whether hands can lift it.
pub fn is_light(stage: &Stage, entity: Entity) -> bool {
    let mass = stage.physics.mass(entity);
    mass.is_some_and(|mass| mass <= HEAVIEST)
}

impl Carry {
    pub fn held(&self) -> Option<Entity> {
        self.held.as_ref().map(|held| held.entity)
    }

    pub fn take(&mut self, stage: &mut Stage, entity: Entity, eye: Eye) {
        let Some(turn) = turn(stage, entity) else {
            return;
        };
        stage.physics.set_carried(entity, true);
        self.held = Some(Held {
            entity,
            turn: facing(eye).inverse() * turn,
            lost: 0,
        });
    }

    pub fn let_go(&mut self, stage: &mut Stage) {
        let Some(Held { entity, .. }) = self.held.take() else {
            return;
        };
        if let Some([linear, angular]) = stage.physics.velocity(entity) {
            let mass = stage.physics.mass(entity).unwrap_or(HEAVIEST);
            let linear = linear.clamp_length_max((THROW / mass).min(FASTEST_THROW));
            stage.physics.set_velocity(entity, linear, angular);
        }
        stage.physics.set_carried(entity, false);
    }

    /// Brings it along for one step. Returns whether it slipped.
    pub fn step(&mut self, stage: &mut Stage, walker: Entity, eye: Eye) -> bool {
        let Some(held) = &mut self.held else {
            return false;
        };
        let entity = held.entity;
        let (Some(at), Some(now), Some([linear, _])) = (
            stage.world.get::<Transform>(entity),
            turn(stage, entity),
            stage.physics.velocity(entity),
        ) else {
            self.held = None;
            return false;
        };
        let at = Vec3::from_array(at.position);
        let way = eye.position + eye.direction * DISTANCE - at;
        let lost = way.length() > TOO_FAR || is_hidden(stage, walker, eye, entity, at);
        held.lost = if lost { held.lost + 1 } else { 0 };
        if held.lost >= SLIP {
            self.let_go(stage);
            return true;
        }

        // Heavy things take longer to follow the hands.
        let mass = stage.physics.mass(entity).unwrap_or(HEAVIEST);
        let pull = PULL * (EASY / mass).sqrt().clamp(WEAKEST, 1.0);
        let walking = stage.world.get::<WalkerState>(walker);
        let walking = walking.map_or(Vec3::ZERO, |state| state.velocity.with_y(0.0));
        let wanted = walking + (way * pull).clamp_length_max(FASTEST);
        // Held up against gravity too, which acts after this.
        let change = (wanted - linear).clamp_length_max(STRENGTH) + Vec3::Y * GRAVITY * DT;

        let mut left = facing(eye) * held.turn * now.inverse();
        if left.w < 0.0 {
            left = -left;
        }
        let spin = (left.to_scaled_axis() * pull).clamp_length_max(FASTEST_TURN);
        stage.physics.set_velocity(entity, linear + change, spin);
        false
    }
}

const GRAVITY: f32 = 9.81;

/// Whether a wall, the door or anything else that is not loose is between the
/// eyes and the center of `entity`.
fn is_hidden(stage: &Stage, walker: Entity, eye: Eye, entity: Entity, at: Vec3) -> bool {
    let way = at - eye.position;
    let Some(direction) = way.try_normalize() else {
        return false;
    };
    let hit = stage
        .physics
        .cast_ray(eye.position, direction, way.length(), Some(walker));
    hit.is_some_and(|hit| hit.entity != entity && stage.physics.mass(hit.entity).is_none())
}

/// Where someone looks, without up and down.
fn facing(eye: Eye) -> Quat {
    Quat::from_rotation_y((-eye.direction.x).atan2(-eye.direction.z))
}

fn turn(stage: &Stage, entity: Entity) -> Option<Quat> {
    let [x, y, z] = stage.world.get::<Transform>(entity)?.rotation;
    let [x, y, z] = [x, y, z].map(f32::to_radians);
    Some(Quat::from_euler(EulerRot::YXZ, y, x, z))
}
