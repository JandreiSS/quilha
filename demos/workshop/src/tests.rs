//! The rules, played without a window or a GPU.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use quilha_engine::glam::Quat;
use quilha_engine::render::Lighting;
use quilha_engine::scene::{Command, ComponentKind};
use quilha_engine::{App, InputScript, Report, simulate};

use super::*;

type Change = Box<dyn FnOnce(&mut Playing, &mut Stage)>;

/// The game, with a way to put things elsewhere and to look inside.
#[derive(Default)]
struct Probe {
    game: Workshop,
    /// Done before the next step.
    change: RefCell<Option<Change>>,
    /// The step and the place where the player was inside of the door, or of
    /// anything that does not move for longer than a graze.
    inside: Vec<(u64, Vec3)>,
    /// The last step it touched anything, and how many in a row.
    touching: (u64, u32),
    door: Cell<f32>,
    /// As the last step left it.
    lighting: Cell<Lighting>,
    /// Steps in a row off the ground, now and at most.
    air: (u32, u32),
}

impl Game for Probe {
    fn start(&mut self, stage: &mut Stage) -> Result<(), EngineError> {
        self.game.start(stage)
    }

    fn step(&mut self, stage: &mut Stage, input: &Input) {
        let playing = self.game.playing.as_mut().unwrap();
        // Physics is as the last step left it.
        let now = stage.step();
        for entity in stage.physics.overlaps(playing.player) {
            // What is loose may lean on it.
            if stage.physics.mass(entity).is_some() {
                continue;
            }
            // Climbing the edge of something low it may graze it for some steps.
            // Not the door, ever.
            let (last, count) = self.touching;
            let count = if last + 1 >= now { count + 1 } else { 1 };
            self.touching = (now, count);
            if entity == playing.door.entity() || count > 10 {
                self.inside.push((now - 1, position(stage, playing.player)));
            }
        }
        let state = stage.world.get::<WalkerState>(playing.player);
        let flies = state.is_some_and(|state| !state.grounded);
        let air = if flies { self.air.0 + 1 } else { 0 };
        self.air = (air, self.air.1.max(air));
        if let Some(change) = self.change.take() {
            change(playing, stage);
        }
        self.game.step(stage, input);
        self.lighting.set(*stage.lighting);
        self.door
            .set(self.game.playing.as_ref().unwrap().door.angle());
    }

    fn overlay(&self) -> Overlay {
        self.game.overlay()
    }
}

struct Run(GameApp<Probe>);

/// The scene, without the models that only are drawn: reading them takes time.
fn document() -> Document {
    let mut document = whole();
    let shown: Vec<String> = document
        .entities()
        .iter()
        .filter(|entity| {
            let has = |kind| entity.component(kind).is_some();
            has(ComponentKind::Model)
                && !has(ComponentKind::MeshCollider)
                && !has(ComponentKind::Animation)
        })
        .map(|entity| entity.id.clone())
        .collect();
    for entity in shown {
        let component = ComponentKind::Model;
        document
            .apply(Command::RemoveComponent { entity, component })
            .unwrap();
    }
    document
}

fn whole() -> Document {
    Document::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("scenes/workshop.ron")).unwrap()
}

impl Run {
    fn new() -> Self {
        Self(GameApp::open("Test", &document(), Probe::default()).unwrap())
    }

    fn change(&mut self, change: impl FnOnce(&mut Playing, &mut Stage) + 'static) {
        *self.0.game().change.borrow_mut() = Some(Box::new(change));
        self.wait(1);
    }

    /// Puts the player there, looking along `yaw` and `pitch`, in degrees.
    fn stand(&mut self, at: Vec3, yaw: f32, pitch: f32) {
        self.change(move |playing, stage| {
            let camera = stage.entity("player-camera").unwrap();
            stage.world.get_mut::<Transform>(camera).unwrap().rotation[0] = pitch;
            let mut place = stage.world.get_mut::<Transform>(playing.player).unwrap();
            place.position = at.to_array();
            place.rotation[1] = yaw;
        });
    }

