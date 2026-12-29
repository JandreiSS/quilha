//! The two tails of the scarf: lines of points that hang from the neck, with
//! weight and the drag of the air, drawn as many thin pieces of wool.
//!
//! Only for the eyes: nothing of the game depends on them. They move in the same
//! steps as the rest and by the same numbers, so they repeat too.

use std::f32::consts::TAU;

use quilha_engine::ecs::entity::Entity;
use quilha_engine::glam::{Vec2, vec2};
use quilha_engine::scene::{Sprite, Transform};
use quilha_engine::{EngineError, Stage};

use crate::{DT, poses, set_position};

/// Pieces of each tail in `scarf.png`, which has those of the long one first.
pub const LONG: usize = 28;
pub const SHORT: usize = 20;
/// Meters of a tail that each piece is for, and of its picture, which goes under
/// its neighbors.
pub const PIECE: f32 = 0.01875;
pub const PICTURE: Vec2 = vec2(0.1, 0.15);
/// Half of the width of a tail at its tip, in meters.
pub const THICK: f32 = 0.05;

/// Straight parts of the line of a tail.
const LINKS: usize = 8;
/// From the middle of the neck, where the tails leave it.
const KNOT: Vec2 = vec2(-0.05, 0.015);
/// Meters per second that the knot moves over the body, as a frame changes to
/// another or the walker turns.
const KNOT_SPEED: f32 = 1.8;
/// Meters in one step that only being put elsewhere explains.
const ELSEWHERE: f32 = 0.6;

/// Meters per second squared.
const WEIGHT: f32 = 9.8;
/// The same: the back and the cape do not let the tails hang straight down.
const BACK: f32 = 7.5;
/// The back and the cape, which the tails lie on: meters out from the knot, and
/// how much more for each meter below it when the body is upright.
const CAPE: (f32, f32) = (0.13, 0.28);
/// The part of the way out of them that a point goes in a step.
const OUT: f32 = 0.45;
/// The part that the air takes from the speed in a second: always, and for each
/// meter per second through it.
const DRAG: (f32, f32) = (2.6, 1.0);
/// Meters per second of the evening breeze.
const BREEZE: f32 = 0.35;
/// How much the air makes them wave, for each meter per second through it, and
/// the speed from which it grows no more.
const WAVE: f32 = 2.2;
const WAVE_SPEED: f32 = 6.0;
/// Radians that a link turns at most from the one before: wool does not fold.
const BEND: f32 = 0.5;
/// The most that the first link turns in a step, and that each one turns over the
/// one before, in radians. It bounds how far the tip goes.
const SWING: (f32, f32) = (0.24, 0.08);
/// Meters per second that a point has at most.
const FASTEST: f32 = 14.0;
/// Of the time it takes for the back to be at the other side, in a step.
const TURN: f32 = 0.14;

/// Where the light of the sun comes from, as in the pictures.
const SUN: Vec2 = vec2(0.77, 0.64);

struct Tail {
    link: f32,
    /// Of its wave, from 0 to 1.
    late: f32,
    points: [Vec2; LINKS + 1],
    before: [Vec2; LINKS + 1],
    /// Each piece in the two lights.
    pieces: Vec<[Entity; 2]>,
}

pub struct Scarf {
    tails: [Tail; 2],
    /// From the feet.
    knot: Vec2,
    /// Where the back is: from -1, at the left, to 1.
    back: f32,
    /// Turns of the wave and seconds of the breeze.
    wave: f32,
    time: f32,
}

impl Scarf {
    /// Replaces the sprite that stands for it in the scene.
    pub fn new(stage: &mut Stage, feet: Vec2) -> Result<Self, EngineError> {
        let model = stage.entity("walker-scarf")?;
        let picture = stage.world.entity_mut(model).take::<Sprite>();
        let picture = picture.unwrap_or_default();
        let mut tail = |pieces: usize, first: usize, order: f32, late: f32| Tail {
            link: pieces as f32 * PIECE / LINKS as f32,
            late,
            points: [Vec2::ZERO; LINKS + 1],
            before: [Vec2::ZERO; LINKS + 1],
            pieces: (0..pieces)
                .map(|piece| {
                    [0, 1].map(|light| {
                        let sprite = Sprite {
                            frame: (light * (LONG + SHORT) + first + piece) as f32,
                            order: picture.order + order + (piece * 2 + light) as f32 * 0.005,
                            ..picture.clone()
                        };
                        stage.world.spawn((sprite, Transform::default())).id()
                    })
                })
                .collect(),
        };
        let mut scarf = Self {
            tails: [tail(LONG, 0, 0.0, 0.0), tail(SHORT, LONG, -1.0, 0.22)],
            knot: Vec2::ZERO,
            back: -1.0,
            wave: 0.0,
            time: 0.0,
        };
        scarf.restart(stage, feet, false);
        Ok(scarf)
    }

