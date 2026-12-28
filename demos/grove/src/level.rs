//! The lanterns, the plate and its gate, the portal, the fireflies and what
//! comes back to its place.

use quilha_engine::ecs::entity::Entity;
use quilha_engine::glam::Vec2;
use quilha_engine::{EngineError, Stage};

use crate::stray::Strays;
use crate::{DT, position, sense, set_frame, set_opacity, set_position};

const LANTERNS: usize = 4;
const FIREFLIES: usize = 16;

/// Meters from the ground to the middle of a lantern.
const LANTERN_UP: f32 = 1.15;
/// Meters to a side of a lantern that light it, and below and above its ground.
const NEAR: f32 = 0.9;
const NEAR_UP: (f32, f32) = (-0.5, 2.9);
/// Opacity of the lights, when lit.
const LANTERN_GLOW: f32 = 0.4;
const SWIRL: f32 = 0.55;
const PORTAL_GLOW: f32 = 0.3;
/// Seconds they take to come.
const LANTERN_FADE: f32 = 0.6;
const PORTAL_FADE: f32 = 1.5;

/// Kilograms on the plate that hold the gate open: more than the light crate.
const HEAVY: f32 = 40.0;
/// Those of the walker, as the physics has it.
const WALKER_MASS: f32 = 70.0;
/// Height of the middle of the gate, shut and open: open, it is in the ground.
const SHUT: f32 = 1.5;
const OPEN: f32 = -1.6;
/// Meters per second of the gate, going into the ground and coming back. It
/// slams shut: whoever leaves the plate at a run is still a meter away when it
/// is higher than a jump.
const OPENING: f32 = 2.0;
const SHUTTING: f32 = 16.0;
/// Meters to a side of the gate where it does not come up, not to crush the
/// walker or what was pushed there.
const UNDER: f32 = 0.7;

/// The portal is reached within these of its ring.
const PORTAL_NEAR: f32 = 0.8;
const PORTAL_GROUND: (f32, f32) = (2.3, 5.0);

/// Below this, the walker fell out of the level.
pub const BOTTOM: f32 = -4.0;

#[derive(Clone, Copy)]
struct Lantern {
    post: Entity,
    glow: Entity,
    lit: bool,
}

pub struct Level {
    lanterns: [Lantern; LANTERNS],
    plate: Entity,
    gate: Entity,
    gate_light: Entity,
    portal: Entity,
    swirl: Entity,
    portal_glow: Entity,
    strays: Strays,
    /// The ball, which the strays do not have.
    ball: Entity,
    /// Each with the place it wanders around.
    fireflies: Vec<(Entity, Vec2)>,
    /// Where a walker that falls comes back to.
    safe: Vec2,
    awake: bool,
    reached: bool,
    /// The gate was moving in the last step, and which way: -1 down, 1 up.
    moving: f32,
    /// Steps played, for the fireflies.
    time: u32,
}

/// What happened in a step, to be heard.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Events {
    /// Which lantern was lit, from 0.
    pub lantern: Option<usize>,
    pub gate_started: bool,
    pub portal: bool,
    pub finished: bool,
}

impl Level {
    pub fn new(stage: &mut Stage, start: Vec2) -> Result<Self, EngineError> {
        let lantern = |stage: &Stage, number: usize| -> Result<Lantern, EngineError> {
            Ok(Lantern {
                post: stage.entity(&format!("lantern-{number}"))?,
                glow: stage.entity(&format!("lantern-{number}-glow"))?,
                lit: false,
            })
        };
        let lanterns = [
            lantern(stage, 1)?,
            lantern(stage, 2)?,
            lantern(stage, 3)?,
            lantern(stage, 4)?,
        ];
        let mut fireflies = Vec::new();
        for number in 1..=FIREFLIES {
            let firefly = stage.entity(&format!("firefly-{number}"))?;
            fireflies.push((firefly, position(stage, firefly)));
        }
        Ok(Self {
            lanterns,
            plate: stage.entity("plate")?,
            gate: stage.entity("gate")?,
            gate_light: stage.entity("gate-light")?,
            portal: stage.entity("portal")?,
            swirl: stage.entity("portal-swirl")?,
            portal_glow: stage.entity("portal-glow")?,
            strays: Strays::new(stage)?,
            ball: stage.entity("ball")?,
            fireflies,
            safe: start,
            awake: false,
            reached: false,
            moving: 0.0,
            time: 0,
        })
    }