    fn put(&mut self, id: &'static str, at: Vec3, yaw: f32) {
        self.change(move |_, stage| {
            let entity = stage.entity(id).unwrap();
            let mut place = stage.world.get_mut::<Transform>(entity).unwrap();
            place.position = at.to_array();
            place.rotation = [0.0, yaw, 0.0];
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

    /// Holds them and jumps whenever it can.
    fn jump(&mut self, actions: &[Action], steps: usize) {
        let input = actions
            .iter()
            .fold(Input::default(), |input, &action| input.with_held(action));
        let input = input.with_pressed(Action::Jump);
        simulate(&mut self.0, std::iter::repeat_n(input, steps));
    }

    fn press(&mut self, action: Action) {
        simulate(&mut self.0, [Input::default().with_pressed(action)]);
    }

    fn report(&self) -> Report {
        self.0.report()
    }

    fn playing(&self) -> &Playing {
        self.0.game().game.playing.as_ref().unwrap()
    }

    fn door(&self) -> f32 {
        self.0.game().door.get()
    }

    fn feet(&self) -> Vec3 {
        self.report().walker.unwrap().position.into()
    }

    fn place(&self, id: &str) -> Vec3 {
        let entities = self.report().entities;
        let found = entities.iter().find(|entity| entity.id == id);
        found.unwrap().position.into()
    }

    fn heard(&self, name: &str) -> usize {
        let sounds = self.report().sounds;
        sounds.iter().filter(|sound| sound.name == name).count()
    }

    #[track_caller]
    fn assert_never_inside(&self) {
        let inside = &self.0.game().inside;
        assert!(inside.is_empty(), "{:?}", &inside[..inside.len().min(5)]);
    }
}

const WALKS: [&[Action]; 9] = [
    &[],
    &[Action::Forward],
    &[Action::Back],
    &[Action::Left],
    &[Action::Right],
    &[Action::Forward, Action::Left],
    &[Action::Forward, Action::Right],
    &[Action::Back, Action::Left],
    &[Action::Back, Action::Right],
];

/// Whether there is room for the player at `at`, with the door at `angle`.
fn has_room(at: Vec3, angle: f32) -> bool {
    let hinge = Vec3::new(3.65, 0.0, -1.42);
    let (sin, cos) = angle.to_radians().sin_cos();
    let leaf = Vec3::new(sin, 0.0, cos);
    let along = (at - hinge).dot(leaf).clamp(0.0, 0.9);
    let from_door = at.distance(hinge + leaf * along) - 0.0225;
    // The posts on the sides of the doorway.
    let to_wall = |z: [f32; 2]| {
        let (x, z) = (at.x.clamp(3.5, 3.8), at.z.clamp(z[0], z[1]));
        Vec3::new(at.x - x, 0.0, at.z - z).length()
    };
    let from_wall = to_wall([-3.0, -1.45]).min(to_wall([-0.5, 3.0]));
    from_door > 0.32 && from_wall > 0.32
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    Walk,
    Run,
    /// Running.
    Jump,
}

/// Uses the door with the player near it, standing and walking against it in
/// every direction, with the door at rest anywhere. Of all these cases, takes
/// one in `every`, from the one numbered `first`.
fn door_against_player(first: usize, every: usize) -> usize {
    let mut run = Run::new();
    // Nothing else in the way.
    for (index, id) in ["crate-5", "crate-6"].into_iter().enumerate() {
        run.put(id, Vec3::new(5.0 + index as f32, 0.2255, 2.5), 0.0);
    }
    let starts = [90.0, 0.0, 65.0, 40.0, 12.0];
    let steps = |from: f32, to: f32| {
        let count = ((to - from) / 0.1).round() as i32;
        (0..=count).map(move |step| from + 0.1 * step as f32)
    };
    let mut cases = Vec::new();
    for start in starts {
        for x in steps(2.55, 4.75) {
            for z in steps(-2.65, 0.25) {
                let at = Vec3::new(x, 0.01, z);
                // The figure is there.
                if has_room(at, start) && (x > 3.15 || z > -1.3) {
                    let walks = WALKS
                        .into_iter()
                        .flat_map(|walk| [Way::Walk, Way::Run, Way::Jump].map(|way| (walk, way)));
                    cases.extend(walks.map(|walk| (start, at, walk)));
                }
            }
        }
    }
    let mut taken = 0;
    for (start, at, (walk, way)) in cases.into_iter().skip(first).step_by(every) {
        let case = format!("door at {start}, player at {at}, walking {walk:?}, {way:?}");
        let mut keys = walk.to_vec();
        if way != Way::Walk {
            keys.push(Action::Fast);
        }
        let creaks = run.heard("creak");
        run.stand(Vec3::new(5.3, 0.01, 1.0), 0.0, 0.0);
        run.wait(1);
        run.change(move |playing, stage| playing.door.put(stage, start));
        run.wait(1);
        run.stand(at, 0.0, 0.0);
        run.change(|playing, _| {
            playing.door.toggle();
        });
        // Closing, waiting and opening again.
        if way == Way::Jump {
            run.jump(&keys, 110);
        } else {
            run.hold(&keys, 110);
        }
        for _ in 0..200 {
            if run.playing().door.is_at_rest() {
                break;
            }
            run.wait(1);
        }
        let inside = &run.0.game().inside;
        assert!(inside.is_empty(), "{case}: {:?}", inside.first());
        assert!(run.playing().door.is_at_rest(), "{case}: still moving");
        // At most once more, to open again.
        assert!(run.heard("creak") - creaks <= 1, "{case}: goes on and on");
        // It can still leave.
        let end = run.feet();
        assert!(end.y >= 0.0, "{case}: at {end}");
        let leaves = WALKS[1..].iter().any(|walk| {
            run.hold(walk, 25);
            run.feet().distance(end) > 0.3
        });
        assert!(leaves, "{case}: stuck at {end}");
        taken += 1;
    }
    run.assert_never_inside();
    // A jump takes 52 steps, and more from the base of the figure: it never hangs on the door.
    let (_, longest) = run.0.game().air;
    assert!(longest <= 65, "{longest} steps in the air");
    taken
}

#[test]
fn the_door_never_enters_or_traps_the_player() {
    assert!(door_against_player(0, 1009) > 40);
}

/// `cargo test -p demo-workshop --lib -- --ignored`
#[test]
#[ignore = "takes minutes"]
fn the_door_never_enters_or_traps_the_player_anywhere() {
    std::thread::scope(|scope| {
        for first in 0..12 {
            scope.spawn(move || println!("{} cases", door_against_player(first, 12)));
        }
    });
}

/// Panics if anything left the rooms or is in the wall between them.
#[track_caller]
fn assert_all_inside(run: &Run, case: &str) {
    let report = run.report();
    let player = report.walker.as_ref().unwrap().position;
    let loose = report.entities.iter().filter(|e| e.id != "door");
    let places = loose.map(|entity| (entity.id.as_str(), Vec3::from(entity.position)));
    for (id, at) in places.chain([("player", player.into())]) {
        // Something on its head may push it down a little.
        let low = if id == "player" { -0.03 } else { 0.01 };
        let high = if id == "player" { 1.25 } else { 2.95 };
        let outside = at.y < low || at.y > high || at.x < -3.6 || at.x > 6.8 || at.z.abs() > 3.0;
        let in_wall = at.x > 3.5 && at.x < 3.8 && (at.z < -1.45 || at.z > -0.5 || at.y > 2.1);
        assert!(!outside && !in_wall, "{case}: {id} is at {at}");
    }
}

/// Someone who does anything: runs, jumps, looks around, takes things, throws
/// them, uses the door and pauses.
fn play_wildly(seed: u32, steps: usize) {
    let mut run = Run::new();
    let mut state = seed.wrapping_mul(0x9e37_79b9) | 1;
    let mut random = move |below: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state % below
    };
    let mut step = 0;
    while step < steps {
        let walk = WALKS[random(9) as usize];
        let turn = Vec2::new(random(121) as f32 - 60.0, random(41) as f32 - 20.0);
        let (fast, turning) = (random(2) == 0, random(20) as usize);
        for index in 0..10 + random(50) as usize {
            let mut input = walk
                .iter()
                .fold(Input::default(), |input, &action| input.with_held(action));
            if fast {
                input = input.with_held(Action::Fast);
            }
            if index < turning {
                input = input.with_look(turn);
            }
            for (action, chance) in [
                (Action::Interact, 25),
                (Action::Jump, 60),
                (Action::Pause, 400),
            ] {
                if random(chance) == 0 {
                    input = input.with_pressed(action);
                }
            }
            simulate(&mut run.0, [input]);
            step += 1;
            assert_all_inside(&run, &format!("seed {seed}, step {step}"));
        }
    }
    let used = ["creak", "pick up", "footstep"].map(|name| run.heard(name));
    println!("seed {seed}: {used:?} {} impacts", run.heard("impact"));
    let inside = &run.0.game().inside;
    assert!(
        inside.is_empty(),
        "seed {seed}: {:?}",
        &inside[..inside.len().min(5)]
    );
}

#[test]
fn nothing_leaves_the_rooms_whatever_the_player_does() {
    std::thread::scope(|scope| {
        for seed in 1..=4 {
            scope.spawn(move || play_wildly(seed, 1500));
        }
    });
}

/// `cargo test -p demo-workshop --lib -- --ignored`
#[test]
#[ignore = "takes minutes"]
fn nothing_leaves_the_rooms_in_a_long_game() {
    std::thread::scope(|scope| {
        for seed in 101..=112 {
            scope.spawn(move || play_wildly(seed, 60_000));
        }
    });
}

/// Looks at `target` from `feet`: yaw and pitch, in degrees.
fn aim_at(feet: Vec3, target: Vec3) -> (f32, f32) {
    let way = target - (feet + Vec3::Y * 1.65);
    let yaw = (-way.x).atan2(-way.z).to_degrees();
    let pitch = way.y.atan2(way.with_y(0.0).length()).to_degrees();
    (yaw, pitch)
}

impl Run {
    fn look_at(&mut self, target: Vec3) {
        let feet = self.feet();
        let (yaw, pitch) = aim_at(feet, target);
        self.stand(feet, yaw, pitch);
    }

    /// Stands there and takes `id`.
    fn take(&mut self, id: &str, from: Vec3) {
        let (yaw, pitch) = aim_at(from, self.place(id));
        self.stand(from, yaw, pitch);
        self.wait(1);
        assert_eq!(self.report().texts, ["E   Pegar"]);
        self.press(Action::Interact);
        assert_eq!(self.report().texts, ["E   Soltar"]);
    }

    /// Stands there with what it carries already in place, as it would be after
    /// walking there.
    fn stand_with(&mut self, id: &'static str, at: Vec3, yaw: f32, pitch: f32) {
        self.stand(at, yaw, pitch);
        self.change(move |playing, stage| {
            let entity = stage.entity(id).unwrap();
            let eye = stage.eye(playing.player).unwrap();
            let mut place = stage.world.get_mut::<Transform>(entity).unwrap();
            place.position = (eye.position + eye.direction * 0.1).to_array();
            if playing.carry.held().is_none() {
                playing.carry.take(stage, entity, eye);
            }
        });
    }

    fn holds(&self) -> bool {
        self.playing().carry.held().is_some()
    }
}

#[test]
fn the_door_opens_to_the_same_side_from_both_rooms_and_shuts_with_a_slam() {
    let open = 90.0;
    for (x, look) in [(2.4, -90.0), (4.9, 90.0)] {
        let mut run = Run::new();
        run.stand(Vec3::new(x, 0.01, -0.95), look, -10.0);
        run.wait(1);
        assert_eq!(run.report().texts, ["E   Abrir a porta"]);
        run.press(Action::Interact);
        run.wait(20);
        assert!((10.0..80.0).contains(&run.door()));
        run.wait(40);
        assert_eq!(run.door(), open);
        run.stand(Vec3::new(x, 0.01, -0.7), look, -10.0);
        run.look_at(Vec3::new(4.15, 1.2, -1.42));
        run.wait(1);
        assert_eq!(run.report().texts, ["E   Fechar a porta"]);
        run.press(Action::Interact);
        run.wait(60);
        assert_eq!(run.door(), 0.0);
        assert_eq!((run.heard("creak"), run.heard("slam")), (2, 1));
    }
}

#[test]
fn the_door_waits_for_who_stands_where_it_opens_to() {
    let mut run = Run::new();
    run.stand(Vec3::new(4.25, 0.01, -0.95), 90.0, -10.0);
    run.wait(1);
    run.press(Action::Interact);
    run.wait(60);
    let ajar = run.door();
    assert!((5.0..80.0).contains(&ajar), "{ajar}");
    // Steps back, and it goes on.
    run.hold(&[Action::Back], 25);
    run.wait(70);
    assert_eq!(run.door(), 90.0);
    run.assert_never_inside();
}

#[test]
fn the_player_slides_along_the_door_and_falls_from_it() {
    let mut run = Run::new();
    // Against the closed door, from both sides, walking and jumping.
    for (x, into) in [(3.2, Action::Right), (4.1, Action::Left)] {
        for along in [Action::Forward, Action::Back] {
            let start = Vec3::new(x, 0.01, if along == Action::Back { -1.1 } else { -0.85 });
            run.stand(start, 0.0, 0.0);
            run.hold(&[into], 30);
            let before = run.feet();
            run.hold(&[into, along], 12);
            let way = (run.feet().z - before.z).abs();
            assert!(way > 0.2, "only {way} along the door from {start}");
            run.stand(start, 0.0, 0.0);
            run.jump(&[into, Action::Fast], 200);
        }
    }
    let (_, longest) = run.0.game().air;
    // The top of the doorway cuts them short.
    assert!((15..=30).contains(&longest), "{longest} steps in the air");
}

#[test]
fn the_door_moves_smoothly() {
    let mut run = Run::new();
    run.stand(Vec3::new(2.4, 0.01, -0.95), -90.0, -10.0);
    run.wait(1);
    run.press(Action::Interact);
    let (mut last, mut speed, mut steps) = (run.door(), run.door(), 1);
    while run.door() != 90.0 {
        run.wait(1);
        let now = run.door() - last;
        assert!(now > 0.0 && (now - speed).abs() < 0.35, "{speed} to {now}");
        (last, speed, steps) = (run.door(), now, steps + 1);
    }
    assert!((50..=60).contains(&steps), "{steps}");
}

#[test]
fn a_crate_in_the_doorway_stops_the_door_which_opens_again() {
    for z in [-1.1, -0.95, -0.76] {
        for x in [3.5, 3.65, 3.85] {
            let mut run = Run::new();
            run.stand(Vec3::new(2.4, 0.01, -0.6), -90.0, 0.0);
            run.change(|playing, stage| playing.door.put(stage, 90.0));
            run.put("crate-4", Vec3::new(x, 0.2255, z), 10.0);
            run.wait(10);
            run.change(|playing, _| {
                playing.door.toggle();
            });
            run.wait(260);
            let case = format!("crate at {x}, {z}: door at {}", run.door());
            // Pushed out of the way, or it stays open.
            assert!([0.0, 90.0].contains(&run.door()), "{case}");
            assert!(run.heard("creak") <= 1, "{case}");
            assert!(run.heard("impact") <= 6, "{case}");
            assert_all_inside_but(&run, "crate-4", &case);
        }
    }
}

/// Back in its place before each step. Against the player it would slip aside
/// or not by a hair, which is not the same on every system.
#[test]
fn a_crate_that_cannot_move_makes_the_door_open_again() {
    let at = Vec3::new(3.65, 0.2255, -0.9);
    let mut run = Run::new();
    run.stand(Vec3::new(2.4, 0.01, -0.9), -90.0, 0.0);
    run.change(|playing, stage| playing.door.put(stage, 90.0));
    run.put("crate-4", at, 0.0);
    run.change(|playing, _| {
        playing.door.toggle();
    });
    let mut least = 90.0_f32;
    for _ in 0..260 {
        if run.heard("creak") == 0 {
            run.put("crate-4", at, 0.0);
        } else {
            run.wait(1);
        }
        least = least.min(run.door());
    }
    assert!((2.0..80.0).contains(&least), "it closed up to {least}");
    assert_eq!(run.door(), 90.0);
    assert_eq!((run.heard("creak"), run.heard("slam")), (1, 0));
    assert_all_inside_but(&run, "crate-4", "after opening again");
}

#[test]
fn a_new_creak_stops_the_one_before() {
    let mut run = Run::new();
    run.stand(Vec3::new(2.4, 0.01, -0.95), -90.0, -10.0);
    run.wait(1);
    for _ in 0..3 {
        run.press(Action::Interact);
        run.wait(9);
    }
    let sounds = run.report().sounds;
    let creaks: Vec<_> = sounds.iter().filter(|s| s.name == "creak").collect();
    assert_eq!(creaks.len(), 3);
    for two in creaks.windows(2) {
        assert_eq!(two[0].stopped, Some(two[1].step));
    }
    assert_eq!(creaks[2].stopped, None);
}

/// The doorway is a place for it too.
#[track_caller]
fn assert_all_inside_but(run: &Run, id: &str, case: &str) {
    let at = run.place(id);
    assert!(at.y > 0.2 && at.y < 0.5, "{case}: {at}");
    assert_all_inside(run, case);
}

#[test]
fn a_crate_is_carried_through_the_doorway() {
    let mut run = Run::new();
    run.change(|playing, stage| playing.door.put(stage, 90.0));
    run.take("crate-4", Vec3::new(1.5, 0.01, 0.3));
    let start = Vec3::new(2.3, 0.01, -0.95);
    run.stand_with("crate-4", start, -90.0, -20.0);
    run.wait(60);
    run.hold(&[Action::Forward], 55);
    run.wait(20);
    assert!(run.holds(), "it slipped");
    assert!(run.feet().x > 4.5, "stuck at {}", run.feet());
    assert!(run.place("crate-4").x > run.feet().x + 0.9);
    // And back, with the crate ahead again.
    run.stand(run.feet(), 90.0, -20.0);
    run.wait(60);
    run.hold(&[Action::Forward], 100);
    assert!(run.holds() && run.feet().x < 3.0, "at {}", run.feet());
    run.press(Action::Interact);
    run.wait(90);
    assert!(run.place("crate-4").y < 0.24);
    assert_all_inside(&run, "after letting go");
    run.assert_never_inside();
}

#[test]
fn what_is_carried_follows_the_look_and_turns_with_it() {
    let mut run = Run::new();
    run.take("crate-4", Vec3::new(1.5, 0.01, 0.3));
    run.stand(Vec3::new(1.8, 0.01, 1.0), 0.0, 0.0);
    run.wait(60);
    let turned = |run: &Run| {
        let entities = run.report().entities;
        entities
            .iter()
            .find(|e| e.id == "crate-4")
            .unwrap()
            .rotation[1]
    };
    let eye = run.feet() + Vec3::Y * 1.65;
    let first = turned(&run);
    assert!(run.place("crate-4").distance(eye + Vec3::NEG_Z * 1.3) < 0.02);
    run.stand(run.feet(), 90.0, 0.0);
    run.wait(60);
    assert!(run.place("crate-4").distance(eye + Vec3::NEG_X * 1.3) < 0.02);
    let change = (turned(&run) - first).rem_euclid(360.0);
    assert!((change - 90.0).abs() < 1.0, "{change}");
    // It does not lag behind who runs.
    run.stand_with("crate-4", Vec3::new(1.2, 0.01, 2.4), 0.0, 0.0);
    run.wait(40);
    run.hold(&[Action::Forward, Action::Fast], 35);
    let ahead = run.feet().z - run.place("crate-4").z;
    assert!((ahead - 1.3).abs() < 0.15, "{ahead}");
}

#[test]
fn a_carried_crate_does_not_cross_walls_nor_knock_all_the_time() {
    // Against each wall, up and down, for two seconds each.
    let mut run = Run::new();
    run.take("crate-4", Vec3::new(1.5, 0.01, 0.3));
    for (at, yaw) in [
        (Vec3::new(3.1, 0.01, 1.5), -90.0),
        (Vec3::new(3.1, 0.01, -0.1), -90.0),
        (Vec3::new(1.8, 0.01, 2.6), 180.0),
        (Vec3::new(-3.1, 0.01, -0.6), 90.0),
    ] {
        for pitch in [0.0, -89.0, 60.0] {
            run.stand_with("crate-4", at, yaw, pitch);
            let heard = run.heard("impact");
            for _ in 0..120 {
                run.wait(1);
                assert_all_inside(&run, &format!("{at}, {yaw}, {pitch}"));
            }
            let heard = run.heard("impact") - heard;
            assert!(heard <= 8, "{heard} knocks at {at}, {pitch}");
        }
    }
}

#[test]
fn what_is_carried_slips_behind_a_wall() {
    let mut run = Run::new();
    run.change(|playing, stage| playing.door.put(stage, 90.0));
    run.take("crate-4", Vec3::new(1.5, 0.01, 0.3));
    run.stand_with("crate-4", Vec3::new(3.0, 0.01, -0.95), -90.0, -10.0);
    run.wait(60);
    assert!(run.holds() && run.place("crate-4").x > 4.0);
    // Sideways, with the wall coming in between.
    let mut hidden = 0;
    for _ in 0..90 {
        run.hold(&[Action::Right], 1);
        let crossed = run.feet().z > -0.2;
        hidden += u32::from(crossed && run.holds());
    }
    assert!(run.feet().z > 1.0, "at {}", run.feet());
    assert!(!run.holds() && hidden <= 25, "held for {hidden} steps");
    assert_eq!(run.heard("put down"), 1);
    run.wait(60);
    assert_all_inside_but(&run, "crate-4", "after it slipped");
}

#[test]
fn what_stays_far_from_the_hands_slips() {
    let mut run = Run::new();
    run.take("crate-4", Vec3::new(1.5, 0.01, 0.3));
    run.stand_with("crate-4", Vec3::new(1.8, 0.01, 2.4), 0.0, 0.0);
    run.wait(40);
    // Pulled away for a moment, again and again: it comes back.
    let away = Vec3::new(1.8, 1.6, -0.2);
    for _ in 0..3 {
        run.put("crate-4", away, 0.0);
        run.wait(30);
        assert!(run.holds());
    }
    // And for longer, in plain sight.
    let mut steps = 0;
    while run.holds() {
        run.put("crate-4", away, 0.0);
        steps += 1;
        assert!(steps < 60, "it never slips");
    }
    assert!((18..=24).contains(&steps), "{steps}");
}

#[test]
fn nothing_is_thrown_fast() {
    let mut run = Run::new();
    run.take("crate-4", Vec3::new(1.5, 0.01, 0.3));
    for (speed, kept) in [(6.0, 3.0), (2.0, 2.0)] {
        run.stand_with("crate-4", Vec3::new(1.8, 0.01, 1.0), 0.0, 0.0);
        run.change(move |playing, stage| {
            let entity = playing.carry.held().unwrap();
            let way = Vec3::new(0.6, 0.0, -0.8);
            stage.physics.set_velocity(entity, way * speed, Vec3::ZERO);
            playing.carry.let_go(stage);
            let [linear, _] = stage.physics.velocity(entity).unwrap();
            assert!(linear.distance(way * kept) < 1e-4, "{linear}");
        });
    }
}

/// How high it comes back after falling 1.5 m, and what is heard.
fn drop(id: &'static str) -> (f32, [usize; 3]) {
    let mut run = Run::new();
    let floor = 0.225;
    run.put(id, Vec3::new(1.5, 1.5 + floor, 1.0), 0.0);
    let heights: Vec<f32> = (0..SECOND * 2)
        .map(|_| {
            run.wait(1);
            run.place(id).y
        })
        .collect();
    let lowest = heights.iter().copied().fold(f32::MAX, f32::min);
    // From the first time it stops falling to the next.
    let turns = |up: bool| move |pair: &[f32]| (pair[1] > pair[0]) == up;
    let hit = heights.windows(2).position(turns(true));
    let after = &heights[hit.unwrap_or(heights.len() - 1)..];
    let falls = after.windows(2).skip(1).position(turns(false));
    let top = &after[..falls.map_or(after.len(), |falls| falls + 2)];
    let back = top.iter().copied().fold(lowest, f32::max) - lowest;
    (
        back,
        ["bounce", "clank", "impact"].map(|name| run.heard(name)),
    )
}

#[test]
fn a_ball_bounces_and_a_crate_does_not() {
    let (ball, [bounces, _, _]) = drop("ball");
    assert!((0.6..1.1).contains(&ball), "{ball}");
    assert!(bounces >= 2, "{bounces}");
    let (can, [_, clanks, _]) = drop("can-2");
    assert!(can < ball / 2.0 && clanks >= 1, "{can}, {clanks}");
    let (crate_, [_, _, knocks]) = drop("crate-4");
    assert!(crate_ < 0.05 && knocks >= 1, "{crate_}, {knocks}");
}

#[test]
fn a_can_dropped_on_the_edge_of_a_crate_falls_and_rolls() {
    let mut run = Run::new();
    run.put("crate-4", Vec3::new(1.5, 0.225, 1.0), 0.0);
    // Lying: upright, a hair decides whether it lands on its side or standing,
    // which is not the same on every system.
    run.change(|_, stage| {
        let can = stage.entity("can-1").unwrap();
        let mut place = stage.world.get_mut::<Transform>(can).unwrap();
        place.position = [1.5, 0.7, 1.245];
        place.rotation = [0.0, 0.0, 90.0];
    });
    let mut turned = 0.0;
    let mut before = None;
    for _ in 0..SECOND * 3 {
        run.wait(1);
        let kept = Rc::new(Cell::new(Vec3::ZERO));
        let axis = Rc::clone(&kept);
        run.change(move |_, stage| {
            let can = stage.entity("can-1").unwrap();
            let [_, spin] = stage.physics.velocity(can).unwrap();
            let up = stage.world.get::<Transform>(can).unwrap().matrix().y_axis;
            // Only what goes around its own axis, lying on the floor.
            let up = up.truncate();
            axis.set(if up.y.abs() < 0.1 {
                up * spin.dot(up)
            } else {
                Vec3::ZERO
            });
        });
        turned += kept.get().length() * DT * 2.0;
        before = Some(run.place("can-1"));
    }
    let at = before.unwrap();
    assert!(at.y < 0.06, "{at}");
    assert!(turned > std::f32::consts::PI, "{turned} rad, {at}");
}

#[test]
fn light_things_fly_farther_and_follow_the_hands_sooner() {
    let throw = |id: &'static str| {
        let mut run = Run::new();
        run.stand_with(id, Vec3::new(1.8, 0.01, 1.0), 0.0, 0.0);
        let speed = Rc::new(Cell::new(0.0));
        let kept = Rc::clone(&speed);
        run.change(move |playing, stage| {
            let entity = playing.carry.held().unwrap();
            stage
                .physics
                .set_velocity(entity, Vec3::NEG_Z * 20.0, Vec3::ZERO);
            playing.carry.let_go(stage);
            kept.set(stage.physics.velocity(entity).unwrap()[0].length());
        });
        speed.get()
    };
    assert!((throw("ball") - 7.0).abs() < 1e-3);
    assert!((throw("crate-4") - 3.0).abs() < 1e-3);

    let behind = |id: &'static str| {
        let mut run = Run::new();
        let at = Vec3::new(1.8, 0.01, 1.0);
        run.stand_with(id, at, 0.0, 0.0);
        run.wait(60);
        run.stand(at, 30.0, 0.0);
        run.wait(8);
        let eye = at + Vec3::Y * 1.65;
        let way = Quat::from_rotation_y(30_f32.to_radians()) * Vec3::NEG_Z;
        run.place(id).distance(eye + way * 1.3)
    };
    let (ball, crate_) = (behind("ball"), behind("crate-4"));
    assert!(ball * 1.5 < crate_, "{ball}, {crate_}");
}

