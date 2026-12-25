//! The door between the two rooms, which never moves into who walks.

use quilha_engine::Stage;
use quilha_engine::ecs::entity::Entity;
use quilha_engine::glam::Vec3;
use quilha_engine::scene::Transform;

use crate::{DT, SECOND};

/// Degrees to each side.
const OPEN: f32 = 90.0;
/// Seconds to open, starting and stopping gently.
const DURATION: f32 = 0.9;
/// Seconds of it to reach its speed, and as much to stop.
const RAMP: f32 = 0.25;
/// Degrees per second, and per second again.
const SPEED: f32 = OPEN / (DURATION - RAMP);
const ACCELERATION: f32 = SPEED / RAMP;
/// Meters it may go into something loose, which it then pushes.
const PUSH: f32 = 0.03;
/// Degrees it stays away from who walks, and meters, for what turning does not
/// bring closer: the edge of the leaf, and all of it where it stops.
const MARGIN: f32 = 1.0;
const GAP: f32 = 0.004;
/// Steps of not moving after which it gives up. It also does, later, if it only
/// creeps along with someone who leans on it.
const PATIENCE: u32 = SECOND / 2;
/// Steps of moving that make up for one of not moving.
const RELIEF: u32 = 3;

/// Something to be heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorSound {
    Creak,
    Slam,
}

pub struct Door {
    entity: Entity,
    /// Degrees: 0 is closed, positive opens to the storeroom.
    angle: f32,
    target: f32,
    /// Degrees per second.
    speed: f32,
    /// Grows by [`RELIEF`] when it cannot move, and shrinks by 1 when it does.
    blocked: u32,
}

impl Door {
    pub fn new(stage: &Stage) -> Result<Self, quilha_engine::EngineError> {
        let entity = stage.entity("door")?;
        let place = stage.world.get::<Transform>(entity);
        let angle = place.map_or(0.0, |place| place.rotation[1]);
        Ok(Self {
            entity,
            angle,
            target: angle,
            speed: 0.0,
            blocked: 0,
        })
    }

    /// Puts it at rest there at once.
    #[cfg(test)]
    pub fn put(&mut self, stage: &mut Stage, angle: f32) {
        (self.angle, self.target, self.speed, self.blocked) = (angle, angle, 0.0, 0);
        let mut place = stage.world.get_mut::<Transform>(self.entity).unwrap();
        place.rotation[1] = angle;
    }

    #[cfg(test)]
    pub fn angle(&self) -> f32 {
        self.angle
    }

    #[cfg(test)]
    pub fn is_at_rest(&self) -> bool {
        self.angle == self.target
    }

    pub fn entity(&self) -> Entity {
        self.entity
    }

    /// Open, or on its way: using it now closes it.
    pub fn is_open(&self) -> bool {
        self.target != 0.0
    }

    /// Opens it away from someone at `walker`, or closes it.
    pub fn toggle(&mut self, stage: &Stage, walker: Vec3) -> Option<DoorSound> {
        self.target = if self.is_open() {
            0.0
        } else {
            let place = stage.world.get::<Transform>(self.entity);
            let hinge = place.map_or(Vec3::ZERO, |place| Vec3::from_array(place.position));
            let to = walker - hinge;
            // The side of the leaf, which may be ajar, and not that of the wall.
            if to.x.atan2(to.z).to_degrees() > self.angle {
                -OPEN
            } else {
                OPEN
            }
        };
        self.blocked = 0;
        (self.target != self.angle).then_some(DoorSound::Creak)
    }

    /// Moves for one step, after `walker` moved by `walked`.
    pub fn step(&mut self, stage: &mut Stage, walker: Entity, walked: Vec3) -> Option<DoorSound> {
        let left = self.target - self.angle;
        if left == 0.0 {
            return None;
        }
        // As fast as it can still stop from.
        let wanted = (1.8 * ACCELERATION * left.abs()).sqrt().min(SPEED) * left.signum();
        let change = ACCELERATION * DT;
        self.speed += (wanted - self.speed).clamp(-change, change);

        // Slower first: what it pushes needs some time to get out of the way.
        let free = (0..4).find_map(|slower| {
            let speed = self.speed / (1 << slower) as f32;
            let next = self.next(speed);
            let free = !self.is_blocked(stage, next, walker, walked);
            free.then_some((speed, next))
        });
        let Some((speed, next)) = free else {
            self.speed = 0.0;
            self.blocked += RELIEF;
            if self.blocked >= PATIENCE * RELIEF {
                return self.give_up();
            }
            return None;
        };
        self.speed = speed;
        self.blocked = self.blocked.saturating_sub(1);
        self.angle = next;
        if let Some(mut place) = stage.world.get_mut::<Transform>(self.entity) {
            place.rotation[1] = next;
        }
        if next != self.target {
            return None;
        }
        self.speed = 0.0;
        (next == 0.0).then_some(DoorSound::Slam)
    }

    /// The angle after one step at `speed`.
    fn next(&self, speed: f32) -> f32 {
        let next = self.angle + speed * DT;
        // Past it, or so close that it does not show.
        let (before, after) = (self.target - self.angle, self.target - next);
        if after.abs() < 0.05 || before.signum() != after.signum() {
            self.target
        } else {
            next
        }
    }

    /// Opens again if it was closing. If it was opening it stays ajar: trying
    /// again and again would never end.
    fn give_up(&mut self) -> Option<DoorSound> {
        self.blocked = 0;
        if self.target == 0.0 {
            self.target = OPEN.copysign(self.angle);
            return Some(DoorSound::Creak);
        }
        self.target = self.angle;
        None
    }

    fn is_blocked(&self, stage: &Stage, next: f32, walker: Entity, walked: Vec3) -> bool {
        let Some(place) = stage.world.get::<Transform>(self.entity) else {
            return false;
        };
        let at = |angle: f32, moved: Vec3| {
            let mut pose = place.clone();
            pose.rotation[1] = angle;
            pose.position = (Vec3::from_array(pose.position) - moved).to_array();
            stage.physics.would_enter(stage.world, self.entity, &pose)
        };
        let loose = at(next, Vec3::ZERO);
        if loose.iter().any(|&(e, deep)| e != walker && deep > PUSH) {
            return true;
        }
        // Physics still has the walker where it was before this step, so it is
        // the door that goes back by as much.
        let way = next - self.angle;
        let ahead = next + MARGIN.min((self.target - next).abs()).copysign(way);
        let (sin, cos) = ahead.to_radians().sin_cos();
        let outward = Vec3::new(sin, 0.0, cos);
        let onward = Vec3::new(cos, 0.0, -sin) * way.signum();
        [
            (next, Vec3::ZERO),
            (ahead, outward * GAP),
            (ahead, onward * GAP),
        ]
        .into_iter()
        .any(|(angle, gap)| at(angle, walked - gap).iter().any(|&(e, _)| e == walker))
    }
}
