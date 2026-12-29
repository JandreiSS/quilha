//! The rules, played without a window or a GPU.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use quilha_engine::scene::{Sprite, SpriteAnimation};
use quilha_engine::{App, CursorMode, Report, simulate};

use super::*;

type Change = Box<dyn FnOnce(&mut Playing, &mut Stage)>;

/// The game, with a way to put things elsewhere and to look inside.
#[derive(Default)]
struct Probe {
    game: Grove,
    /// One is done before each step.
    changes: RefCell<VecDeque<Change>>,
}

impl Game for Probe {
    fn start(&mut self, stage: &mut Stage) -> Result<(), EngineError> {
        self.game.start(stage)
    }

    fn step(&mut self, stage: &mut Stage, input: &Input) {
        let change = self.changes.borrow_mut().pop_front();
        if let (Some(change), Some(playing)) = (change, self.game.playing.as_mut()) {
            change(playing, stage);
        }
        self.game.step(stage, input);
    }

    fn overlay(&self) -> Overlay {
        self.game.overlay()
    }
}

struct Run(GameApp<Probe>);

fn scene() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scenes/grove.ron")
}

fn document() -> Document {
    Document::open(scene()).expect("the scene is valid")
}

impl Run {
    fn new() -> Self {
        Self(GameApp::open("Test", &document(), Probe::default()).expect("the game starts"))
    }

    fn queue(&mut self, change: impl FnOnce(&mut Playing, &mut Stage) + 'static) {
        let changes = &self.0.game().changes;
        changes.borrow_mut().push_back(Box::new(change));
    }

    /// Does it in one step.
    fn change(&mut self, change: impl FnOnce(&mut Playing, &mut Stage) + 'static) {
        self.queue(change);
        self.wait(1);
    }

    /// Puts the walker there.
    fn stand(&mut self, x: f32, y: f32) {
        self.change(move |playing, stage| {
            sense::put(stage, playing.walker, Vec2::new(x, y), 0.0);
        });
    }

    fn put(&mut self, id: &'static str, x: f32, y: f32) {
        self.change(move |_, stage| {
            let entity = stage.entity(id).expect("the scene has it");
            sense::put(stage, entity, Vec2::new(x, y), 0.0);
        });
    }

    fn hold(&mut self, actions: &[Action], steps: usize) {
        let input = actions
            .iter()
            .fold(Input::default(), |input, &action| input.with_held(action));
        simulate(&mut self.0, std::iter::repeat_n(input, steps));
    }

    fn wait(&mut self, steps: usize) {
        self.hold(&[], steps);
    }

    fn press(&mut self, action: Action) {
        simulate(&mut self.0, [Input::default().with_pressed(action)]);
    }

    fn report(&self) -> Report {
        self.0.report()
    }

    /// Looks inside, in a step of its own.
    fn look<T: 'static>(&mut self, of: impl FnOnce(&mut Playing, &mut Stage) -> T + 'static) -> T {
        let found = std::rc::Rc::new(std::cell::Cell::new(None));
        let into = found.clone();
        self.change(move |playing, stage| into.set(Some(of(playing, stage))));
        found.take().expect("the step was taken")
    }

    fn sprite(&mut self, id: &'static str) -> Sprite {
        self.look(move |_, stage| {
            let entity = stage.entity(id).expect("the scene has it");
            let sprite = stage.world.get::<Sprite>(entity);
            sprite.expect("it is drawn").clone()
        })
    }

    fn at(&mut self, id: &'static str) -> Vec2 {
        self.look(move |_, stage| {
            let entity = stage.entity(id).expect("the scene has it");
            position(stage, entity)
        })
    }

    fn feet(&mut self) -> Vec2 {
        self.at("walker")
    }

    fn rotation(&mut self, id: &'static str) -> f32 {
        self.look(move |_, stage| {
            let entity = stage.entity(id).expect("the scene has it");
            let place = stage.world.get::<Transform>(entity);
            place.expect("it is placed").rotation[2]
        })
    }

    fn count(&self, sound: &str) -> usize {
        let sounds = self.report().sounds;
        sounds.iter().filter(|played| played.name == sound).count()
    }
}