#[test]
fn the_player_leaves_from_between_two_crates() {
    for gap in [0.475, 0.48, 0.52, 0.525, 0.57, 0.59] {
        let mut run = Run::new();
        let off = (0.451 + gap) / 2.0;
        run.put("crate-4", Vec3::new(1.8 - off, 0.2255, 1.0), 0.0);
        run.put("crate-2", Vec3::new(1.8 + off, 0.2255, 1.0), 0.0);
        run.wait(20);
        run.stand(Vec3::new(1.8, 0.8, 1.0), 0.0, 0.0);
        run.wait(90);
        let start = run.feet();
        run.hold(&[Action::Forward], 60);
        let way = run.feet().distance(start);
        assert!(way > 1.0, "{gap}: only {way} from {start}");
    }
}

#[test]
fn carrying_does_not_lift_the_player() {
    // Standing on two crates, takes the lower one and lifts it.
    let mut run = Run::new();
    let top = run.place("crate-3") + Vec3::Y * 0.24;
    run.stand(top, 0.0, -80.0);
    run.wait(20);
    for id in ["crate-1", "crate-3"] {
        run.change(move |playing, stage| {
            playing.carry.let_go(stage);
            let entity = stage.entity(id).unwrap();
            let eye = stage.eye(playing.player).unwrap();
            playing.carry.take(stage, entity, eye);
        });
        let mut highest = 0.0_f32;
        for pitch in [-85.0, -60.0, -30.0, 0.0, 60.0, 89.0] {
            run.stand(run.feet(), 0.0, pitch);
            for _ in 0..30 {
                run.wait(1);
                highest = highest.max(run.feet().y);
            }
        }
        assert!(highest < top.y + 0.1, "{id}: up to {highest}");
    }
    // Nor push it, whatever is held at its feet.
    let mut run = Run::new();
    run.take("crate-4", Vec3::new(1.5, 0.01, 0.3));
    run.stand(Vec3::new(1.8, 0.01, 1.0), 0.0, -89.0);
    run.wait(60);
    let feet = run.feet();
    assert!(feet.distance(Vec3::new(1.8, 0.01, 1.0)) < 0.02, "{feet}");
    // Let go inside of it, the crate stays there until it walks away.
    run.press(Action::Interact);
    run.wait(60);
    assert!(run.feet().distance(feet) < 0.02, "{}", run.feet());
    run.hold(&[Action::Back], 40);
    assert!(run.feet().z > 2.0);
}

