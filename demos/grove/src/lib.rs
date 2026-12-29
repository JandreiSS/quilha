//! A small 2D game: crossing a grove at dusk and lighting its lanterns.

mod camera;
mod figure;
mod level;
mod menu;
pub mod poses;
pub mod scarf;
mod sense;
mod sounds;
mod stray;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use quilha_engine::ecs::entity::Entity;
use quilha_engine::glam::{Vec2, Vec3, Vec4};
use quilha_engine::render::{Overlay, OverlayItem, Place, text_width};
use quilha_engine::scene::{BallCollider2d, Body2d, Document, SpriteAnimation, Transform};
use quilha_engine::{
    Action, EngineError, Game, GameApp, Input, Play, Sound, Stage, Voice, Walker2dState,
};

use camera::Follow;
use figure::{Animator, Event, Seen};
use level::Level;
use menu::{Choice, MARKS, Menu};
use scarf::Scarf;

/// The scene of the game, from the root of the repository.
pub const SCENE: &str = "demos/grove/scenes/grove.ron";

/// Seconds of a step.
const DT: f32 = 1.0 / 60.0;
/// Steps the controls are shown for at the start, and to fade them.
const LEGEND: u32 = 600;
const LEGEND_FADE: u32 = 60;
const CONTROLS: &str = "A D ou setas: andar     Shift: correr     Espaço: pular     Esc: pausa";
/// Steps without hits after which a new one is heard, as pushing something
/// against a wall hits it all the time.
const QUIET: u64 = 15;
/// Times the loudness of the samples, of the sounds of the walker.
const STEP_VOLUME: f32 = 0.8;
/// Meters the light of the lamp is ahead of the walker.
const LAMP: f32 = 0.12;

/// Starts the game in a scene with the entities it needs.
pub fn open(document: &Document) -> Result<GameApp<Grove>, EngineError> {
    GameApp::open("Quilha - bosque", document, Grove::default())
}

/// The rules.
#[derive(Default)]
pub struct Grove {
    /// From [`Game::start`] on.
    playing: Option<Playing>,
}

struct Playing {
    walker: Entity,
    picture: Entity,
    glow: Entity,
    camera: Entity,
    boulder: Entity,
    groups: [Entity; 6],
    follow: Follow,
    animator: Animator,
    /// The frame that the animator chose.
    frame: u32,
    scarf: Scarf,
    facing_left: bool,
    level: Level,
    /// The walker and what moves, where each one was at the start: meters and
    /// radians.
    home: Vec<(Entity, Vec2, f32)>,
    menu: Menu,
    /// The menu is open, be it the pause or the end.
    paused: bool,
    finished: bool,
    /// Steps played since the start, for the controls on the screen.
    played: u32,
    /// The last hit of each thing: the step and how hard.
    hits: BTreeMap<Entity, (u64, f32)>,
    sounds: Sounds,
    /// The gate, while it is heard.
    grinding: Option<Voice>,
    /// Footsteps taken, which picks the next sample.
    footsteps: u32,
}

struct Sounds {
    footsteps: Vec<Sound>,
    jump: Sound,
    land: Sound,
    wood: Sound,
    stone: Sound,
    bounce: Sound,
    lantern: Sound,
    gate: Sound,
    portal: Sound,
    click: Sound,
}