#[test]
fn the_game_starts_with_the_grove_heard_and_the_keys_shown() {
    let mut run = Run::new();
    run.wait(1);
    let report = run.report();
    assert_eq!(report.texts, [CONTROLS]);
    assert_eq!(run.count("grove"), 1);
    assert_eq!(run.0.window_mode().cursor, CursorMode::Captured);
    // The rules choose the frames of the walker.
    let animated = run.look(|playing, stage| {
        stage
            .world
            .get::<SpriteAnimation>(playing.picture)
            .is_some()
    });
    assert!(!animated);
    run.wait((LEGEND + 10) as usize);
    assert!(run.report().texts.is_empty());
}

#[test]
fn the_camera_follows_and_the_layers_go_with_it() {
    let mut run = Run::new();
    assert_eq!(run.at("camera").y, camera::REST);
    // Past the foot of the ramp, which would push the walker off its corner.
    run.stand(31.0, 0.0);
    run.wait(300);
    let camera = run.at("camera");
    assert!(
        // The walker stands a centimeter above the ground.
        (camera - Vec2::new(31.0, camera::REST)).length() < 0.02,
        "{camera}"
    );
    for (id, factor) in camera::GROUPS {
        let at = run.at(id);
        assert!(
            (at - camera::parallax(camera, factor)).length() < 1e-4,
            "{id}: {at}"
        );
    }
    run.stand(53.9, 2.8);
    run.wait(300);
    let camera = run.at("camera");
    assert!((camera.x - 47.7).abs() < 0.01, "{camera}");
    assert!((camera.y - 5.7).abs() < 0.02, "{camera}");
}

#[test]
fn a_lantern_lights_when_passed_and_is_where_a_fall_returns_to() {
    let mut run = Run::new();
    run.stand(6.0, 3.0);
    assert_eq!(run.sprite("lantern-1").frame, 0.0, "from too high");
    run.stand(6.5, 0.0);
    assert_eq!(run.sprite("lantern-1").frame, 1.0);
    run.wait(60);
    assert!((run.sprite("lantern-1-glow").opacity - 0.4).abs() < 1e-4);
    assert_eq!(run.sprite("lantern-2").frame, 0.0);
    run.stand(20.0, 2.0);
    run.stand(6.0, 0.0);
    assert_eq!(run.count("lantern"), 2, "each one once");

    run.stand(12.0, -6.0);
    let feet = run.feet();
    assert!((feet - Vec2::new(20.0, 2.0)).length() < 1e-4, "{feet}");
}

#[test]
fn a_lantern_is_not_skipped_by_a_high_jump() {
    let mut run = Run::new();
    run.stand(20.0, 4.6);
    assert_eq!(run.sprite("lantern-2").frame, 1.0);
}

#[test]
fn a_fall_before_any_lantern_returns_to_the_start() {
    let mut run = Run::new();
    run.stand(12.0, -6.0);
    assert_eq!(run.feet(), Vec2::new(2.0, 0.0));
}

#[test]
fn the_gate_goes_into_the_ground_with_the_weight_and_comes_back() {
    let mut run = Run::new();
    let weigh = |run: &mut Run, load: f32, steps: usize| {
        run.look(move |playing, stage| {
            let feet = Vec2::new(10.0, 0.0);
            let starts = (0..steps)
                .filter(|_| playing.level.step(stage, feet, load).gate_started)
                .count();
            let gate = position(stage, playing.level.gate()).y;
            let light = stage.entity("gate-light").expect("it is there");
            let light = stage.world.get::<Sprite>(light).expect("it is drawn");
            (gate, light.opacity, starts)
        })
    };
    // The light crate is not enough.
    assert_eq!(weigh(&mut run, 8.0, 100), (1.5, 0.0, 0));
    // Heard once, for the whole way.
    assert_eq!(weigh(&mut run, 60.0, 200), (-1.6, 1.0, 1));
    run.wait(200);
    assert_eq!(run.at("gate").y, 1.5);
    assert_eq!(run.count("gate"), 1);
}

#[test]
fn the_gate_waits_for_who_is_under_it() {
    let mut run = Run::new();
    let gate = run.look(|playing, stage| {
        let feet = Vec2::new(36.6, 0.0);
        for _ in 0..30 {
            playing.level.step(stage, feet, 60.0);
        }
        let low = position(stage, playing.level.gate()).y;
        for _ in 0..100 {
            playing.level.step(stage, feet, 0.0);
        }
        (low, position(stage, playing.level.gate()).y)
    });
    assert_eq!(gate.0, gate.1);
    assert!(gate.0 < 1.5);
}