#[test]
fn stacked_crates_stay_and_can_be_stacked_again() {
    let mut run = Run::new();
    let start = run.place("crate-3");
    run.wait(600);
    assert!(run.place("crate-3").distance(start) < 0.005);
    run.put("crate-4", Vec3::new(1.8, 0.2255, 0.0), 0.0);
    run.put("crate-2", Vec3::new(1.8, 0.677, 0.0), 0.0);
    run.put("crate-3", Vec3::new(1.8, 1.1285, 0.0), 0.0);
    run.wait(300);
    let top = run.place("crate-3");
    assert!(top.distance(Vec3::new(1.8, 1.12, 0.0)) < 0.02, "{top}");
}

#[test]
fn the_player_walks_up_the_ramp_and_down_the_steps() {
    let mut run = Run::new();
    // The ball is in the way at the top.
    run.put("ball", Vec3::new(3.0, 0.13, 0.5), 0.0);
    run.stand(Vec3::new(-2.9, 0.01, -0.6), 180.0, 0.0);
    let mut heights = Vec::new();
    run.hold(&[Action::Forward], 10);
    for _ in 0..55 {
        run.hold(&[Action::Forward], 1);
        heights.push(run.feet().y);
    }
    let jump = heights.windows(2).map(|two| two[1] - two[0]);
    assert!(jump.fold(0.0, f32::max) < 0.03, "a jolt on the ramp");
    run.wait(20);
    let up = run.feet();
    assert!((up.y - 0.61).abs() < 0.01 && up.z > 1.6, "{up}");
    run.stand(Vec3::new(-2.0, up.y, 2.3), -90.0, 0.0);
    run.hold(&[Action::Forward], 110);
    let down = run.feet();
    assert!(down.y < 0.02 && down.x > 1.4, "{down}");
    run.stand(down, 90.0, 0.0);
    run.hold(&[Action::Forward], 90);
    let up = run.feet();
    assert!((up.y - 0.61).abs() < 0.01 && up.x < 0.3, "{up}");
    run.assert_never_inside();
}