    pub fn lantern(&self, index: usize) -> Entity {
        self.lanterns[index % LANTERNS].post
    }

    pub fn gate(&self) -> Entity {
        self.gate
    }

    pub fn safe(&self) -> Vec2 {
        self.safe
    }

    #[cfg(test)]
    pub fn lit(&self) -> [bool; LANTERNS] {
        self.lanterns.map(|lantern| lantern.lit)
    }

    /// Kilograms on the plate.
    pub fn load(&self, stage: &Stage, walker: Entity) -> f32 {
        let on = sense::overlaps(stage, self.plate);
        load(on.into_iter().map(|entity| {
            let walks = entity == walker;
            (walks, sense::mass(stage, entity))
        }))
    }

    /// The rules of one step, with the walker at `feet` and `load` kilograms on
    /// the plate.
    pub fn step(&mut self, stage: &mut Stage, feet: Vec2, load: f32) -> Events {
        self.time += 1;
        let mut events = Events::default();
        self.step_lanterns(stage, feet, &mut events);
        self.step_gate(stage, feet, load, &mut events);
        self.step_portal(stage, feet, &mut events);
        self.wander(stage);
        self.strays.step(stage, feet);
        events
    }

    fn step_lanterns(&mut self, stage: &mut Stage, feet: Vec2, events: &mut Events) {
        for (index, lantern) in self.lanterns.iter_mut().enumerate() {
            let post = position(stage, lantern.post);
            let ground = post.y - LANTERN_UP;
            let up = feet.y - ground;
            if !lantern.lit
                && (feet.x - post.x).abs() <= NEAR
                && (NEAR_UP.0..=NEAR_UP.1).contains(&up)
            {
                lantern.lit = true;
                self.safe = Vec2::new(post.x, ground);
                set_frame(stage, lantern.post, 1);
                events.lantern = Some(index);
            }
            let to = if lantern.lit { LANTERN_GLOW } else { 0.0 };
            fade(stage, lantern.glow, to, LANTERN_GLOW * DT / LANTERN_FADE);
        }
    }

    fn step_gate(&mut self, stage: &mut Stage, feet: Vec2, load: f32, events: &mut Events) {
        let gate = position(stage, self.gate);
        let opens = load >= HEAVY;
        set_frame(stage, self.plate, u32::from(opens));
        let below = |at: Vec2| (at.x - gate.x).abs() < UNDER && at.y < SHUT * 2.0;
        let mut loose = self.strays.entities().chain([self.ball]);
        let under = below(feet) || loose.any(|entity| below(position(stage, entity)));
        let to = if opens {
            OPEN
        } else if under {
            gate.y
        } else {
            SHUT
        };
        let step = (to - gate.y).clamp(-OPENING * DT, SHUTTING * DT);
        let way = if step == 0.0 { 0.0 } else { step.signum() };
        events.gate_started = way != 0.0 && way != self.moving;
        self.moving = way;
        // The last step stops exactly there.
        let height = if step == to - gate.y {
            to
        } else {
            gate.y + step
        };
        set_position(stage, self.gate, Vec2::new(gate.x, height));
        let open = ((SHUT - height) / (SHUT - OPEN)).clamp(0.0, 1.0);
        set_opacity(stage, self.gate_light, open);
    }