#[test]
fn four_lanterns_wake_the_portal_and_crossing_it_ends_the_level() {
    let mut run = Run::new();
    run.stand(52.0, 2.8);
    run.wait(10);
    assert!(!run.report().paused, "asleep, it is only a ring of stones");
    for (x, ground) in [(6.0, 0.0), (20.0, 2.0), (37.9, 0.0)] {
        run.stand(x, ground);
    }
    assert_eq!(run.sprite("portal").frame, 0.0);
    run.stand(49.4, 2.8);
    assert_eq!(run.sprite("portal").frame, 1.0);
    run.wait(120);
    assert!((run.sprite("portal-swirl").opacity - 0.55).abs() < 1e-4);
    assert!((run.sprite("portal-glow").opacity - 0.3).abs() < 1e-4);
    assert_eq!(run.count("portal"), 1);

    run.stand(52.0, 2.8);
    let report = run.report();
    assert!(report.paused);
    assert_eq!(report.texts, ["O portal se abriu", "Recomeçar", "Sair"]);
    assert_eq!(run.0.window_mode().cursor, CursorMode::Free);
    run.press(Action::Pause);
    assert!(run.report().paused, "there is nothing to go back to");

    run.press(Action::Confirm);
    let report = run.report();
    assert!(!report.paused);
    assert_eq!(report.texts, [CONTROLS]);
    assert_eq!(run.feet(), Vec2::new(2.0, 0.0));
    assert_eq!(run.sprite("lantern-4").frame, 0.0);
    assert_eq!(run.sprite("portal").frame, 0.0);
    assert_eq!(run.sprite("portal-swirl").opacity, 0.0);
    assert_eq!(run.look(|playing, _| playing.level.lit()), [false; 4]);
}

#[test]
fn restarting_from_the_menu_puts_everything_back() {
    let mut run = Run::new();
    const MOVING: [&str; 7] = [
        "crate-light",
        "crate-heavy",
        "ball",
        "log",
        "boulder",
        "seesaw",
        "gate",
    ];
    run.wait(1);
    let home: Vec<(Vec2, f32)> = MOVING.map(|id| (run.at(id), run.rotation(id))).into();
    for (id, x) in [
        ("crate-light", 4.0),
        ("ball", 8.0),
        ("log", 12.0),
        ("boulder", 16.0),
    ] {
        run.put(id, x, 0.6);
    }
    run.change(|_, stage| {
        let seesaw = stage.entity("seesaw").expect("it is there");
        sense::put(stage, seesaw, Vec2::new(44.0, 0.8), -0.2);
        for id in ["crate-light", "crate-heavy", "log", "boulder", "gate-light"] {
            let entity = stage.entity(id).expect("it is there");
            set_opacity(stage, entity, 0.5);
        }
    });
    // Onto the plate, and restarting while the gate is on its way.
    run.put("crate-heavy", 34.0, 0.6);
    run.wait(20);
    run.stand(6.0, 0.0);
    for (id, (at, angle)) in MOVING.into_iter().zip(&home) {
        let moved = run.at(id).distance(*at) + (run.rotation(id) - angle).abs();
        assert!(moved > 0.3, "{id} was not moved");
    }
    run.press(Action::Pause);
    assert_eq!(
        run.report().texts,
        [
            "Pausado",
            "Continuar",
            "Recomeçar",
            "Volume",
            "Sair",
            CONTROLS
        ]
    );
    run.press(Action::Back);
    run.press(Action::Confirm);
    assert!(!run.report().paused);
    assert_eq!(run.feet(), Vec2::new(2.0, 0.0));
    // The grinding of the gate stopped with it.
    let sounds = run.report().sounds;
    let gate = sounds.iter().find(|sound| sound.name == "gate");
    assert!(gate.expect("it moved").stopped.is_some());
    for (id, (at, angle)) in MOVING.into_iter().zip(&home) {
        // What rests on the ground may already be a hair inside of it.
        let (now, turned) = (run.at(id), run.rotation(id));
        assert!(now.distance(*at) < 0.01, "{id}: {now} and not {at}");
        assert!(
            (turned - angle).abs() < 0.2,
            "{id}: {turned} and not {angle}"
        );
        assert_eq!(run.sprite(id).opacity, 1.0, "{id}");
    }
    assert_eq!(run.sprite("gate-light").opacity, 0.0);
    assert_eq!(run.sprite("plate").frame, 0.0);
    assert_eq!(run.sprite("lantern-1").frame, 0.0);
}