#[test]
fn the_figure_waves_at_who_comes_near() {
    let mut run = Run::new();
    let clip = |run: &Run| run.report().animations[0].clip.clone();
    run.wait(2);
    assert_eq!(clip(&run), "idle");
    run.stand(Vec3::new(2.2, 0.01, -0.9), 0.0, 0.0);
    run.wait(3);
    assert_eq!(clip(&run), "wave");
    run.stand(Vec3::new(2.2, 0.01, 1.2), 0.0, 0.0);
    run.wait(3);
    assert_eq!(clip(&run), "idle");
}

#[test]
fn the_hint_does_not_blink() {
    let mut run = Run::new();
    let at = Vec3::new(1.5, 0.01, 0.3);
    let (yaw, pitch) = aim_at(at, run.place("crate-4"));
    run.stand(at, yaw, pitch);
    run.wait(10);
    // Off it and back, for a few steps at a time.
    for step in 0..60 {
        let away = if step % 6 < 3 { 300.0 } else { -300.0 };
        let look = if step % 3 == 0 { away } else { 0.0 };
        simulate(
            &mut run.0,
            [Input::default().with_look(Vec2::new(look, 0.0))],
        );
        assert_eq!(run.report().texts, ["E   Pegar"], "step {step}");
        assert!(run.playing().hint.alpha > 0.99);
    }
    simulate(
        &mut run.0,
        [Input::default().with_look(Vec2::new(900.0, 0.0))],
    );
    run.wait(20);
    assert!(run.report().texts.is_empty());
}

