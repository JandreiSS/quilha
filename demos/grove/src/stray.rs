//! What the level cannot do without and can be pushed to where it is of no use,
//! or in the way. It comes back to its place, so that nobody has to restart.

use quilha_engine::ecs::entity::Entity;
use quilha_engine::glam::Vec2;
use quilha_engine::{EngineError, Stage};

use crate::{DT, position, sense, set_opacity};

/// Seconds lost before it comes back: a fall is over by then.
const PATIENCE: f32 = 1.5;
/// Meters the walker is from its place for it to come back, not to land on it.
const CLEAR: f32 = 1.2;
/// Seconds it takes to show again.
const FADE: f32 = 0.5;

type Lost = fn(Vec2) -> bool;

/// Where each one is of no use.
const LOST: [(&str, Lost); 4] = [
    // Against the wall of the start there is no room to get behind it.
    ("crate-light", |at| at.x < 1.5),
    // Off the plateau they cannot go back up, and on the crate that is the step
    // to it they would close the way.
    ("crate-heavy", |at| at.x < 14.0 && at.y < 2.2),
    ("log", |at| at.x < 14.0 && at.y < 2.2),
    // Past the pivot of the seesaw it holds the wrong end down, and on the
    // ground left of the block nobody can lift it back.
    ("boulder", |at| at.x > 44.6 || (at.x < 39.2 && at.y < 0.9)),
];

struct Stray {
    entity: Entity,
    home: Vec2,
    lost: Lost,
    /// Steps in a row where it is of no use.
    steps: u32,
    /// It is showing again.
    fading: bool,
}

pub struct Strays(Vec<Stray>);

impl Strays {
    pub fn new(stage: &mut Stage) -> Result<Self, EngineError> {
        let strays = LOST.iter().map(|&(id, lost)| {
            let entity = stage.entity(id)?;
            Ok(Stray {
                entity,
                home: position(stage, entity),
                lost,
                steps: 0,
                fading: false,
            })
        });
        strays.collect::<Result<_, _>>().map(Self)
    }

    pub fn entities(&self) -> impl Iterator<Item = Entity> + '_ {
        self.0.iter().map(|stray| stray.entity)
    }

    /// One step, with the walker at `feet`.
    pub fn step(&mut self, stage: &mut Stage, feet: Vec2) {
        for stray in &mut self.0 {
            let at = position(stage, stray.entity);
            stray.steps = if (stray.lost)(at) { stray.steps + 1 } else { 0 };
            if stray.steps as f32 * DT >= PATIENCE && feet.distance(stray.home) > CLEAR {
                sense::put(stage, stray.entity, stray.home, 0.0);
                stage.cut(stray.entity);
                set_opacity(stage, stray.entity, 0.0);
                stray.steps = 0;
                stray.fading = true;
            } else if stray.fading {
                let sprite = stage
                    .world
                    .get::<quilha_engine::scene::Sprite>(stray.entity);
                let shown = sprite.map_or(1.0, |sprite| sprite.opacity) + DT / FADE;
                set_opacity(stage, stray.entity, shown.min(1.0));
                stray.fading = shown < 1.0;
            }
        }
    }

    /// The rules are put back at the start, and the game moves what was lost.
    pub fn restart(&mut self, stage: &mut Stage) {
        for stray in &mut self.0 {
            set_opacity(stage, stray.entity, 1.0);
            (stray.steps, stray.fading) = (0, false);
        }
    }
}