#[test]
fn walking_jumping_and_what_falls_are_heard() {
    let mut run = Run::new();
    run.wait(60);
    for sound in ["footstep", "jump", "land", "wood", "stone", "bounce"] {
        assert_eq!(run.count(sound), 0, "{sound}");
    }
    run.hold(&[Action::Right], 60);
    assert!(run.count("footstep") >= 2);
    assert_eq!(run.count("jump"), 0);
    run.press(Action::Jump);
    run.hold(&[Action::Jump], 90);
    assert_eq!((run.count("jump"), run.count("land")), (1, 1));

    for (id, x, sound) in [
        ("crate-light", 8.0, "wood"),
        ("boulder", 12.0, "stone"),
        ("ball", 4.0, "bounce"),
    ] {
        let before = run.count(sound);
        run.put(id, x, 2.5);
        run.wait(90);
        assert!(run.count(sound) > before, "{id}");
    }
}

#[test]
fn the_menu_stops_the_game_changes_the_volume_and_quits() {
    let mut run = Run::new();
    run.press(Action::Pause);
    let still = run.at("firefly-1");
    assert_eq!(run.at("firefly-1"), still);
    run.press(Action::Back);
    run.press(Action::Back);
    run.press(Action::Left);
    assert_eq!(run.look(|_, stage| stage.audio.volume()), 0.9);
    run.press(Action::Back);
    run.press(Action::Confirm);
    assert!(run.0.window_mode().quit);
    assert_eq!(run.count("click"), 2);
    run.press(Action::Pause);
    assert!(!run.report().paused);
}

#[test]
fn the_same_inputs_give_the_same_game() {
    let inputs: Vec<Input> = (0..600)
        .map(|step| {
            let mut input = Input::default().with_held(if step % 200 < 150 {
                Action::Right
            } else {
                Action::Left
            });
            if step % 80 == 10 {
                input = input.with_pressed(Action::Jump);
            }
            if step == 300 || step == 320 {
                input = input.with_pressed(Action::Pause);
            }
            input
        })
        .collect();
    let play = || {
        let mut run = Run::new();
        run.queue(|playing, stage| sense::put(stage, playing.walker, Vec2::new(6.0, 0.0), 0.0));
        simulate(&mut run.0, inputs.iter().cloned());
        let places: Vec<Vec2> = ["walker", "camera", "gate", "firefly-7", "parallax-woods"]
            .into_iter()
            .map(|id| run.at(id))
            .collect();
        let frame = run.sprite("walker-picture").frame;
        let tails = run.look(|playing, _| playing.scarf.points());
        (run.report(), places, frame, tails)
    };
    assert_eq!(play(), play());
}

/// Holds `toward`, and jumps when it does not get anywhere, until `done`.
/// Behind the heavy crate before the plate, and behind the boulder on the block,
/// it only pushes: jumping over them would leave the gate shut, or the seesaw
/// with nothing to hold it.
fn walk_until(run: &mut Run, toward: Action, seconds: usize, done: impl Fn(Vec2) -> bool) -> bool {
    let mut before = run.feet().x;
    for _ in 0..seconds * 4 {
        run.hold(&[toward], 14);
        let feet = run.feet();
        if done(feet) {
            return true;
        }
        let boulder = run.at("boulder");
        let pushing = toward == Action::Right && boulder.x > feet.x && boulder.y > 1.2;
        let crate_at = run.at("crate-heavy");
        let at_crate =
            toward == Action::Right && (crate_at.x - feet.x - 0.8).abs() < 0.2 && feet.y < 0.5;
        let loading = at_crate && crate_at.x < 33.8;
        // On the plate: left there, and jumped over.
        let loaded = at_crate && (33.8..34.6).contains(&crate_at.x);
        let behind = loading || pushing && (39.2..41.4).contains(&feet.x) && feet.y > 1.0;
        // From the raised end of the seesaw, over the gap to the hill.
        let edge = toward == Action::Right && (45.4..46.5).contains(&feet.x) && feet.y > 1.2;
        if edge || loaded || ((feet.x - before).abs() < 0.2 && !behind) {
            run.press(Action::Jump);
            run.hold(&[toward, Action::Jump], 30);
        }
        before = feet.x;
    }
    false
}

#[test]
fn the_grove_can_be_crossed_to_the_portal() {
    let mut run = Run::new();
    let ended = walk_until(&mut run, Action::Right, 90, |feet| feet.x >= 51.2);
    let lit = run.look(|playing, _| playing.level.lit());
    assert!(ended, "stopped at {} with {lit:?}", run.feet());
    assert_eq!(lit, [true; 4]);
    assert!(run.report().paused, "{:?}", run.report().texts);
}