#[test]
fn the_menu_stops_the_game_changes_the_volume_and_quits() {
    let mut run = Run::new();
    run.wait(5);
    run.press(Action::Pause);
    let feet = run.feet();
    let report = run.report();
    assert!(report.paused);
    let texts = [
        "Pausado",
        "Continuar",
        "Volume",
        "Luz",
        "Pré-calculada",
        "Resolução",
        "Nativa",
        "Ampliação",
        "Quilha",
        "Sair",
    ];
    assert_eq!(report.texts, texts);
    // W and S choose, and do not walk, also in the step that goes on.
    run.press(Action::Back);
    run.press(Action::Left);
    run.press(Action::Left);
    run.press(Action::Forward);
    simulate(
        &mut run.0,
        [Input::default()
            .with_pressed(Action::Confirm)
            .with_held(Action::Forward)],
    );
    assert!(!run.report().paused);
    assert_eq!(run.feet(), feet);
    assert_eq!(run.heard("click"), 3);
    run.change(|_, stage| assert_eq!(stage.audio.volume(), 0.8));
    run.press(Action::Pause);
    run.press(Action::Pause);
    assert!(!run.report().paused && !run.0.window_mode().quit);
    run.press(Action::Pause);
    run.press(Action::Forward);
    run.press(Action::Confirm);
    assert!(run.0.window_mode().quit);
}

