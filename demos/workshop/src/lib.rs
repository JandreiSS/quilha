//! A workshop to walk around in, with a door and things to push and carry.

mod carry;
mod door;
mod menu;
mod sounds;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use quilha_engine::ecs::entity::Entity;
use quilha_engine::glam::{Vec2, Vec3, Vec4};
use quilha_engine::render::{Overlay, OverlayItem, Place};
use quilha_engine::scene::{Animation, BallCollider, Document, Transform};
use quilha_engine::{
    Action, EngineError, Eye, Game, GameApp, Input, Play, Sound, Stage, Voice, WalkerState,
};

use carry::Carry;
use door::{Door, DoorSound};
use menu::{Choice, MARKS, Menu};

/// The scene of the game, from the root of the repository.
pub const SCENE: &str = "demos/workshop/scenes/workshop.ron";

/// Steps in a second.
const SECOND: u32 = 60;
const DT: f32 = 1.0 / SECOND as f32;

/// Meters from the eyes to what can be used.
const REACH: f32 = 2.2;
/// Steps that something is still aimed at after the eyes leave it, so that the
/// hint does not blink on an edge.
const LINGER: u32 = 8;
/// Of the hint coming and going, per step.
const FADE: f32 = 1.0 / 7.0;
/// Meters between two footsteps.
const STRIDE: f32 = 1.8;
const FOOTSTEPS: u32 = 4;
/// Meters per second of a fall that is heard when it ends.
const LANDING: f32 = 2.0;
/// Steps without hits after which a new one is heard, as pushing something
/// against a wall hits it all the time.
const QUIET: u64 = 15;

const WINDOW: Vec3 = Vec3::new(-3.5, 1.6, -1.4);

/// Starts the game in a scene with the entities it needs.
pub fn open(document: &Document) -> Result<GameApp<Workshop>, EngineError> {
    GameApp::open("Quilha - oficina", document, Workshop::default())
}

/// The rules.
#[derive(Default)]
pub struct Workshop {
    /// From [`Game::start`] on.
    playing: Option<Playing>,
}

struct Playing {
    player: Entity,
    figure: Entity,
    figure_area: Entity,
    metal: [Entity; 3],
    door: Door,
    carry: Carry,
    menu: Menu,
    paused: bool,
    aim: Option<Aim>,
    hint: Hint,
    steps: Footsteps,
    /// The last hit of each thing: the step and how hard.
    hits: BTreeMap<Entity, (u64, f32)>,
    sounds: Sounds,
    creaking: Option<Voice>,
}

struct Sounds {
    footsteps: Vec<Sound>,
    creak: Sound,
    slam: Sound,
    impact: Sound,
    bounce: Sound,
    clank: Sound,
    pick_up: Sound,
    put_down: Sound,
    click: Sound,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Door,
    Take(Entity),
}

struct Aim {
    at: Use,
    /// Steps since the eyes left it.
    lost: u32,
}

/// The text that says what E does.
#[derive(Default)]
struct Hint {
    text: &'static str,
    alpha: f32,
}

#[derive(Default)]
struct Footsteps {
    count: u32,
    /// Meters since the last one.
    walked: f32,
    /// Meters per second down, while in the air.
    falling: f32,
}

impl Game for Workshop {
    fn start(&mut self, stage: &mut Stage) -> Result<(), EngineError> {
        let sounds = Sounds {
            footsteps: (0..FOOTSTEPS)
                .map(|variant| stage.audio.add("footstep", sounds::footstep(variant)))
                .collect(),
            creak: stage.audio.add("creak", sounds::creak()),
            slam: stage.audio.add("slam", sounds::slam()),
            impact: stage.audio.add("impact", sounds::impact()),
            bounce: stage.audio.add("bounce", sounds::bounce()),
            clank: stage.audio.add("clank", sounds::clank()),
            pick_up: stage.audio.add("pick up", sounds::pick_up()),
            put_down: stage.audio.add("put down", sounds::put_down()),
            click: stage.audio.add("click", sounds::click()),
        };
        let lamp = position(stage, stage.entity("lamp-bench")?);
        for (name, data, at) in [
            ("wind", sounds::wind(), WINDOW),
            ("hum", sounds::hum(), lamp),
        ] {
            let sound = stage.audio.add(name, data);
            let play = Play {
                at: Some(at),
                repeat: true,
                ..Default::default()
            };
            stage.audio.play(sound, play);
        }
        self.playing = Some(Playing {
            player: stage.entity("player")?,
            figure: stage.entity("figure")?,
            figure_area: stage.entity("figure-area")?,
            metal: [
                stage.entity("can-1")?,
                stage.entity("can-2")?,
                stage.entity("toolbox")?,
            ],
            door: Door::new(stage)?,
            carry: Carry::default(),
            menu: Menu::new(stage.audio.volume()),
            paused: false,
            aim: None,
            hint: Hint::default(),
            steps: Footsteps::default(),
            hits: BTreeMap::new(),
            sounds,
            creaking: None,
        });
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
            } else {
                playing.hint.draw(&mut items);
            }
        }
        Overlay { items }
    }
}