    fn step_portal(&mut self, stage: &mut Stage, feet: Vec2, events: &mut Events) {
        if !self.awake && self.lanterns.iter().all(|lantern| lantern.lit) {
            self.awake = true;
            events.portal = true;
            set_frame(stage, self.portal, 1);
        }
        for (entity, full) in [(self.swirl, SWIRL), (self.portal_glow, PORTAL_GLOW)] {
            let to = if self.awake { full } else { 0.0 };
            fade(stage, entity, to, full * DT / PORTAL_FADE);
        }
        let ring = position(stage, self.portal);
        if self.awake
            && !self.reached
            && (feet.x - ring.x).abs() <= PORTAL_NEAR
            && (PORTAL_GROUND.0..=PORTAL_GROUND.1).contains(&feet.y)
        {
            self.reached = true;
            events.finished = true;
        }
    }

    /// Each firefly goes around its place, each at its own pace.
    fn wander(&self, stage: &mut Stage) {
        let time = self.time as f32 * DT;
        for (index, &(firefly, home)) in self.fireflies.iter().enumerate() {
            set_position(stage, firefly, home + drift(index, time));
        }
    }

    /// Lanterns out, portal asleep, gate shut.
    pub fn restart(&mut self, stage: &mut Stage, start: Vec2) {
        for lantern in &mut self.lanterns {
            lantern.lit = false;
            set_frame(stage, lantern.post, 0);
            set_opacity(stage, lantern.glow, 0.0);
        }
        set_frame(stage, self.portal, 0);
        set_opacity(stage, self.swirl, 0.0);
        set_opacity(stage, self.portal_glow, 0.0);
        let gate = position(stage, self.gate);
        set_position(stage, self.gate, Vec2::new(gate.x, SHUT));
        set_frame(stage, self.plate, 0);
        set_opacity(stage, self.gate_light, 0.0);
        for &(firefly, home) in &self.fireflies {
            set_position(stage, firefly, home);
        }
        self.strays.restart(stage);
        self.safe = start;
        (self.awake, self.reached, self.moving, self.time) = (false, false, 0.0, 0);
    }
}

/// Meters from its place that a firefly is at.
fn drift(index: usize, time: f32) -> Vec2 {
    let own = index as f32;
    Vec2::new(
        0.35 * (0.7 * time + 1.7 * own).sin() + 0.12 * (1.9 * time + own).sin(),
        0.25 * (0.9 * time + 2.3 * own).sin(),
    )
}

/// What weighs on the plate, of who walks and of the bodies on it.
fn load(on: impl Iterator<Item = (bool, Option<f32>)>) -> f32 {
    on.map(|(walks, mass)| {
        if walks {
            WALKER_MASS
        } else {
            mass.unwrap_or(0.0)
        }
    })
    .sum()
}

/// Moves the opacity of a sprite toward `to`, `by` in a step.
fn fade(stage: &mut Stage, entity: Entity, to: f32, by: f32) {
    let sprite = stage.world.get::<quilha_engine::scene::Sprite>(entity);
    let now = sprite.map_or(0.0, |sprite| sprite.opacity);
    let next = if (to - now).abs() <= by {
        to
    } else {
        now + (to - now).signum() * by
    };
    set_opacity(stage, entity, next);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_walker_and_the_heavy_crate_are_enough_for_the_plate() {
        let of = |on: &[(bool, Option<f32>)]| load(on.iter().copied()) >= HEAVY;
        assert!(!of(&[]));
        assert!(!of(&[(false, Some(8.0)), (false, None)]));
        assert!(of(&[(false, Some(60.0))]));
        assert!(of(&[(true, None)]));
        assert!(of(&[(false, Some(30.0)), (false, Some(10.0))]));
    }

    #[test]
    fn fireflies_stay_close_to_their_places() {
        for index in 0..FIREFLIES {
            for step in 0..3600 {
                let away = drift(index, step as f32 * DT);
                assert!(away.length() < 0.6, "{away}");
            }
        }
        assert_ne!(drift(0, 1.0), drift(1, 1.0));
    }
}