#[test]
fn a_script_changes_the_light_in_the_menu_and_back() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/light.ron");
    let text = std::fs::read_to_string(&path).unwrap();
    let script = InputScript::from_ron(&text, &path).unwrap();
    let mut run = Run::new();
    let mut seen = vec![(Lighting::Baked, false)];
    for input in script.inputs() {
        simulate(&mut run.0, [input]);
        let texts = run.report().texts;
        let now = (
            run.0.game().lighting.get(),
            texts.contains(&"Raios".to_owned()),
        );
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    let (baked, traced) = ((Lighting::Baked, false), (Lighting::Traced, true));
    assert_eq!(seen, [baked, traced, baked]);
    assert!(!run.report().paused);
}

#[test]
fn the_game_is_the_same_under_either_light() {
    let play = |lighting| {
        let mut run = Run::new();
        run.change(move |_, stage| *stage.lighting = lighting);
        run.hold(&[Action::Forward, Action::Left], 90);
        run.jump(&[Action::Forward], 60);
        assert_eq!(run.0.game().lighting.get(), lighting);
        run.report()
    };
    assert_eq!(play(Lighting::Baked), play(Lighting::Traced));
}

#[test]
fn steps_are_heard_as_the_player_walks() {
    let mut run = Run::new();
    run.stand(Vec3::new(2.8, 0.01, 2.5), 0.0, 0.0);
    run.wait(30);
    assert_eq!(run.heard("footstep"), 0);
    run.hold(&[Action::Forward], 85);
    assert_eq!(run.heard("footstep"), 2);
    run.wait(20);
    run.press(Action::Jump);
    run.wait(70);
    assert_eq!(run.heard("footstep"), 3);
}

