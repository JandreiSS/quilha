//! How the walker stands in each frame of `walker.png`. The painter draws them
//! and the game reads where the neck is, for the scarf.
//!
//! In meters from the feet, facing right.

use std::f32::consts::{PI, TAU};

use quilha_engine::glam::{Vec2, vec2};

/// Frames of `walker.png`: the first and how many. Each one but the last two
/// goes around.
pub const IDLE: (u32, u32) = (0, 24);
pub const WALK: (u32, u32) = (24, 16);
/// From leaving the ground, through the top of a jump, to a long fall.
pub const AIR: (u32, u32) = (40, 16);
pub const PUSH: (u32, u32) = (56, 12);
/// Knees bent after a fall.
pub const LAND: u32 = 68;

/// The frame of [`AIR`] at the top of a jump.
pub const TOP: u32 = AIR.0 + 8;
/// The last frame of [`AIR`].
pub const FALLING: u32 = AIR.0 + AIR.1 - 1;
/// A walk is left from the nearest of these frames of it.
pub const QUARTER: u32 = WALK.1 / 4;

/// Drawings between two others, so that no pose jumps to the next: from a frame,
/// to a frame, and how many. They come one after the other from [`FIRST_BLEND`],
/// and are also shown backwards.
pub const BLENDS: [(u32, u32, u32); 24] = [
    (IDLE.0, WALK.0, 3),
    (IDLE.0, WALK.0 + QUARTER, 3),
    (IDLE.0, WALK.0 + 2 * QUARTER, 3),
    (IDLE.0, WALK.0 + 3 * QUARTER, 3),
    (WALK.0, AIR.0, 3),
    (WALK.0 + QUARTER, AIR.0, 3),
    (WALK.0 + 2 * QUARTER, AIR.0, 3),
    (WALK.0 + 3 * QUARTER, AIR.0, 3),
    (WALK.0, TOP, 3),
    (WALK.0 + QUARTER, TOP, 3),
    (WALK.0 + 2 * QUARTER, TOP, 3),
    (WALK.0 + 3 * QUARTER, TOP, 3),
    // The lamp goes from one side to the other.
    (WALK.0, PUSH.0, 5),
    (WALK.0 + QUARTER, PUSH.0, 5),
    (WALK.0 + 2 * QUARTER, PUSH.0, 5),
    (WALK.0 + 3 * QUARTER, PUSH.0, 5),
    (WALK.0 + QUARTER, PUSH.0 + PUSH.1 / 2, 5),
    (IDLE.0, PUSH.0, 5),
    (IDLE.0, PUSH.0 + PUSH.1 / 2, 5),
    (IDLE.0, AIR.0, 3),
    (FALLING, LAND, 3),
    (LAND, IDLE.0, 3),
    // Who lands running, or stops pushing, is ahead in the stride by then.
    (FALLING, WALK.0 + QUARTER, 3),
    (LAND, WALK.0, 3),
];
pub const FIRST_BLEND: u32 = LAND + 1;

/// Of `walker.png`.
pub const COLUMNS: usize = 13;
pub const ROWS: usize = 12;

pub const HIP: Vec2 = vec2(0.0, 0.5);
const NECK: Vec2 = vec2(0.0, 0.88);

#[derive(Debug, Clone, Copy)]
pub struct Foot {
    /// Of the ankle.
    pub at: Vec2,
    /// Degrees; the toes go up with a larger one.
    pub pitch: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Pose {
    /// How far the body is from where it stands.
    pub shift: Vec2,
    /// Degrees that the body leans forward.
    pub lean: f32,
    pub near: Foot,
    pub far: Foot,
    pub near_hand: Vec2,
    pub far_hand: Vec2,
    /// Degrees that the lamp swings.
    pub lamp: f32,
    /// How far back and up the end of the cape goes.
    pub cape: Vec2,
}

impl Foot {
    fn mix(self, to: Self, t: f32) -> Self {
        Self {
            at: self.at.lerp(to.at, t),
            pitch: self.pitch + (to.pitch - self.pitch) * t,
        }
    }
}

impl Pose {
    fn mix(self, to: Self, t: f32) -> Self {
        Self {
            shift: self.shift.lerp(to.shift, t),
            lean: self.lean + (to.lean - self.lean) * t,
            near: self.near.mix(to.near, t),
            far: self.far.mix(to.far, t),
            near_hand: self.near_hand.lerp(to.near_hand, t),
            far_hand: self.far_hand.lerp(to.far_hand, t),
            lamp: self.lamp + (to.lamp - self.lamp) * t,
            cape: self.cape.lerp(to.cape, t),
        }
    }