/// The recorded walk through the whole level.
#[test]
fn the_recorded_walk_lights_the_lanterns_in_order_and_ends_the_level() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/walk.ron");
    let text = std::fs::read_to_string(&file).expect("the walk can be read");
    let script = quilha_engine::InputScript::from_ron(&text, &file).expect("the walk is valid");
    assert!(script.len() <= 90 * 60, "{} steps", script.len());
    let play = || {
        let mut run = Run::new();
        // The number of each lantern, as it lights.
        let order = std::rc::Rc::new(RefCell::new(Vec::new()));
        for _ in 0..script.len() {
            let order = order.clone();
            run.queue(move |playing, _| {
                let mut order = order.borrow_mut();
                for (number, lit) in (1..).zip(playing.level.lit()) {
                    if lit && !order.contains(&number) {
                        order.push(number);
                    }
                }
            });
        }
        simulate(&mut run.0, script.inputs());
        let order = order.borrow().clone();
        (run.report(), order)
    };
    let (report, order) = play();
    assert_eq!(order, [1, 2, 3, 4]);
    assert_eq!(report.texts, ["O portal se abriu", "Recomeçar", "Sair"]);
    let heard = |name: &str| {
        report
            .sounds
            .iter()
            .filter(|sound| sound.name == name)
            .count()
    };
    assert_eq!((heard("lantern"), heard("portal")), (4, 1));
    assert!(heard("gate") >= 1);
    assert_eq!(play(), (report, order));
}

#[test]
fn a_crate_pushed_into_the_corner_of_the_start_comes_back() {
    let mut run = Run::new();
    run.stand(11.0, 0.0);
    let cornered = (0..40).any(|_| {
        run.hold(&[Action::Left], 6);
        run.at("crate-light").x < 1.5
    });
    assert!(cornered, "{}", run.at("crate-light"));
    run.wait(150);
    let at = run.at("crate-light");
    assert!(at.distance(Vec2::new(10.0, 0.4)) < 0.01, "{at}");
    assert_eq!(run.sprite("crate-light").opacity, 1.0);
}

#[test]
fn what_is_lost_comes_back_when_the_walker_is_not_in_its_place() {
    let cases = [
        ("crate-heavy", (12.0, 0.5), (31.9, 0.5)),
        // On the light crate at the foot of the plateau, the way up.
        ("log", (13.5, 1.2), (23.2, 2.4)),
        // Left of the block, and past the seesaw.
        ("boulder", (38.0, 0.3), (41.05, 1.5)),
        ("boulder", (47.0, 0.9), (41.05, 1.5)),
    ];
    for (id, lost, home) in cases {
        let (lost, home) = (Vec2::from(lost), Vec2::from(home));
        let mut run = Run::new();
        run.put("crate-light", 13.6, 0.4);
        // Where it goes back to.
        run.stand(home.x - 0.85, home.y - 0.29);
        run.put(id, lost.x, lost.y);
        run.wait(150);
        assert!(run.at(id).distance(home) > 1.0, "{id}: {}", run.at(id));
        run.stand(2.0, 0.0);
        run.wait(120);
        let at = run.at(id);
        assert!(at.distance(home) < 0.5, "{id}: {at}");
    }
}

#[test]
fn a_ball_between_the_crate_and_the_plateau_does_not_close_the_way() {
    let mut run = Run::new();
    run.put("ball", 13.6, 0.35);
    run.put("crate-light", 12.8, 0.4);
    run.stand(11.0, 0.0);
    let up = walk_until(&mut run, Action::Right, 20, |feet| {
        feet.x > 14.5 && feet.y > 1.9
    });
    assert!(up, "stopped at {}", run.feet());
}

#[test]
fn from_the_pit_past_the_seesaw_there_is_a_way_back_to_the_block() {
    // With the seesaw as at the start, and resting on its other end.
    for tipped in [false, true] {
        let mut run = Run::new();
        if tipped {
            run.stand(45.8, 1.6);
            run.wait(120);
            assert!(run.rotation("seesaw") < -10.0);
        }
        run.stand(47.05, 0.6);
        let back = walk_until(&mut run, Action::Left, 30, |feet| {
            feet.x < 41.0 && feet.y > 1.1
        });
        assert!(back, "tipped {tipped}: stopped at {}", run.feet());
    }
}