impl Game for Grove {
    fn start(&mut self, stage: &mut Stage) -> Result<(), EngineError> {
        let sounds = Sounds {
            footsteps: (0..sounds::FOOTSTEPS)
                .map(|variant| stage.audio.add("footstep", sounds::footstep(variant)))
                .collect(),
            jump: stage.audio.add("jump", sounds::jump()),
            land: stage.audio.add("land", sounds::land()),
            wood: stage.audio.add("wood", sounds::wood()),
            stone: stage.audio.add("stone", sounds::stone()),
            bounce: stage.audio.add("bounce", sounds::bounce()),
            lantern: stage.audio.add("lantern", sounds::lantern()),
            gate: stage.audio.add("gate", sounds::gate()),
            portal: stage.audio.add("portal", sounds::portal()),
            click: stage.audio.add("click", sounds::click()),
        };
        // Everywhere the same, so it goes on while the game is paused.
        let ambient = stage.audio.add("grove", sounds::ambient());
        let around = Play {
            repeat: true,
            ..Default::default()
        };
        stage.audio.play(ambient, around);

        let walker = stage.entity("walker")?;
        let picture = stage.entity("walker-picture")?;
        // The rules choose each frame, so that the feet follow the ground.
        stage.world.entity_mut(picture).remove::<SpriteAnimation>();
        let mut groups = [walker; 6];
        for (group, (id, _)) in groups.iter_mut().zip(camera::GROUPS) {
            *group = stage.entity(id)?;
        }
        let feet = position(stage, walker);
        let mut moving = stage.world.query::<(Entity, &Body2d)>();
        let mut home: Vec<Entity> = moving
            .iter(stage.world)
            .filter(|&(_, body)| *body != Body2d::Fixed)
            .map(|(entity, _)| entity)
            .collect();
        // Queries have no order of their own.
        home.sort_unstable_by_key(|entity| entity.index_u32());
        home.push(walker);
        let home = home
            .into_iter()
            .map(|entity| {
                let place = stage.world.get::<Transform>(entity);
                let angle = place.map_or(0.0, |place| place.rotation[2].to_radians());
                (entity, position(stage, entity), angle)
            })
            .collect();

        let playing = Playing {
            walker,
            picture,
            glow: stage.entity("walker-glow")?,
            camera: stage.entity("camera")?,
            boulder: stage.entity("boulder")?,
            groups,
            follow: Follow::new(feet),
            animator: Animator::default(),
            frame: 0,
            scarf: Scarf::new(stage, feet)?,
            facing_left: false,
            level: Level::new(stage, feet)?,
            home,
            menu: Menu::new(stage.audio.volume()),
            paused: false,
            finished: false,
            played: 0,
            hits: BTreeMap::new(),
            sounds,
            grinding: None,
            footsteps: 0,
        };
        playing.look(stage);
        self.playing = Some(playing);
        Ok(())
    }

    fn step(&mut self, stage: &mut Stage, input: &Input) {
        if let Some(playing) = &mut self.playing {
            playing.step(stage, input);
        }
    }

    fn overlay(&self) -> Overlay {
        let mut items = Vec::new();
        if let Some(playing) = &self.playing {
            if playing.paused {
                playing.menu.draw(&mut items);
                if !playing.finished {
                    legend(&mut items, 1.0);
                }
            } else {
                let left = LEGEND.saturating_sub(playing.played);
                legend(&mut items, (left as f32 / LEGEND_FADE as f32).min(1.0));
            }
        }
        Overlay { items }
    }
}

impl Playing {
    fn step(&mut self, stage: &mut Stage, input: &Input) {
        if self.paused {
            self.step_menu(stage, input);
            return;
        }
        if input.pressed(Action::Pause) {
            self.menu.open();
            self.set_paused(stage, true);
            return;
        }
        self.played = self.played.saturating_add(1);
        self.hear_hits(stage);
        stage.walk2d(self.walker, input);
        self.animate(stage, input);
        self.step_level(stage);
        if position(stage, self.walker).y < level::BOTTOM {
            self.respawn(stage);
        }
        let feet = position(stage, self.walker);
        self.scarf.step(stage, feet, self.frame, self.facing_left);
        self.follow_walker(stage);
    }

    fn step_menu(&mut self, stage: &mut Stage, input: &Input) {
        let Some(choice) = self.menu.step(input) else {
            return;
        };
        match choice {
            Choice::Resume => self.set_paused(stage, false),
            Choice::Restart => self.restart(stage),
            Choice::Quit => *stage.quit = true,
            Choice::Volume(marks) => stage.audio.set_volume(marks as f32 / MARKS as f32),
        }
        stage.audio.play(self.sounds.click, Play::default());
    }

    fn set_paused(&mut self, stage: &mut Stage, paused: bool) {
        self.paused = paused;
        *stage.paused = paused;
    }