    /// At rest on the walker, who has just been put at `feet`.
    pub fn restart(&mut self, stage: &mut Stage, feet: Vec2, left: bool) {
        self.settle(feet, 0, left);
        self.show(stage);
        for piece in self.tails.iter().flat_map(|tail| &tail.pieces) {
            piece.iter().for_each(|&entity| stage.cut(entity));
        }
    }

    /// One step, with the walker at `feet` in a frame of `walker.png`.
    pub fn step(&mut self, stage: &mut Stage, feet: Vec2, frame: u32, left: bool) {
        let before = self.tails[0].points[0] - self.knot;
        if feet.distance(before) > ELSEWHERE {
            self.settle(feet, frame, left);
            self.show(stage);
            for piece in self.tails.iter().flat_map(|tail| &tail.pieces) {
                piece.iter().for_each(|&entity| stage.cut(entity));
            }
            return;
        }
        self.advance(feet, frame, left);
        self.show(stage);
    }

    fn settle(&mut self, feet: Vec2, frame: u32, left: bool) {
        self.back = if left { 1.0 } else { -1.0 };
        (self.wave, self.time) = (0.0, 0.0);
        self.knot = knot(frame, left);
        for tail in &mut self.tails {
            let along = vec2(self.back, -1.0).normalize() * tail.link;
            tail.points = std::array::from_fn(|i| feet + self.knot + along * i as f32);
            tail.before = tail.points;
        }
        for _ in 0..120 {
            self.advance(feet, frame, left);
        }
    }

    fn advance(&mut self, feet: Vec2, frame: u32, left: bool) {
        let way = knot(frame, left) - self.knot;
        self.knot += way.clamp_length_max(KNOT_SPEED * DT);
        let back = if left { 1.0 } else { -1.0 };
        self.back += (back - self.back).clamp(-TURN, TURN);
        self.time += DT;
        let gust = 1.0 + 0.7 * (self.time * 0.9).sin() + 0.5 * (self.time * 2.1 + 1.0).sin();
        let wind = vec2(self.back * BREEZE * gust, 0.0);
        let root = feet + self.knot;
        let through = (wind - (root - self.tails[0].points[0]) / DT).length();
        self.wave = (self.wave + (0.55 + 0.3 * through.min(WAVE_SPEED)) * DT).fract();
        let pull = vec2(self.back * BACK, -WEIGHT);
        let slope = CAPE.1 + poses::pose(frame as usize).lean.to_radians().tan();
        for tail in &mut self.tails {
            tail.advance(root, pull, wind, self.wave, (self.back, slope));
        }
    }

    fn show(&self, stage: &mut Stage) {
        for tail in &self.tails {
            let count = tail.pieces.len() as f32;
            for (i, piece) in tail.pieces.iter().enumerate() {
                let (at, along) = tail.place((i as f32 + 0.5) / count);
                // The second light is as strong as the first one is not.
                let lit = along.perp().dot(SUN);
                for (entity, opacity) in piece.iter().zip([1.0, 0.5 - 0.5 * lit]) {
                    set_position(stage, *entity, at);
                    if let Some(mut place) = stage.world.get_mut::<Transform>(*entity) {
                        place.rotation[2] = along.to_angle().to_degrees();
                    }
                    crate::set_opacity(stage, *entity, opacity.clamp(0.0, 1.0));
                }
            }
        }
    }

    /// Of the points of the long tail and of the short one.
    #[cfg(test)]
    pub fn points(&self) -> [Vec<Vec2>; 2] {
        [0, 1].map(|i| self.tails[i].points.to_vec())
    }

    #[cfg(test)]
    pub fn entities(&self) -> Vec<Entity> {
        let pieces = self.tails.iter().flat_map(|tail| &tail.pieces);
        pieces.flatten().copied().collect()
    }
}