#[test]
fn from_the_pit_with_the_seesaw_held_the_hill_is_still_reached() {
    let mut run = Run::new();
    run.put("boulder", 41.7, 0.6);
    run.wait(120);
    run.stand(47.05, 0.6);
    // Back on the raised end, and from there over the gap.
    let on = (0..6).any(|_| {
        run.press(Action::Jump);
        run.hold(&[Action::Left, Action::Jump], 24);
        run.wait(30);
        let feet = run.feet();
        feet.x < 46.4 && feet.y > 1.2
    });
    assert!(on, "stopped at {}", run.feet());
    // Down to the middle of the seesaw, for a run up to its end.
    assert!(walk_until(&mut run, Action::Left, 5, |feet| feet.x < 45.0));
    for _ in 0..60 {
        if run.feet().x >= 45.9 {
            break;
        }
        run.hold(&[Action::Right], 1);
    }
    run.press(Action::Jump);
    run.hold(&[Action::Right, Action::Jump], 45);
    run.wait(30);
    let feet = run.feet();
    assert!(feet.x > 47.4 && feet.y > 2.7, "stopped at {feet}");
}

#[test]
fn the_gate_does_not_come_up_into_what_was_pushed_under_it() {
    let mut run = Run::new();
    run.stand(34.0, 0.0);
    run.wait(120);
    run.put("crate-heavy", 36.6, 0.6);
    run.stand(2.0, 0.0);
    run.wait(200);
    assert_eq!(run.at("gate").y, -1.6, "{}", run.at("crate-heavy"));
    run.put("crate-heavy", 31.9, 0.5);
    run.wait(200);
    assert_eq!(run.at("gate").y, 1.5);
}

/// The gate is 36.35 to 36.85: past it is past this.
const PAST_THE_GATE: f32 = 37.0;

#[test]
fn who_steps_on_the_plate_does_not_get_past_the_gate() {
    // From the plate and from a run up to it, jumping at any moment or not at
    // all, and jumping again and again.
    for start in [34.0, 34.8, 32.6, 30.5] {
        for first in (0..=48).step_by(6).map(Some).chain([None]) {
            for again in [false, true] {
                let mut run = Run::new();
                // Out of the way: the walker would push it onto the plate.
                run.put("crate-heavy", 22.0, 2.5);
                run.stand(start, 0.0);
                if start >= 34.0 {
                    run.wait(120);
                    assert_eq!(run.at("gate").y, -1.6);
                }
                for step in 0..150 {
                    let mut input = Input::default()
                        .with_held(Action::Right)
                        .with_held(Action::Fast);
                    if let Some(first) = first
                        && step >= first
                    {
                        input = input.with_held(Action::Jump);
                        if step == first || (again && (step - first) % 20 == 0) {
                            input = input.with_pressed(Action::Jump);
                        }
                    }
                    simulate(&mut run.0, [input]);
                }
                let feet = run.feet();
                assert!(
                    feet.x < PAST_THE_GATE,
                    "from {start}, jump at {first:?}, again {again}: {feet}"
                );
            }
        }
    }
}

#[test]
fn only_the_heavy_crate_holds_the_gate_open() {
    let mut run = Run::new();
    run.put("crate-light", 34.0, 0.6);
    run.wait(180);
    assert_eq!(run.at("gate").y, 1.5);
    run.put("crate-light", 10.0, 0.4);
    run.put("crate-heavy", 34.0, 0.7);
    run.wait(180);
    assert_eq!(run.at("gate").y, -1.6);
}

#[test]
fn the_boulder_holds_the_seesaw_down_on_its_end() {
    let mut run = Run::new();
    // On the block, behind the boulder, pushing it off.
    run.stand(39.8, 1.2);
    run.hold(&[Action::Right], 60);
    run.stand(2.0, 0.0);
    run.wait(300);
    let boulder = run.at("boulder");
    assert!((41.4..44.0).contains(&boulder.x), "{boulder}");
    assert!(run.rotation("seesaw") > 10.0);
    // And keeps it so with the walker on the other half.
    run.stand(45.5, 1.6);
    run.wait(120);
    assert!(run.rotation("seesaw") > 5.0);
}

#[test]
fn running_and_jumping_does_not_skip_the_seesaw() {
    let mut run = Run::new();
    // The boulder stays on its block: the right end is up, the left one down.
    run.stand(42.0, 0.5);
    for _ in 0..12 {
        run.press(Action::Jump);
        run.hold(&[Action::Right, Action::Fast, Action::Jump], 40);
        let feet = run.feet();
        assert!(feet.x < 47.4 || feet.y < 2.5, "{feet}");
    }
}