impl Playing {
    fn step(&mut self, stage: &mut Stage, input: &Input) {
        self.menu.show_lighting(*stage.lighting, stage.can_trace);
        self.menu.show_resolution(*stage.resolution);
        self.menu.show_upscaler(*stage.upscaler, stage.has_dlss);
        if self.paused {
            self.step_menu(stage, input);
            return;
        }
        if input.pressed(Action::Pause) {
            self.menu.open();
            self.set_paused(stage, true);
            return;
        }
        self.hear_hits(stage);

        let before = position(stage, self.player);
        stage.walk(self.player, input);
        let walker = position(stage, self.player);
        self.step_feet(stage, walker);
        let Some(eye) = stage.eye(self.player) else {
            return;
        };

        self.look(stage, eye);
        if input.pressed(Action::Interact) {
            self.interact(stage, eye);
        }
        if let Some(sound) = self.door.step(stage, self.player, walker - before) {
            self.play_door(stage, sound);
        }
        if self.carry.step(stage, self.player, eye) {
            self.play_at(stage, self.sounds.put_down, eye.position);
        }
        self.hint.step(self.hint_text());
        self.greet(stage);
    }

    fn step_menu(&mut self, stage: &mut Stage, input: &Input) {
        let Some(choice) = self.menu.step(input) else {
            return;
        };
        match choice {
            Choice::Resume => self.set_paused(stage, false),
            Choice::Quit => *stage.quit = true,
            Choice::Volume(marks) => stage.audio.set_volume(marks as f32 / MARKS as f32),
            Choice::Lighting(lighting) => *stage.lighting = lighting,
            Choice::Resolution(resolution) => *stage.resolution = resolution,
            Choice::Upscaler(upscaler) => *stage.upscaler = upscaler,
        }
        stage.audio.play(self.sounds.click, Play::default());
    }

    fn set_paused(&mut self, stage: &mut Stage, paused: bool) {
        self.paused = paused;
        *stage.paused = paused;
    }

    /// Finds what E would use.
    fn look(&mut self, stage: &Stage, eye: Eye) {
        let ignore = Some(self.player);
        let hit = stage
            .physics
            .cast_ray(eye.position, eye.direction, REACH, ignore);
        let at = hit.and_then(|hit| {
            if hit.entity == self.door.entity() {
                Some(Use::Door)
            } else {
                carry::is_light(stage, hit.entity).then_some(Use::Take(hit.entity))
            }
        });
        if let Some(at) = at {
            self.aim = Some(Aim { at, lost: 0 });
        } else if let Some(aim) = &mut self.aim {
            aim.lost += 1;
            if aim.lost > LINGER {
                self.aim = None;
            }
        }
    }

    fn interact(&mut self, stage: &mut Stage, eye: Eye) {
        if self.carry.held().is_some() {
            self.carry.let_go(stage);
            self.play_at(stage, self.sounds.put_down, eye.position);
            return;
        }
        match self.aim.as_ref().map(|aim| aim.at) {
            Some(Use::Door) => {
                if let Some(sound) = self.door.toggle() {
                    self.play_door(stage, sound);
                }
            }
            Some(Use::Take(entity)) => {
                self.carry.take(stage, entity, eye);
                self.play_at(stage, self.sounds.pick_up, position(stage, entity));
            }
            None => {}
        }
    }