#[test]
fn the_tour_does_what_it_says_and_repeats_byte_by_byte() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/tour.ron");
    let text = std::fs::read_to_string(&path).unwrap();
    let script = InputScript::from_ron(&text, &path).unwrap();
    assert!(script.inputs().count() < 40 * SECOND as usize);
    let play = || {
        let mut run = Run(GameApp::open("Test", &whole(), Probe::default()).unwrap());
        let mut happened: Vec<&str> = Vec::new();
        let mut texts: Vec<String> = Vec::new();
        let start = run.place("crate-4");
        for input in script.inputs() {
            simulate(&mut run.0, [input]);
            assert_all_inside(&run, "on the tour");
            let report = run.report();
            let feet = run.feet();
            let crate_4 = run.place("crate-4");
            // In this order, each once.
            let next = match happened.len() {
                0 => (run.door() == 90.0).then_some("opened"),
                1 => (feet.x > 4.5).then_some("in the storeroom"),
                2 => (feet.x < 3.0).then_some("back"),
                3 => (run.heard("slam") == 1 && run.door() == 0.0).then_some("closed"),
                4 => (!run.holds() && crate_4.distance(start) > 0.2).then_some("pushed"),
                5 => run.holds().then_some("taken"),
                6 => (!run.holds() && crate_4.y < 0.23 && crate_4.distance(start) > 1.0)
                    .then_some("let go"),
                7 => (feet.y > 0.6).then_some("on the platform"),
                8 => (feet.y < 0.02).then_some("down"),
                9 => (report.animations[0].clip == "wave").then_some("greeted"),
                10 => report.paused.then_some("paused"),
                11 => (run.playing().menu.volume() == 7).then_some("quieter"),
                12 => (!report.paused).then_some("on again"),
                _ => None,
            };
            happened.extend(next);
            if report.texts != texts[texts.len().saturating_sub(report.texts.len())..] {
                texts.extend(report.texts);
            }
        }
        assert_eq!(happened.len(), 13, "stopped after {happened:?}");
        // Each hint a few times, not blinking.
        assert!(texts.len() < 20, "{texts:?}");
        run.assert_never_inside();
        serde_json::to_string(&run.report()).unwrap()
    };
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(play);
        let second = play();
        (first.join().unwrap(), second)
    });
    assert_eq!(first, second);
}