#[test]
fn the_log_does_not_open_the_gate_by_itself() {
    let mut run = Run::new();
    // Behind it on the plateau, a push toward the ramp.
    run.stand(22.0, 2.0);
    run.hold(&[Action::Right], 120);
    assert!(run.at("log").x > 24.0, "it was pushed");
    run.stand(2.0, 0.0);
    run.wait(1200);
    assert_eq!(run.at("gate").y, 1.5, "the log is at {}", run.at("log"));
}

/// Frames to look at, in `out/grove`. Needs a GPU:
/// `cargo test -p demo-grove --release --lib pictures -- --ignored`
#[test]
#[ignore = "draws pictures to look at"]
fn pictures() {
    use quilha_engine::{CaptureOptions, capture_after};

    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/grove");
    std::fs::create_dir_all(&folder).expect("the folder is made");
    let shoot = |name: &str, size, at: (f32, f32), lit: bool, keys: &[Action]| {
        let mut run = Run::new();
        if lit {
            for at in [(6.0, 0.0), (20.0, 2.0), (37.9, 0.0), (49.4, 2.8)] {
                run.queue(move |playing, stage| {
                    sense::put(stage, playing.walker, at.into(), 0.0);
                });
            }
        }
        run.queue(move |playing, stage| sense::put(stage, playing.walker, at.into(), 0.0));
        let mut inputs = vec![Input::default(); 300];
        inputs.extend(keys.iter().map(|&key| Input::default().with_pressed(key)));
        let options = CaptureOptions {
            size,
            ..Default::default()
        };
        let picture = capture_after(&mut run.0, inputs, options).expect("it is drawn");
        let path = folder.join(format!("t4b-{name}.png"));
        picture.save(path).expect("it is saved");
    };
    let (wide, ultra, narrow) = ((1280, 720), (1680, 720), (960, 720));
    shoot("start", wide, (2.0, 0.0), false, &[]);
    shoot("start-21x9", ultra, (0.3, 0.0), false, &[]);
    shoot("start-4x3", narrow, (2.0, 0.0), false, &[]);
    shoot("middle", wide, (29.0, 0.4), false, &[]);
    shoot("plateau", wide, (20.0, 2.0), false, &[]);
    shoot("end", wide, (49.6, 2.8), true, &[]);
    shoot("portal", (2560, 1440), (50.6, 2.8), true, &[]);
    shoot("end-21x9", ultra, (53.9, 2.8), true, &[]);
    shoot("end-4x3", narrow, (53.0, 2.8), true, &[]);
    shoot("menu", wide, (6.0, 0.0), false, &[Action::Pause]);
    shoot("finished", wide, (52.0, 2.8), true, &[]);
}

/// The feet, the points of both tails and whether the walker faces left.
type Hanging = (Vec2, [Vec<Vec2>; 2], bool);

fn hanging(run: &mut Run) -> Hanging {
    run.look(|playing, stage| {
        let feet = position(stage, playing.walker);
        (feet, playing.scarf.points(), playing.facing_left)
    })
}

fn tail_length(points: &[Vec2]) -> f32 {
    points
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum()
}

/// Meters of the tails.
const TAILS: [f32; 2] = [0.525, 0.375];

fn assert_whole(points: &[Vec<Vec2>; 2]) {
    for (points, long) in points.iter().zip(TAILS) {
        let now = tail_length(points);
        assert!((now - long).abs() < 1e-3, "{now} and not {long}");
        for (i, three) in points.windows(3).enumerate() {
            let turn = (three[1] - three[0]).angle_to(three[2] - three[1]);
            assert!(turn.abs() < 0.51, "a fold of {turn} at {i}");
        }
    }
}

/// Standing, running, turning, jumping, falling and pushing.
fn restless() -> Vec<Input> {
    use Action::{Fast, Jump, Left, Right};
    let parts: [(usize, &[Action]); 13] = [
        (40, &[]),
        (40, &[Right]),
        (30, &[]),
        (25, &[Left, Fast]),
        (20, &[Right, Fast]),
        // Turning again and again, before it settles.
        (4, &[Left]),
        (5, &[Right]),
        (6, &[Left]),
        (45, &[Right, Fast, Jump]),
        (90, &[Right]),
        (20, &[Left, Jump]),
        (30, &[Left]),
        (60, &[]),
    ];
    let mut inputs = Vec::new();
    for (count, held) in parts {
        for step in 0..count {
            let mut input = Input::default();
            for &action in held {
                input = input.with_held(action);
                if action == Jump && step == 0 {
                    input = input.with_pressed(Jump);
                }
            }
            inputs.push(input);
        }
    }
    inputs
}