    fn hint_text(&self) -> Option<&'static str> {
        if self.carry.held().is_some() {
            return Some("E   Soltar");
        }
        Some(match self.aim.as_ref()?.at {
            Use::Door if self.door.is_open() => "E   Fechar a porta",
            Use::Door => "E   Abrir a porta",
            Use::Take(_) => "E   Pegar",
        })
    }

    /// The figure waves at who stands in front of it.
    fn greet(&self, stage: &mut Stage) {
        let near = stage.physics.overlaps(self.figure_area);
        let clip = if near.contains(&self.player) {
            "wave"
        } else {
            "idle"
        };
        if let Some(mut animation) = stage.world.get_mut::<Animation>(self.figure)
            && animation.clip != clip
        {
            animation.clip = clip.to_owned();
        }
    }

    fn step_feet(&mut self, stage: &mut Stage, feet: Vec3) {
        let Some(state) = stage.world.get::<WalkerState>(self.player) else {
            return;
        };
        let velocity = state.velocity;
        if !state.grounded {
            self.steps.falling = -velocity.y;
            return;
        }
        self.steps.walked += velocity.with_y(0.0).length() * DT;
        let landed = std::mem::take(&mut self.steps.falling) > LANDING;
        if !landed && self.steps.walked < STRIDE {
            return;
        }
        self.steps.walked = 0.0;
        let variant = self.steps.count as usize % self.sounds.footsteps.len();
        self.steps.count += 1;
        self.play_at(stage, self.sounds.footsteps[variant], feet);
    }

    fn hear_hits(&mut self, stage: &mut Stage) {
        let now = stage.step();
        for hit in stage.physics.impacts() {
            let last = self.hits.get(&hit.entity);
            // Of the same hit, unless it is much harder.
            let same = last.filter(|(step, _)| now - step <= QUIET);
            let hardest = same.map_or(0.0, |&(_, speed)| speed);
            let speed = hit.speed.max(hardest);
            self.hits.insert(hit.entity, (now, speed));
            if hit.speed > hardest * 2.0 {
                let mass = stage.physics.mass(hit.entity).unwrap_or(1.0);
                // With the kilograms of what each was made for.
                let (sound, usual) = if stage.world.get::<BallCollider>(hit.entity).is_some() {
                    (self.sounds.bounce, 1.0)
                } else if self.metal.contains(&hit.entity) {
                    (self.sounds.clank, 1.0)
                } else {
                    (self.sounds.impact, 12.0)
                };
                let play = sounds::impact_play(hit.point, hit.speed, mass / usual);
                stage.audio.play(sound, play);
            }
        }
    }

    fn play_door(&mut self, stage: &mut Stage, sound: DoorSound) {
        // The one before does not go on over it.
        if let Some(creaking) = self.creaking.take() {
            stage.audio.stop(creaking);
        }
        let at = position(stage, self.door.entity()) + Vec3::Y;
        match sound {
            DoorSound::Creak => {
                self.creaking = Some(self.play_at(stage, self.sounds.creak, at));
            }
            DoorSound::Slam => {
                self.play_at(stage, self.sounds.slam, at);
            }
        }
    }

    fn play_at(&self, stage: &mut Stage, sound: Sound, at: Vec3) -> Voice {
        let play = Play {
            at: Some(at),
            ..Default::default()
        };
        stage.audio.play(sound, play)
    }
}

impl Hint {
    fn step(&mut self, text: Option<&'static str>) {
        if let Some(text) = text {
            self.text = text;
        }
        let change = if text.is_some() { FADE } else { -FADE };
        self.alpha = (self.alpha + change).clamp(0.0, 1.0);
    }

    /// With the dot at the center, which says what is aimed at.
    fn draw(&self, items: &mut Vec<OverlayItem>) {
        let place = |y: f32| Place {
            anchor: Vec2::splat(0.5),
            offset: Vec2::new(0.0, y),
        };
        for (size, color) in [(10.0, Vec4::new(0.0, 0.0, 0.0, 0.8)), (5.0, Vec4::ONE)] {
            items.push(OverlayItem::Box {
                place: place(0.0),
                size: Vec2::splat(size),
                radius: size / 2.0,
                color,
            });
        }
        if self.alpha > 0.0 {
            items.push(OverlayItem::Text {
                place: place(46.0),
                size: 22.0,
                color: Vec4::new(1.0, 1.0, 1.0, self.alpha),
                text: self.text.to_owned(),
            });
        }
    }
}

/// Of something that is below nothing else.
fn position(stage: &Stage, entity: Entity) -> Vec3 {
    let place = stage.world.get::<Transform>(entity);
    place.map_or(Vec3::ZERO, |place| Vec3::from_array(place.position))
}