    fn animate(&mut self, stage: &mut Stage, input: &Input) {
        let state = stage.world.get::<Walker2dState>(self.walker);
        // Before its first step the walker stands.
        let (grounded, velocity) = state.map_or((true, Vec2::ZERO), |state| {
            self.facing_left = state.facing_left;
            (state.grounded, state.velocity)
        });
        let feet = position(stage, self.walker);
        let way = if self.facing_left { -1.0 } else { 1.0 };
        let toward = input.is_down(if self.facing_left {
            Action::Left
        } else {
            Action::Right
        });
        let ahead = sense::ahead(stage, self.walker, feet, way);
        let loose = |entity| stage.world.get::<Body2d>(entity) == Some(&Body2d::Dynamic);
        let pushing = toward && ahead.is_some_and(loose);
        let shown = self.animator.step(Seen {
            grounded,
            velocity,
            pushing,
        });
        self.frame = shown.frame;
        set_frame(stage, self.picture, shown.frame);
        set_flip(stage, self.picture, self.facing_left);
        if let Some(mut lamp) = stage.world.get_mut::<Transform>(self.glow) {
            lamp.position[0] = LAMP * way;
        }
        let at = feet.extend(0.0);
        match shown.event {
            Some(Event::Footstep) => {
                let variant = self.footsteps as usize % self.sounds.footsteps.len();
                let play = sounds::varied(at, STEP_VOLUME, self.footsteps);
                stage.audio.play(self.sounds.footsteps[variant], play);
                self.footsteps += 1;
            }
            Some(Event::Jump) => {
                let play = sounds::varied(at, 1.0, self.footsteps);
                stage.audio.play(self.sounds.jump, play);
            }
            Some(Event::Land) => {
                let play = sounds::varied(at, 1.0, self.footsteps);
                stage.audio.play(self.sounds.land, play);
            }
            None => {}
        }
    }

    fn step_level(&mut self, stage: &mut Stage) {
        let feet = position(stage, self.walker);
        let load = self.level.load(stage, self.walker);
        let events = self.level.step(stage, feet, load);
        if let Some(index) = events.lantern {
            let play = Play {
                at: Some(position(stage, self.level.lantern(index)).extend(0.0)),
                speed: sounds::note(index),
                ..Default::default()
            };
            stage.audio.play(self.sounds.lantern, play);
        }
        if events.gate_started {
            // The one before does not go on over it.
            if let Some(grinding) = self.grinding.take() {
                stage.audio.stop(grinding);
            }
            let play = Play {
                at: Some(position(stage, self.level.gate()).extend(0.0)),
                ..Default::default()
            };
            self.grinding = Some(stage.audio.play(self.sounds.gate, play));
        }
        if events.portal {
            // Heard from anywhere: it may be far away.
            stage.audio.play(self.sounds.portal, Play::default());
        }
        if events.finished {
            self.finished = true;
            self.menu.finish();
            self.set_paused(stage, true);
        }
    }

    fn respawn(&mut self, stage: &mut Stage) {
        let safe = self.level.safe();
        sense::put(stage, self.walker, safe, 0.0);
        self.animator = Animator::default();
        self.frame = 0;
        set_frame(stage, self.picture, 0);
        self.scarf.restart(stage, safe, self.facing_left);
        self.follow = Follow::new(safe);
        self.look_at_once(stage);
    }

    /// Everything back as at the start.
    fn restart(&mut self, stage: &mut Stage) {
        for &(entity, at, angle) in &self.home {
            sense::put(stage, entity, at, angle);
        }
        let feet = position(stage, self.walker);
        self.level.restart(stage, feet);
        self.follow = Follow::new(feet);
        self.animator = Animator::default();
        self.facing_left = false;
        self.frame = 0;
        set_flip(stage, self.picture, false);
        set_frame(stage, self.picture, 0);
        self.scarf.restart(stage, feet, false);
        self.hits.clear();
        self.played = 0;
        self.finished = false;
        self.menu.open();
        self.set_paused(stage, false);
        if let Some(grinding) = self.grinding.take() {
            stage.audio.stop(grinding);
        }
        self.look_at_once(stage);
    }