#[test]
fn the_scarf_never_stretches_folds_or_jumps() {
    let mut run = Run::new();
    run.wait(1);
    let seen = std::rc::Rc::new(RefCell::new(Vec::new()));
    let inputs = restless();
    for _ in &inputs {
        let seen = seen.clone();
        run.queue(move |playing, stage| {
            let feet = position(stage, playing.walker);
            let hanging: Hanging = (feet, playing.scarf.points(), playing.facing_left);
            seen.borrow_mut().push(hanging);
        });
    }
    simulate(&mut run.0, inputs);
    let seen = seen.borrow();
    assert!(seen.iter().any(|(_, _, left)| *left));
    let mut most = 0.0_f32;
    for pair in seen.windows(2) {
        let [(feet, points, _), (then, moved, _)] = pair else {
            unreachable!();
        };
        assert_whole(moved);
        for (points, moved) in points.iter().zip(moved) {
            // Of the neck, from the feet.
            let knot = (points[0] - *feet).distance(moved[0] - *then);
            assert!(knot < 0.031, "{knot}");
            for (a, b) in points.iter().zip(moved) {
                most = most.max((*a - *feet).distance(*b - *then));
            }
        }
    }
    // Meters in a step, over the walker, who turns and runs the other way.
    assert!(most < 0.2, "{most}");
    assert!(most > 0.02, "it does not move");
}

#[test]
fn the_scarf_follows_flies_and_settles_behind() {
    let mut run = Run::new();
    run.wait(60);
    let tip = |run: &mut Run| {
        let (feet, points, _) = hanging(run);
        points[0][8] - feet
    };
    let still = tip(&mut run);
    assert!(still.x < -0.2 && still.y < 0.75, "{still}");
    run.hold(&[Action::Right], 60);
    let running = tip(&mut run);
    assert!(running.x < -0.42 && running.y > still.y + 0.1, "{running}");
    run.wait(120);
    let after = tip(&mut run);
    assert!(after.distance(still) < 0.15, "{after} and not {still}");
    run.hold(&[Action::Left], 3);
    run.wait(150);
    let left = tip(&mut run);
    assert!(left.x > 0.2, "to the other side: {left}");
    // Falling, it goes up.
    run.stand(2.0, 7.0);
    run.wait(40);
    let (feet, points, _) = hanging(&mut run);
    assert!(feet.y > 0.5, "still in the air");
    assert!(points[0][8].y > points[0][0].y + 0.2);
}

#[test]
fn the_scarf_goes_whole_to_where_the_walker_is_put() {
    let mut run = Run::new();
    run.wait(1);
    let (home, first, _) = hanging(&mut run);
    run.hold(&[Action::Right, Action::Fast], 90);
    // Off the level: back to the lantern, or to the start.
    run.stand(12.0, -6.0);
    let (feet, points, _) = hanging(&mut run);
    assert_whole(&points);
    assert!(points[0].iter().all(|point| point.distance(feet) < 1.5));

    run.hold(&[Action::Right], 60);
    run.press(Action::Pause);
    let (_, before, _) = hanging(&mut run);
    assert_eq!(hanging(&mut run).1, before, "it stops with the game");
    run.press(Action::Back);
    // Restarting is not a step of the game: seen before the next one.
    run.press(Action::Confirm);
    let (feet, points, left) = hanging(&mut run);
    assert!(feet.distance(home) < 0.02 && !left, "{feet}");
    assert_whole(&points);
    for (a, b) in points.iter().flatten().zip(first.iter().flatten()) {
        assert!(a.distance(*b) < 0.02, "{a} and not {b}");
    }
    // Every piece is at its place, and not on the way to it.
    let far = run.look(|playing, stage| {
        let feet = position(stage, playing.walker);
        let pieces = playing.scarf.entities();
        assert_eq!(pieces.len(), 2 * (scarf::LONG + scarf::SHORT));
        let away = pieces
            .iter()
            .map(|&piece| position(stage, piece).distance(feet));
        away.fold(0.0, f32::max)
    });
    assert!(far < 1.5, "{far}");
}
