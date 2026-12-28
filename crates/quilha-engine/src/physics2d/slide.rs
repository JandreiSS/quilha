//! Moving the capsule of a walker through what is around it: a part of the way
//! at a time, and out of what it touches, along the normal of the touch.
//!
//! Not the controller of rapier: in 2D it takes the angle of a surface with its
//! sign, so that a wall is one on one side only. Here nothing tells one side
//! from the other.

use rapier2d::geometry::{ColliderHandle, Shape};
use rapier2d::math::{Pose, Vector};
use rapier2d::parry::bounding_volume::BoundingVolume;
use rapier2d::parry::query::contact;
use rapier2d::pipeline::QueryPipeline;

use super::{GRAZE, SIDE, WALKER_GAP};

/// Longest part of a movement done at once: far less than any walker is wide.
const PART: f32 = 0.05;
/// Parts of one movement: a speed that only code can ask for may not freeze the game.
const PARTS: f32 = 400.0;
/// Meters of the highest step, for the same reason.
const HIGHEST_STEP: f32 = 2.0;
/// Times that a part is taken out of what it went into.
const ROUNDS: usize = 16;
/// Meters short of the gap that are not worth a push.
const SLACK: f32 = 1e-4;
/// Least `y` of a normal for a touch to hold anything up.
const UPWARD: f32 = 0.1;

/// Something within reach of the capsule.
#[derive(Debug, Clone, Copy)]
pub(super) struct Touch {
    pub handle: ColliderHandle,
    /// Out of it, of unit length.
    pub normal: Vector,
    /// The nearest point of it.
    pub point: Vector,
    pub dist: f32,
    /// Part of a dynamic body.
    pub loose: bool,
}

/// What a movement is doing, which says where a surface sends the capsule.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// Sideways: floors lift it, and what is too steep stops it like a wall.
    Walk,
    /// Down: floors hold it, and it slides down what is too steep.
    Fall,
    Rise,
}

pub(super) struct Slide<'a> {
    pub queries: QueryPipeline<'a>,
    pub shape: &'a dyn Shape,
    /// Radius of the capsule.
    pub radius: f32,
    /// Least `y` of the normal of a floor.
    pub level: f32,
    /// What is loose and was walked into, with the `x` of the normal out of it.
    pub pushed: Vec<(ColliderHandle, f32)>,
}