    fn follow_walker(&mut self, stage: &mut Stage) {
        let feet = position(stage, self.walker);
        let state = stage.world.get::<Walker2dState>(self.walker);
        let grounded = state.is_none_or(|state| state.grounded);
        self.follow.step(feet, grounded);
        self.look(stage);
    }

    /// Puts the camera where it is, and then what moves with it.
    fn look(&self, stage: &mut Stage) {
        let at = self.follow.at();
        set_position(stage, self.camera, at);
        for (&group, (_, factor)) in self.groups.iter().zip(camera::GROUPS) {
            set_position(stage, group, camera::parallax(at, factor));
        }
    }

    /// The same, after a jump to another place of the level: no sweep on the way.
    fn look_at_once(&self, stage: &mut Stage) {
        self.look(stage);
        stage.cut(self.camera);
        for &group in &self.groups {
            stage.cut(group);
        }
    }

    fn hear_hits(&mut self, stage: &mut Stage) {
        let now = stage.step();
        for hit in sense::impacts(stage) {
            let last = self.hits.get(&hit.entity);
            // Of the same hit, unless it is much harder.
            let same = last.filter(|(step, _)| now - step <= QUIET);
            let hardest = same.map_or(0.0, |&(_, speed)| speed);
            let speed = hit.speed.max(hardest);
            self.hits.insert(hit.entity, (now, speed));
            if hit.speed > hardest * 2.0 {
                let mass = sense::mass(stage, hit.entity).unwrap_or(1.0);
                // With the kilograms of what each was made for.
                let (sound, usual) = if stage.world.get::<BallCollider2d>(hit.entity).is_some() {
                    (self.sounds.bounce, 1.0)
                } else if hit.entity == self.boulder {
                    (self.sounds.stone, 90.0)
                } else {
                    (self.sounds.wood, 20.0)
                };
                let play = sounds::impact_play(hit.point.extend(0.0), hit.speed, mass / usual);
                stage.audio.play(sound, play);
            }
        }
    }
}

/// The line that says which keys do what, at the bottom.
fn legend(items: &mut Vec<OverlayItem>, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    const SIZE: f32 = 20.0;
    let place = Place {
        anchor: Vec2::new(0.5, 1.0),
        offset: Vec2::new(0.0, -34.0),
    };
    items.push(OverlayItem::Box {
        place,
        size: Vec2::new(text_width(CONTROLS, SIZE) + 36.0, 36.0),
        radius: 10.0,
        color: Vec4::new(0.0, 0.0, 0.0, 0.55 * alpha),
    });
    items.push(OverlayItem::Text {
        place,
        size: SIZE,
        color: Vec4::new(1.0, 1.0, 1.0, alpha),
        text: CONTROLS.to_owned(),
    });
}

/// Of something that is below nothing else, in the plane.
fn position(stage: &Stage, entity: Entity) -> Vec2 {
    let place = stage.world.get::<Transform>(entity);
    place.map_or(Vec2::ZERO, |place| {
        Vec3::from_array(place.position).truncate()
    })
}

fn set_position(stage: &mut Stage, entity: Entity, at: Vec2) {
    stage.glide(entity);
    if let Some(mut place) = stage.world.get_mut::<Transform>(entity) {
        place.position[0] = at.x;
        place.position[1] = at.y;
    }
}

fn set_frame(stage: &mut Stage, entity: Entity, frame: u32) {
    if let Some(mut sprite) = stage.world.get_mut::<quilha_engine::scene::Sprite>(entity) {
        sprite.frame = frame as f32;
    }
}

fn set_flip(stage: &mut Stage, entity: Entity, flip: bool) {
    if let Some(mut sprite) = stage.world.get_mut::<quilha_engine::scene::Sprite>(entity) {
        sprite.flip_x = flip;
    }
}

fn set_opacity(stage: &mut Stage, entity: Entity, opacity: f32) {
    if let Some(mut sprite) = stage.world.get_mut::<quilha_engine::scene::Sprite>(entity) {
        sprite.opacity = opacity;
    }
}