/// Where the tails leave the neck, from the feet.
fn knot(frame: u32, left: bool) -> Vec2 {
    let at = poses::pose(frame as usize).neck() + KNOT;
    vec2(if left { -at.x } else { at.x }, at.y)
}

impl Tail {
    fn advance(
        &mut self,
        root: Vec2,
        pull: Vec2,
        wind: Vec2,
        wave: f32,
        (back, slope): (f32, f32),
    ) {
        let now = self.points;
        // The points that lie on the back.
        let mut held = [false; LINKS + 1];
        self.points[0] = root;
        for i in 1..=LINKS {
            let part = i as f32 / LINKS as f32;
            let speed = ((now[i] - self.before[i]) / DT).clamp_length_max(FASTEST);
            let air = wind - speed;
            let through = air.length();
            // Waves that go from the neck to the tip, across the air.
            let moment = (wave - part * 0.8 + self.late) * TAU;
            let across = air.normalize_or_zero().perp();
            let push = across * moment.sin() * WAVE * through.min(WAVE_SPEED) * part;
            let drag = (DRAG.0 + DRAG.1 * through) * DT;
            // The drag at the end of the step, which never overshoots.
            let speed = (speed + (pull + push) * DT + wind * drag) / (1.0 + drag);
            let mut point = now[i] + speed * DT;
            let below = root.y - point.y;
            if below > 0.0 {
                let out = (CAPE.0 + slope * below) * part.min(0.5) * 2.0;
                let inside = out - (point.x - root.x) * back.signum();
                // Less while turning, when it is to the front.
                point.x += inside.max(0.0) * OUT * back;
                held[i] = inside > 0.0;
            }
            self.points[i] = point;
        }
        for _ in 0..10 {
            for i in 0..LINKS {
                let apart = self.points[i + 1] - self.points[i];
                let long = apart.length().max(1e-6);
                let fix = apart * ((long - self.link) / long);
                if i == 0 {
                    self.points[1] -= fix;
                } else {
                    self.points[i] += fix * 0.5;
                    self.points[i + 1] -= fix * 0.5;
                }
            }
        }
        // Last, from the neck, the exact length and no fold.
        let angles = |points: &[Vec2; LINKS + 1]| -> [f32; LINKS] {
            let mut last = Vec2::X;
            std::array::from_fn(|i| {
                let along = (points[i + 1] - points[i]).normalize_or(last);
                let turn = last.angle_to(along);
                last = along;
                turn
            })
        };
        let (was, wanted) = (angles(&now), angles(&self.points));
        let mut angle = 0.0;
        for i in 0..LINKS {
            angle += if i == 0 {
                // The short way around.
                let turn = Vec2::from_angle(was[0]).angle_to(Vec2::from_angle(wanted[0]));
                was[0] + turn.clamp(-SWING.0, SWING.0)
            } else {
                let turn = wanted[i].clamp(-BEND, BEND) - was[i];
                was[i] + turn.clamp(-SWING.1, SWING.1)
            };
            self.points[i + 1] = self.points[i] + Vec2::from_angle(angle) * self.link;
        }
        self.before = now;
        // The back holds them, but does not throw them: they go on with it.
        for i in (1..=LINKS).filter(|&i| held[i]) {
            let still = self.points[i] - (root - now[0]);
            self.before[i] = vec2(still.x, now[i].y.max(still.y));
        }
    }

    /// The place at `t` of the way to the tip, on a smooth line through the
    /// points, and where the line goes there.
    fn place(&self, t: f32) -> (Vec2, Vec2) {
        let at = t.clamp(0.0, 1.0) * LINKS as f32;
        let link = (at as usize).min(LINKS - 1);
        let k = at - link as f32;
        let p = &self.points;
        let (b, c) = (p[link], p[link + 1]);
        let a = if link == 0 { 2.0 * b - c } else { p[link - 1] };
        let d = p.get(link + 2).copied().unwrap_or(2.0 * c - b);
        let (one, two, three) = (
            c - a,
            2.0 * a - 5.0 * b + 4.0 * c - d,
            3.0 * (b - c) + d - a,
        );
        let place = b + 0.5 * k * (one + k * (two + k * three));
        let along = one + k * (2.0 * two + k * 3.0 * three);
        (place, along.normalize_or(Vec2::NEG_Y))
    }
}