impl Slide<'_> {
    /// Everything nearer than `reach`.
    pub fn touches(&self, pose: &Pose, reach: f32) -> Vec<Touch> {
        let near = self.shape.compute_aabb(pose).loosened(reach);
        let near = self.queries.intersect_aabb_conservative(near);
        near.filter_map(|(handle, other)| {
            let (at, shape) = (other.position(), other.shape());
            let hit = contact(pose, self.shape, at, shape, reach).ok()??;
            let body = other.parent();
            Some(Touch {
                handle,
                normal: hit.normal2,
                point: hit.point2,
                dist: hit.dist,
                loose: body.is_some_and(|body| self.queries.bodies[body].is_dynamic()),
            })
        })
        .collect()
    }

    fn floor(&self, normal: Vector) -> bool {
        normal.y >= self.level && normal.y > UPWARD
    }

    /// Takes `pose` out of what it is inside of, after it moved by `moved`.
    /// False if there is no way out.
    fn free(&mut self, pose: &mut Pose, moved: Vector, way: Way) -> bool {
        for _ in 0..ROUNDS {
            let mut deepest: Option<Touch> = None;
            for touch in self.touches(pose, WALKER_GAP) {
                let into = moved.dot(touch.normal) < -1e-6;
                if touch.loose && into && touch.normal.x * moved.x < 0.0 {
                    let side = touch.normal.x;
                    if side.abs() > SIDE && !self.pushed.iter().any(|p| p.0 == touch.handle) {
                        self.pushed.push((touch.handle, side));
                    }
                }
                // What is loose and only rests against it is left there.
                let most = if touch.loose && !into {
                    -GRAZE
                } else {
                    WALKER_GAP - SLACK
                };
                if touch.dist < most && deepest.is_none_or(|old| touch.dist < old.dist) {
                    deepest = Some(touch);
                }
            }
            let Some(Touch { normal, dist, .. }) = deepest else {
                return true;
            };
            let need = WALKER_GAP - dist;
            pose.translation += match way {
                Way::Rise => normal * need,
                _ if self.floor(normal) => Vector::new(0.0, need / normal.y),
                Way::Walk if normal.y > 1e-3 && normal.x.abs() > 1e-3 => {
                    Vector::new(need / normal.x, 0.0)
                }
                _ => normal * need,
            };
        }
        false
    }

    fn deepest(&self, pose: &Pose) -> f32 {
        let touches = self.touches(pose, 0.0);
        touches
            .iter()
            .fold(0.0, |least, touch| touch.dist.min(least))
    }

    fn go(&mut self, mut pose: Pose, delta: Vector, way: Way) -> Pose {
        let parts = (delta.length() / PART).ceil().clamp(1.0, PARTS);
        let part = delta / parts;
        for _ in 0..parts as usize {
            let mut next = Pose::from_translation(pose.translation + part);
            if !self.free(&mut next, part, way) && self.deepest(&next) < self.deepest(&pose) - GRAZE
            {
                break;
            }
            pose = next;
        }
        pose
    }

    /// What holds up a capsule at `pose` and is in the way of going lower.
    fn under(&self, pose: &Pose) -> Option<Touch> {
        let touches = self.touches(pose, WALKER_GAP).into_iter();
        touches
            .filter(|touch| touch.normal.y > UPWARD && touch.dist < WALKER_GAP - SLACK)
            .min_by(|a, b| a.dist.total_cmp(&b.dist))
    }

    /// The lowest place without going through anything, at most `most` below
    /// `pose`, and what is there. `None` if there is nothing to rest on.
    fn drop(&self, pose: Pose, most: f32) -> Option<(Pose, Touch)> {
        let at = |down: f32| Pose::from_translation(pose.translation - Vector::Y * down);
        let (mut free, mut down) = (0.0, 0.0);
        while down < most {
            down = (down + PART / 2.0).min(most);
            let Some(mut touch) = self.under(&at(down)) else {
                free = down;
                continue;
            };
            let mut held = down;
            for _ in 0..10 {
                let middle = (free + held) / 2.0;
                match self.under(&at(middle)) {
                    Some(there) => (held, touch) = (middle, there),
                    None => free = middle,
                }
            }
            return Some((at(free), touch));
        }
        None
    }

    fn clear(&self, pose: &Pose) -> bool {
        self.deepest(pose) > -GRAZE
    }

    /// Where walking `side` meters goes if what is in the way is a step of at
    /// most `most`, with a floor on top that is not loose.
    fn step(&self, start: Pose, side: f32, most: f32) -> Option<Pose> {
        let up = start.translation + Vector::Y * most;
        let over = Vector::X * side.signum() * (self.radius + WALKER_GAP);
        let over = Pose::from_translation(up + over);
        let ahead = Pose::from_translation(up + Vector::X * side);
        if ![Pose::from_translation(up), over, ahead]
            .iter()
            .all(|pose| self.clear(pose))
        {
            return None;
        }
        let (top, floor) = self.drop(over, most)?;
        let higher = top.translation.y > start.translation.y + SLACK;
        if !higher || floor.loose || !self.floor(floor.normal) {
            return None;
        }
        let (land, _) = self.drop(ahead, most)?;
        (land.translation.y >= start.translation.y - SLACK).then_some(land)
    }

    /// Moves by `desired`: sideways, then up or down. On the ground it climbs
    /// steps of up to `step` and follows the ground down: that much, or as far as
    /// the steepest floor goes. Returns where it ends and whether it climbed.
    pub fn slide(
        &mut self,
        start: Pose,
        desired: Vector,
        on_ground: bool,
        step: f32,
    ) -> (Pose, bool) {
        let step = step.clamp(0.0, HIGHEST_STEP);
        let across = Vector::new(desired.x, 0.0);
        let mut pose = self.go(start, across, Way::Walk);
        let gone = |pose: &Pose| (pose.translation.x - start.translation.x) * desired.x.signum();
        let mut climbed = false;
        if on_ground
            && step > 0.0
            && gone(&pose) < desired.x.abs() - SLACK
            && !self.pushed.iter().any(|p| p.1 * desired.x < 0.0)
            && let Some(land) = self.step(start, desired.x, step)
            && gone(&land) > gone(&pose)
        {
            (pose, climbed) = (land, true);
        }
        if desired.y != 0.0 {
            let way = if desired.y < 0.0 {
                Way::Fall
            } else {
                Way::Rise
            };
            pose = self.go(pose, Vector::new(0.0, desired.y), way);
        } else if on_ground && !climbed {
            let level = self.level.clamp(UPWARD, 1.0);
            let slant = desired.x.abs() * (1.0 - level * level).sqrt() / level;
            let most = step.max(slant.min(HIGHEST_STEP)) + WALKER_GAP;
            if let Some((down, _)) = self.drop(pose, most) {
                pose = down;
            }
        }
        (pose, climbed)
    }
}