    pub fn neck(&self) -> Vec2 {
        let turn = Vec2::from_angle(-self.lean.to_radians());
        HIP + turn.rotate(NECK - HIP) + self.shift
    }
}

/// Of a frame. Those past the last blend are as the first one.
pub fn pose(frame: usize) -> Pose {
    let frame = frame as u32;
    let part = |(first, count): (u32, u32)| (frame - first) as f32 / count as f32;
    if frame < WALK.0 {
        idle(part(IDLE))
    } else if frame < AIR.0 {
        walk(part(WALK))
    } else if frame < PUSH.0 {
        air((frame - AIR.0) as f32 / (AIR.1 - 1) as f32)
    } else if frame < LAND {
        push(part(PUSH))
    } else if frame == LAND {
        land()
    } else {
        let mut first = FIRST_BLEND;
        for (from, to, count) in BLENDS {
            if frame < first + count {
                let t = (frame - first + 1) as f32 / (count + 1) as f32;
                return pose(from as usize).mix(pose(to as usize), t);
            }
            first += count;
        }
        idle(0.0)
    }
}

const ANKLE: f32 = 0.075;

fn stand(x: f32) -> Foot {
    Foot {
        at: vec2(x, ANKLE),
        pitch: 0.0,
    }
}

fn smooth(from: f32, to: f32, value: f32) -> f32 {
    let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A leg at some moment of the step: half of it on the ground, going back.
fn step(moment: f32, reach: f32, lift: f32) -> Foot {
    let t = moment.rem_euclid(1.0);
    if t < 0.5 {
        let k = t * 2.0;
        let x = reach * (1.0 - 2.0 * k);
        // It lands on the heel and leaves from the toes.
        let heel = smooth(0.62, 1.0, k);
        let pitch = 20.0 * smooth(0.22, 0.0, k) - 42.0 * heel;
        Foot {
            at: vec2(x, ANKLE + 0.075 * heel + 0.012 * smooth(0.22, 0.0, k)),
            pitch,
        }
    } else {
        let k = (t - 0.5) * 2.0;
        let x = -reach + 2.0 * reach * (k * k * (3.0 - 2.0 * k));
        let up = (k * PI).sin();
        Foot {
            at: vec2(x, ANKLE + 0.075 * (1.0 - k).powi(2) + up * lift),
            pitch: -46.0 + 66.0 * smooth(0.1, 0.95, k),
        }
    }
}

fn idle(t: f32) -> Pose {
    let breath = (t * TAU).sin();
    Pose {
        shift: vec2(0.0, 0.007 * breath - 0.004),
        lean: 1.0 - 0.8 * breath,
        near: stand(-0.07),
        far: stand(0.1),
        near_hand: vec2(-0.02, 0.49 + 0.008 * breath),
        far_hand: vec2(0.31, 0.69 + 0.013 * breath),
        lamp: 3.0 * (t * TAU + 0.8).sin(),
        cape: vec2(0.012 * breath, 0.004 * breath),
    }
}

fn walk(t: f32) -> Pose {
    let swing = (t * TAU).cos();
    let bob = -(t * 2.0 * TAU).cos();
    Pose {
        shift: vec2(0.01, 0.022 * bob - 0.022),
        lean: 8.0 - 1.5 * bob,
        near: step(t, 0.3, 0.13),
        far: step(t + 0.5, 0.3, 0.13),
        near_hand: vec2(
            0.02 - 0.25 * swing,
            0.53 + 0.06 * swing * swing - 0.035 * swing,
        ),
        far_hand: vec2(0.33 + 0.035 * swing, 0.73 + 0.02 * bob),
        lamp: -9.0 + 10.0 * (t * 2.0 * TAU - 0.7).sin(),
        // Once in a stride: with every foot it would tremble.
        cape: vec2(
            -0.12 - 0.02 * (t * TAU).sin(),
            0.035 + 0.02 * (t * TAU - 1.2).sin(),
        ),
    }
}

/// From leaving the ground, at 0, to a long fall, at 1.
fn air(t: f32) -> Pose {
    let foot = |x: f32, y: f32, pitch: f32| Foot {
        at: vec2(x, y),
        pitch,
    };
    let keys = [
        Pose {
            shift: vec2(0.02, 0.06),
            lean: 6.0,
            near: foot(-0.16, 0.06, -55.0),
            far: foot(0.17, 0.27, -12.0),
            near_hand: vec2(-0.27, 0.72),
            far_hand: vec2(0.33, 0.95),
            lamp: -4.0,
            cape: vec2(-0.05, -0.05),
        },
        Pose {
            shift: vec2(0.01, 0.07),
            lean: 4.0,
            near: foot(-0.09, 0.2, -42.0),
            far: foot(0.14, 0.31, -20.0),
            near_hand: vec2(-0.3, 0.8),
            far_hand: vec2(0.32, 0.98),
            lamp: 4.0,
            cape: vec2(-0.09, 0.0),
        },
        Pose {
            shift: vec2(0.0, 0.05),
            lean: 0.0,
            near: foot(-0.13, 0.19, -28.0),
            far: foot(0.13, 0.2, -14.0),
            near_hand: vec2(-0.34, 0.92),
            far_hand: vec2(0.35, 0.96),
            lamp: 6.0,
            cape: vec2(-0.16, 0.12),
        },
        Pose {
            shift: vec2(0.0, 0.04),
            lean: -2.0,
            near: foot(-0.12, 0.08, -18.0),
            far: foot(0.14, 0.14, 4.0),
            near_hand: vec2(-0.36, 1.01),
            far_hand: vec2(0.36, 1.0),
            lamp: 10.0,
            cape: vec2(-0.2, 0.24),
        },
    ];
    let at = t.clamp(0.0, 1.0) * 3.0;
    let key = (at as usize).min(2);
    keys[key].mix(keys[key + 1], at - key as f32)
}

fn push(t: f32) -> Pose {
    let bob = -(t * 2.0 * TAU).cos();
    let back = |foot: Foot| Foot {
        at: foot.at - vec2(0.19, 0.0),
        ..foot
    };
    Pose {
        shift: vec2(-0.17, 0.012 * bob - 0.045),
        lean: 21.0,
        near: back(step(t, 0.2, 0.08)),
        far: back(step(t + 0.5, 0.2, 0.08)),
        near_hand: vec2(0.27, 0.79),
        far_hand: vec2(-0.4, 0.62 + 0.01 * bob),
        lamp: 6.0 * (t * TAU).sin(),
        cape: vec2(-0.05 - 0.012 * (t * TAU).sin(), 0.02),
    }
}

fn land() -> Pose {
    Pose {
        shift: vec2(-0.02, -0.09),
        lean: 11.0,
        near: stand(-0.1),
        far: stand(0.14),
        near_hand: vec2(-0.2, 0.66),
        far_hand: vec2(0.35, 0.74),
        lamp: 5.0,
        cape: vec2(-0.06, 0.05),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_has_room_for_every_frame() {
        let blends: u32 = BLENDS.iter().map(|&(_, _, count)| count).sum();
        let frames = (FIRST_BLEND + blends) as usize;
        assert!(frames <= COLUMNS * ROWS, "{frames}");
        const { assert!(COLUMNS * ROWS <= 256, "more than an image may have") };
    }
}
