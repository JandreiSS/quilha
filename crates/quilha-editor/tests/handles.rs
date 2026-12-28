//! Moving, sizing and turning in the view: with the handles, with numbers and with
//! the keys.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;

use common::{Folder, harness};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2, pos2, vec2};
use quilha_editor::{Edit, Harness};
use quilha_engine::glam::{self, Vec3};
use quilha_engine::render::{OffscreenTarget, RgbaImage};
use quilha_engine::scene::{Command, ComponentData, ComponentKind, Document, Transform};

const SIZE: (u32, u32) = (1600, 900);
const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;

const BOX: &str = r#"(id: "box", name: "Box", components: [Transform(), Shape(Cube)]),
    (id: "ball", name: "Ball", components: [Transform(position: (3, 0, 0)), Shape(Sphere)]),"#;

/// An editor with a scene of its own.
struct Bench {
    editor: Harness,
    folder: Folder,
}

impl Bench {
    fn open(name: &str, entities: &str) -> Option<Self> {
        let folder = Folder::new(name, "models");
        let path = folder.0.join("a.ron");
        fs::write(&path, format!("(version: 1, entities: [{entities}])")).unwrap();
        let text = Document::open(&path).unwrap().to_ron().unwrap();
        fs::write(&path, text).unwrap();
        let editor = harness(&folder.0, Some("a.ron"), SIZE)?;
        Some(Self { editor, folder })
    }

    /// Selects, with the camera where it is told.
    fn select(&mut self, id: &str, from: [f32; 3], to: [f32; 3]) {
        self.editor.click(&format!("hierarchy/{id}")).unwrap();
        self.look(from, to);
    }

    fn look(&mut self, from: [f32; 3], to: [f32; 3]) {
        let view = &mut self.editor.editor_mut().view;
        view.camera.position = Vec3::from_array(from);
        view.camera = view.camera.look_at(Vec3::from_array(to));
        view.jumped();
        self.editor.leave().unwrap();
        self.editor.settle().unwrap();
    }

    fn has(&self, mark: &str) -> bool {
        self.editor.bench().marks().get(mark).is_some()
    }

    fn handle(&mut self, name: &str) -> Pos2 {
        let mark = format!("viewport/handle/{name}");
        self.editor.find(&mark).unwrap().center()
    }

    /// Takes a handle and leaves it in the hand.
    fn take(&mut self, name: &str) -> Pos2 {
        let at = self.handle(name);
        self.editor.frame(vec![Event::PointerMoved(at)]).unwrap();
        self.button(at, true);
        at
    }

    fn button(&mut self, at: Pos2, down: bool) {
        let button = PointerButton::Primary;
        self.editor.button(at, button, down).unwrap();
    }

    fn slide(&mut self, from: Pos2, by: Vec2) -> Pos2 {
        self.editor.slide(from, from + by, 6).unwrap();
        from + by
    }

    /// Ctrl, Shift and Alt from now on.
    fn hold(&mut self, keys: Modifiers) {
        self.editor.hold(keys);
        let event = Event::ModifiersChanged(keys);
        self.editor.frame(vec![event]).unwrap();
    }

    /// From taking a handle to letting it go.
    fn pull(&mut self, name: &str, by: Vec2, keys: Modifiers) {
        let from = self.take(name);
        self.hold(keys);
        let to = self.slide(from, by);
        self.button(to, false);
        self.hold(NONE);
        assert!(self.editor.editor().draft().is_none());
    }

    fn press(&mut self, key: Key, keys: Modifiers) {
        self.editor.press(key, keys).unwrap();
        self.hold(NONE);
    }

    fn wait(&mut self, frames: u32) {
        for _ in 0..frames {
            self.editor.frame(Vec::new()).unwrap();
        }
    }

    /// In the file.
    fn saved(&self, id: &str) -> Transform {
        let record = self.editor.editor().document().entity(id).unwrap();
        match record.component(ComponentKind::Transform) {
            Some(ComponentData::Transform(transform)) => transform.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// In the picture.
    fn shown(&self, id: &str) -> Transform {
        match self.editor.editor().component(id, ComponentKind::Transform) {
            Some(ComponentData::Transform(transform)) => transform.clone(),
            other => panic!("{other:?}"),
        }
    }

    /// From a place inside of the entity to the world.
    fn world(&self, id: &str, point: [f32; 3]) -> Vec3 {
        let matrix = self.editor.editor().preview().matrix(id).unwrap();
        matrix.transform_point3(Vec3::from_array(point))
    }

    /// Takes back everything, and tells how many steps it was.
    fn undo_all(&mut self) -> usize {
        let mut steps = 0;
        while self.editor.editor().document().can_undo() {
            self.press(Key::Z, CTRL);
            steps += 1;
            assert!(steps < 50);
        }
        steps
    }
}

fn near(a: Vec3, b: Vec3, most: f32) -> bool {
    a.distance(b) < most
}

const EYE: [f32; 3] = [3.0, 2.6, 4.2];

#[test]
fn every_handle_changes_only_what_it_is_for_in_one_step() {
    let Some(mut bench) = Bench::open("every", BOX) else {
        return;
    };
    bench.select("box", EYE, [0.0; 3]);
    let start = bench.saved("box");
    let mut seen = 0;
    for name in [
        "x", "y", "z", "xy", "xz", "yz", "size-x", "size-y", "size-z", "turn-x", "turn-y",
        "turn-z", "all",
    ] {
        if !bench.has(&format!("viewport/handle/{name}")) {
            continue;
        }
        seen += 1;
        bench.pull(name, vec2(31.0, -23.0), NONE);
        let now = bench.saved("box");
        let moved = now.position != start.position;
        let turned = now.rotation != start.rotation;
        let sized = now.scale != start.scale;
        let expected = match name {
            _ if name.starts_with("size") => (true, false, true),
            _ if name.starts_with("turn") => (false, true, false),
            "all" => (false, false, true),
            _ => (true, false, false),
        };
        assert_eq!((moved, turned, sized), expected, "{name}: {now:?}");
        assert_eq!(bench.undo_all(), 1, "{name}");
        assert_eq!(bench.saved("box"), start);
    }
    assert!(seen >= 10, "{seen}");
}

#[test]
fn a_press_without_moving_changes_nothing() {
    let Some(mut bench) = Bench::open("press", BOX) else {
        return;
    };
    bench.select("box", EYE, [0.0; 3]);
    bench.editor.editor_mut().options.snapping = true;
    for name in ["x", "size-y", "turn-y", "all"] {
        let at = bench.take(name);
        bench.button(at, false);
        assert!(!bench.editor.editor().document().can_undo(), "{name}");
        // Nor does the click select what is behind.
        assert_eq!(bench.editor.editor().selection(), Some("box"));
        // The first pixel already counts: there is no jump after a few of them.
        if name == "x" {
            bench.editor.editor_mut().options.snapping = false;
            let at = bench.take(name);
            bench.slide(at, vec2(1.0, 0.0));
            let x = bench.shown("box").position[0];
            assert!(x > 0.0 && x < 0.03, "{x}");
            bench.press(Key::Escape, NONE);
            bench.button(at, false);
            bench.editor.editor_mut().options.snapping = true;
        }
    }
}

#[test]
fn shift_alt_and_ctrl_change_what_a_cube_does() {
    let Some(mut bench) = Bench::open("modifiers", BOX) else {
        return;
    };
    bench.select("box", EYE, [0.0; 3]);
    let (low, high) = ([-0.5, 0.0, 0.0], [0.5, 0.0, 0.0]);
    let by = vec2(37.0, 6.0);
    bench.pull("size-x", by, NONE);
    let plain = bench.saved("box");
    assert!(plain.scale[0] > 1.05 && plain.scale[1..] == [1.0, 1.0]);
    assert!(near(bench.world("box", low), Vec3::X * -0.5, 1e-3));
    bench.undo_all();

    bench.pull("size-x", by, SHIFT);
    let even = bench.saved("box");
    assert_eq!(even.scale[0], even.scale[1]);
    assert_eq!(even.scale[0], even.scale[2]);
    assert!(near(bench.world("box", low), Vec3::X * -0.5, 1e-3));
    bench.undo_all();

    bench.pull("size-x", by, ALT);
    let centered = bench.saved("box");
    assert_eq!(centered.position, [0.0; 3]);
    assert!(centered.scale[0] > plain.scale[0] + 0.03);
    bench.undo_all();

    // Ctrl is the other way around of what the box in the bar says.
    bench.pull("size-x", by, CTRL);
    let snapped = bench.saved("box");
    let steps = snapped.scale[0] / 0.1;
    assert!((steps - steps.round()).abs() < 1e-3, "{snapped:?}");
    assert!(near(bench.world("box", low), Vec3::X * -0.5, 1e-3));
    let right = bench.world("box", high).x;
    assert!((right - (snapped.scale[0] - 0.5)).abs() < 1e-3);
    bench.undo_all();
    bench.editor.click("tools/snap").unwrap();
    bench.pull("size-x", by, NONE);
    assert_eq!(bench.saved("box"), snapped);
    bench.undo_all();
    bench.pull("size-x", by, CTRL);
    assert_eq!(bench.saved("box"), plain);
}

#[test]
fn the_steps_of_the_snap_are_chosen_in_the_bar() {
    let Some(mut bench) = Bench::open("steps", BOX) else {
        return;
    };
    bench.select("box", EYE, [0.0; 3]);
    let steps = [("0.001", 0.001), ("0.05", 0.05), ("0.25", 0.25), ("1", 1.0)];
    for (name, meters) in steps {
        bench.editor.click("tools/snap/meters").unwrap();
        bench
            .editor
            .click(&format!("tools/snap/meters/{name}"))
            .unwrap();
        assert!(bench.editor.editor().options.snapping);
        bench.pull("x", vec2(110.0, 18.0), NONE);
        let count = bench.saved("box").position[0] / meters;
        assert!(count > 0.5, "{name}: {count}");
        assert!((count - count.round()).abs() < 2e-3, "{name}: {count}");
        bench.undo_all();
    }
    bench.editor.click("tools/snap/degrees").unwrap();
    bench.editor.click("tools/snap/degrees/22.5").unwrap();
    bench.pull("turn-y", vec2(30.0, -12.0), NONE);
    let count = bench.saved("box").rotation[1] / 22.5;
    assert!(count.abs() > 0.5 && count.fract() == 0.0, "{count}");
}

#[test]
fn it_works_below_a_turned_and_scaled_parent() {
    let nested = r#"
        (id: "table", name: "Table", components: [Transform(position: (0.5, 0, 0),
            rotation: (10, 40, -15), scale: (2, 0.5, 1.5))]),
        (id: "box", name: "Box", parent: "table", components: [
            Transform(rotation: (20, 30, 0)), Shape(Cube)]),"#;
    let Some(mut bench) = Bench::open("nested", nested) else {
        return;
    };
    bench.select("box", [-4.0, 2.5, 2.0], [0.5, 0.0, 0.0]);
    let center = |bench: &Bench| bench.world("box", [0.0; 3]);
    let face = |bench: &Bench, x| bench.world("box", [x, 0.0, 0.0]);

    // Along its own axis.
    let before = center(&bench);
    let way = (face(&bench, 0.5) - before).normalize();
    bench.pull("x", vec2(40.0, 10.0), NONE);
    let moved = center(&bench) - before;
    assert!(
        moved.length() > 0.1 && moved.normalize().dot(way).abs() > 0.9999,
        "{moved}"
    );
    bench.undo_all();

    // The opposite face stays, whatever the parent does to it.
    let still = face(&bench, -0.5);
    let far = face(&bench, 0.5);
    bench.pull("size-x", vec2(40.0, 10.0), NONE);
    assert!(near(face(&bench, -0.5), still, 1e-3));
    assert!(!near(face(&bench, 0.5), far, 0.05));
    bench.undo_all();

    // The keys go along the axes of the world.
    bench.look(EYE, [0.5, 0.0, 0.0]);
    bench.press(Key::ArrowRight, SHIFT);
    bench.press(Key::PageUp, SHIFT);
    bench.wait(60);
    let moved = center(&bench) - before;
    assert!(near(moved, Vec3::new(0.1, 0.1, 0.0), 1e-3), "{moved}");
    assert_eq!(bench.undo_all(), 1);

    // And with the axes of the world so do the arrows.
    bench.press(Key::X, NONE);
    bench.pull("y", vec2(3.0, -40.0), NONE);
    let moved = center(&bench) - before;
    assert!(
        moved.y > 0.1 && moved.x.abs() + moved.z.abs() < 2e-3,
        "{moved}"
    );
}

#[test]
fn an_exact_value_is_typed_during_the_drag() {
    let Some(mut bench) = Bench::open("typed", BOX) else {
        return;
    };
    bench.select("box", EYE, [0.0; 3]);
    let by = vec2(25.0, 5.0);
    for (handle, text, check) in [
        ("x", "1,25", [1.25, 0.0, 0.0]),
        ("x", "-0.5", [-0.5, 0.0, 0.0]),
        ("xz", "0.3 -1,2", [0.3, 0.0, -1.2]),
    ] {
        let from = bench.take(handle);
        let to = bench.slide(from, by);
        bench.editor.write(text).unwrap();
        assert_eq!(bench.shown("box").position, check, "{text}");
        // The mouse does not decide anymore.
        let to = bench.slide(to, by);
        assert_eq!(bench.shown("box").position, check, "{text}");
        bench.press(Key::Enter, NONE);
        assert_eq!(bench.saved("box").position, check, "{text}");
        bench.slide(to, by);
        bench.button(to, false);
        assert_eq!(bench.saved("box").position, check, "after Enter");
        assert_eq!(bench.undo_all(), 1);
    }
    let from = bench.take("size-y");
    let to = bench.slide(from, by);
    bench.editor.write("2").unwrap();
    bench.button(to, false);
    let sized = bench.saved("box");
    assert_eq!(
        (sized.scale, sized.position),
        ([1.0, 2.0, 1.0], [0.0, 0.5, 0.0])
    );
    bench.undo_all();
    let from = bench.take("turn-y");
    let to = bench.slide(from, by);
    bench.editor.write("-30").unwrap();
    bench.button(to, false);
    assert_eq!(bench.saved("box").rotation, [0.0, -30.0, 0.0]);
    bench.undo_all();
    let from = bench.take("all");
    let to = bench.slide(from, by);
    bench.editor.write("0,5").unwrap();
    bench.button(to, false);
    assert_eq!(bench.saved("box").scale, [0.5; 3]);
}

#[test]
fn a_wrong_value_does_not_count_and_esc_gives_up() {
    let Some(mut bench) = Bench::open("wrong", BOX) else {
        return;
    };
    bench.select("box", EYE, [0.0; 3]);
    let from = bench.take("x");
    let to = bench.slide(from, vec2(25.0, 5.0));
    bench.editor.write("1,2").unwrap();
    // One separator too many, and it stays with what it had.
    bench.editor.write(",").unwrap();
    assert_eq!(bench.shown("box").position[0], 1.2);
    bench.press(Key::Enter, NONE);
    assert!(
        bench.editor.editor().draft().is_some(),
        "it has to be corrected"
    );
    bench.press(Key::Backspace, NONE);
    bench.press(Key::Backspace, NONE);
    bench.editor.write("5").unwrap();
    assert_eq!(bench.shown("box").position[0], 1.5);
    bench.press(Key::Escape, NONE);
    assert_eq!(bench.shown("box"), Transform::default());
    assert_eq!(bench.editor.editor().selection(), Some("box"));
    bench.slide(to, vec2(30.0, 0.0));
    bench.button(to, false);
    assert!(!bench.editor.editor().document().can_undo());

    // Letters are not shortcuts for as long as a handle is held.
    let to = bench.take("x");
    bench.slide(to, vec2(30.0, 0.0));
    let axes = bench.editor.editor().options.axes;
    bench.press(Key::Delete, NONE);
    assert!(bench.editor.editor().document().entity("box").is_some());
    bench.press(Key::X, NONE);
    assert_eq!(bench.editor.editor().options.axes, axes);
}

#[test]
fn the_value_can_still_be_typed_after_the_drag() {
    let Some(mut bench) = Bench::open("after", BOX) else {
        return;
    };
    bench.select("box", EYE, [0.0; 3]);
    bench.pull("size-x", vec2(30.0, 5.0), NONE);
    bench.editor.type_into("viewport/value", "1,5").unwrap();
    let sized = bench.saved("box");
    assert_eq!((sized.scale[0], sized.position[0]), (1.5, 0.25));
    // From where the drag began, and not from where it ended. And again.
    bench.editor.type_into("viewport/value", "2.0").unwrap();
    let sized = bench.saved("box");
    assert_eq!((sized.scale[0], sized.position[0]), (2.0, 0.5));

    bench.editor.click("viewport/value").unwrap();
    bench.press(Key::A, CTRL);
    bench.editor.write("3").unwrap();
    bench.press(Key::Escape, NONE);
    assert_eq!(bench.saved("box"), sized);
    assert_eq!(bench.editor.editor().selection(), Some("box"));
    assert!(bench.has("viewport/value"));

    bench.editor.click("viewport/value").unwrap();
    bench.press(Key::A, CTRL);
    bench.editor.write("-3").unwrap();
    bench.press(Key::Enter, NONE);
    assert_eq!(bench.saved("box"), sized, "a size is not negative");
    bench.press(Key::Escape, NONE);

    // Anything else ends it.
    bench.press(Key::ArrowRight, NONE);
    bench.wait(60);
    assert!(!bench.has("viewport/value"));
    bench.pull("size-x", vec2(30.0, 5.0), NONE);
    assert!(bench.has("viewport/value"));
    bench.editor.click("hierarchy/ball").unwrap();
    assert!(!bench.has("viewport/value"));
}

#[test]
fn keys_in_a_row_are_one_step() {
    let Some(mut bench) = Bench::open("row", BOX) else {
        return;
    };
    bench.select("box", [0.5, 2.0, 5.0], [0.0; 3]);
    bench.press(Key::ArrowRight, NONE);
    bench.press(Key::ArrowRight, NONE);
    bench.press(Key::ArrowUp, SHIFT);
    bench.press(Key::PageUp, CTRL);
    assert_eq!(bench.shown("box").position, [0.02, 0.001, -0.1]);
    assert!(!bench.editor.editor().document().can_undo());
    assert!(bench.has("viewport/value"));
    bench.wait(60);
    assert_eq!(bench.saved("box").position, [0.02, 0.001, -0.1]);
    assert!(!bench.has("viewport/value"));
    // After the pause it is another one.
    bench.press(Key::ArrowLeft, NONE);
    bench.wait(60);
    assert_eq!(bench.saved("box").position, [0.01, 0.001, -0.1]);
    assert_eq!(bench.undo_all(), 2);

    bench.press(Key::ArrowRight, ALT);
    bench.press(Key::ArrowRight, ALT | SHIFT);
    bench.press(Key::ArrowLeft, ALT | CTRL);
    assert_eq!(bench.shown("box").rotation, [0.0, 49.0, 0.0]);
    bench.wait(60);
    assert_eq!(bench.undo_all(), 1);
    bench.press(Key::ArrowDown, ALT);
    assert_eq!(bench.shown("box").rotation, [5.0, 0.0, 0.0]);
    bench.wait(60);
    bench.undo_all();
    bench.press(Key::PageUp, ALT);
    assert_eq!(bench.shown("box").rotation, [0.0, 0.0, 5.0]);
    bench.wait(60);
    bench.undo_all();

    // To the right on the screen, wherever the camera is.
    bench.look([5.0, 2.0, 0.5], [0.0; 3]);
    bench.press(Key::ArrowRight, NONE);
    assert_eq!(bench.shown("box").position, [0.0, 0.0, -0.01]);
    // Undo in the middle takes the whole of it.
    bench.press(Key::Z, CTRL);
    assert_eq!(bench.saved("box"), Transform::default());
    assert_eq!(bench.shown("box"), Transform::default());
}

#[test]
fn esc_gives_up_on_the_keys() {
    let Some(mut bench) = Bench::open("esc", BOX) else {
        return;
    };
    bench.select("box", EYE, [0.0; 3]);
    bench.press(Key::ArrowRight, NONE);
    bench.editor.key(Key::ArrowRight, NONE, true).unwrap();
    bench.wait(40);
    assert!(bench.shown("box").position[0] > 0.05);
    bench.press(Key::Escape, NONE);
    // Still down, but it has to be pressed again.
    bench.wait(30);
    assert_eq!(bench.shown("box"), Transform::default());
    bench.editor.key(Key::ArrowRight, NONE, false).unwrap();
    bench.wait(60);
    assert!(!bench.editor.editor().document().can_undo());
    assert_eq!(bench.editor.editor().selection(), Some("box"));
}

#[test]
fn a_held_key_is_as_fast_at_any_frame_rate() {
    let Some(mut bench) = Bench::open("pace", BOX) else {
        return;
    };
    bench.select("box", [0.5, 2.0, 5.0], [0.0; 3]);
    let mut moved = Vec::new();
    for frames in [30.0, 60.0, 144.0] {
        bench.editor.pace(frames);
        let down = Event::Key {
            key: Key::ArrowRight,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: NONE,
        };
        bench.editor.frame(vec![down]).unwrap();
        for _ in 1..(frames * 1.5) as u32 {
            // What the system repeats does not count.
            let again = Event::Key {
                key: Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: true,
                modifiers: NONE,
            };
            bench.editor.frame(vec![again]).unwrap();
        }
        bench.editor.key(Key::ArrowRight, NONE, false).unwrap();
        moved.push(bench.shown("box").position[0]);
        bench.press(Key::Escape, NONE);
    }
    // One at once, and 25 per second after 0.3 s.
    let expected = 0.01 * (1.0 + 1.2 * 25.0);
    for (x, frames) in moved.iter().zip([30, 60, 144]) {
        assert!((x - expected).abs() < 0.0151, "{moved:?} at {frames}");
    }
}

#[test]
fn keys_are_for_fields_and_for_flying_first() {
    let Some(mut bench) = Bench::open("fields", BOX) else {
        return;
    };
    bench.select("box", EYE, [0.0; 3]);
    for place in [
        "inspector/name",
        "hierarchy/search",
        "inspector/Transform/position/x",
    ] {
        bench.editor.click(place).unwrap();
        for key in [Key::ArrowRight, Key::ArrowLeft, Key::PageUp] {
            bench.press(key, NONE);
        }
        bench.wait(60);
        assert_eq!(bench.shown("box"), Transform::default(), "{place}");
        bench.press(Key::Escape, NONE);
    }
    bench.editor.click("hierarchy/box").unwrap();
    // In a dialog.
    bench.editor.click("toolbar/shortcuts").unwrap();
    bench.press(Key::ArrowRight, NONE);
    assert_eq!(bench.shown("box"), Transform::default());
    bench.press(Key::Escape, NONE);

    let center = bench.editor.find("viewport").unwrap().center();
    bench
        .editor
        .frame(vec![Event::PointerMoved(center)])
        .unwrap();
    let right = PointerButton::Secondary;
    bench.editor.button(center, right, true).unwrap();
    bench.press(Key::ArrowRight, NONE);
    bench.press(Key::PageUp, NONE);
    bench.editor.button(center, right, false).unwrap();
    bench.wait(60);
    assert_eq!(bench.shown("box"), Transform::default());
    assert!(!bench.editor.editor().document().can_undo());

    // With nothing selected there is nothing to move.
    bench.editor.editor_mut().perform(Edit::Select(None));
    bench.press(Key::ArrowRight, NONE);
    assert!(bench.editor.editor().draft().is_none());
}

#[test]
fn another_selection_or_file_ends_the_drag() {
    let Some(mut bench) = Bench::open("meanwhile", BOX) else {
        return;
    };
    bench.select("box", EYE, [0.0; 3]);
    let from = bench.take("x");
    let to = bench.slide(from, vec2(25.0, 5.0));
    let select = Edit::Select(Some("ball".to_owned()));
    bench.editor.editor_mut().perform(select);
    let end = bench.slide(to, vec2(25.0, 5.0));
    bench.button(end, false);
    let ball = bench.saved("ball");
    assert_eq!(ball.position, [3.0, 0.0, 0.0], "the drag was of the box");
    assert_eq!(bench.editor.editor().selection(), Some("ball"));
    assert!(bench.editor.editor().draft().is_none());
    bench.undo_all();

    // Someone else moves it in the file, with a handle and then with keys in use.
    for (by_keys, x) in [(false, 7.0), (true, 8.0)] {
        bench.select("box", EYE, [0.0; 3]);
        let to = if by_keys {
            bench.press(Key::ArrowRight, NONE);
            from
        } else {
            let from = bench.take("x");
            bench.slide(from, vec2(25.0, 5.0))
        };
        let path = bench.folder.0.join("a.ron");
        let mut other = Document::open(&path).unwrap();
        let component = ComponentData::Transform(Transform {
            position: [x, 0.0, 0.0],
            ..Transform::default()
        });
        let entity = "box".to_owned();
        other
            .apply(Command::SetComponent { entity, component })
            .unwrap();
        let save = Command::Save {
            path: None,
            overwrite: false,
        };
        other.apply(save).unwrap();
        let reload = Edit::Reload { discard: true };
        bench.editor.editor_mut().perform(reload);
        bench.wait(2);
        let end = bench.slide(to, vec2(25.0, 5.0));
        if !by_keys {
            bench.button(end, false);
        }
        bench.wait(60);
        assert_eq!(bench.saved("box").position, [x, 0.0, 0.0]);
        assert!(bench.editor.editor().draft().is_none());
        bench.look(EYE, [0.0; 3]);
    }
}

#[test]
fn lights_have_no_size_and_cameras_do_not_roll() {
    let entities = r#"
        (id: "lamp", name: "Lamp", components: [Transform(), PointLight()]),
        (id: "eyes", name: "Eyes", components: [Transform(position: (0, 0, 0),
            rotation: (80, 0, 0)), Camera()]),
        (id: "player", name: "Player", components: [Transform(), Walker()]),
        (id: "room", name: "Room", components: [Transform(scale: (2, 1, 3)), LightVolume()]),"#;
    let Some(mut bench) = Bench::open("kinds", entities) else {
        return;
    };
    let sizes = ["all", "size-x", "size-y", "size-z"].map(|name| format!("viewport/handle/{name}"));
    for (entity, sized, roll) in [
        ("lamp", false, true),
        ("eyes", false, false),
        ("room", true, true),
    ] {
        bench.select(entity, EYE, [0.0; 3]);
        assert!(bench.has("viewport/handle/x"), "{entity}");
        for size in &sizes {
            assert_eq!(bench.has(size), sized, "{entity}: {size}");
        }
        assert_eq!(bench.has("viewport/handle/turn-z"), roll, "{entity}");
    }
    bench.select("eyes", EYE, [0.0; 3]);
    bench.press(Key::PageUp, ALT);
    assert_eq!(bench.shown("eyes").rotation, [80.0, 0.0, 0.0]);
    for _ in 0..3 {
        bench.press(Key::ArrowDown, ALT);
    }
    assert_eq!(
        bench.shown("eyes").rotation,
        [90.0, 0.0, 0.0],
        "straight up"
    );
    // The way back is not longer than the one there.
    bench.press(Key::ArrowUp, ALT);
    assert_eq!(bench.shown("eyes").rotation, [85.0, 0.0, 0.0]);
    bench.wait(60);
    assert_eq!(bench.saved("eyes").rotation, [85.0, 0.0, 0.0]);

    bench.select("player", EYE, [0.0; 3]);
    assert!(bench.has("viewport/handle/turn-y"));
    assert!(!bench.has("viewport/handle/turn-x"));
    bench.press(Key::ArrowDown, ALT);
    bench.press(Key::ArrowRight, ALT);
    bench.wait(60);
    assert_eq!(bench.saved("player").rotation, [0.0, 5.0, 0.0]);
}

/// How blue or red a picture is around a point, and where, in points.
fn middle(image: &RgbaImage, around: Pos2, half: Vec2, weight: impl Fn([f32; 3]) -> f32) -> Pos2 {
    let (mut sum, mut place) = (0.0, Vec2::ZERO);
    let (low, high) = (around - half, around + half);
    for y in low.y.round() as u32..high.y.round() as u32 {
        for x in low.x.round() as u32..high.x.round() as u32 {
            let [r, g, b, _] = image.get_pixel(x, y).0.map(f32::from);
            let weight = weight([r, g, b]);
            sum += weight;
            place += vec2(x as f32 + 0.5, y as f32 + 0.5) * weight;
        }
    }
    assert!(sum > 100.0, "nothing around {around}");
    (place / sum).to_pos2()
}

/// Black but for a red card that faces the camera.
const CARD: &str = r#"
    (id: "sun", name: "Sun", components: [Sun(color: (0, 0, 0))]),
    (id: "sky", name: "Sky", components: [Sky(zenith: (0, 0, 0), horizon: (0, 0, 0),
        ground: (0, 0, 0))]),
    (id: "card", name: "Card", components: [Transform(scale: (2, 2, 0.01)), Shape(Cube),
        Material(color: (0, 0, 0), emissive: (2, 0, 0))]),"#;

/// What the window would show in this very frame: the edges of the outline at the
/// left and at the bottom, and the middle of the card.
fn edges(bench: &mut Bench, center: Pos2, half: f32) -> ([f32; 2], Pos2) {
    let target = OffscreenTarget::new(bench.editor.gpu(), SIZE.0, SIZE.1).unwrap();
    bench.editor.paint(&target).unwrap();
    let whole = target.read_image(bench.editor.gpu()).unwrap();
    let blue = |[r, _, b]: [f32; 3]| (b - r.max(60.0)).max(0.0);
    let left = middle(&whole, center - vec2(half, 0.0), vec2(8.0, 10.0), blue).x;
    let bottom = middle(&whole, center + vec2(0.0, half), vec2(10.0, 8.0), blue).y;
    let scene = bench.editor.scene_image().unwrap().unwrap();
    let view = bench.editor.find("viewport").unwrap();
    let reach = Vec2::splat(half + 25.0);
    let red = |[r, _, _]: [f32; 3]| if r > 90.0 { 1.0 } else { 0.0 };
    let card = middle(&scene, center - view.min.to_vec2(), reach, red);
    ([left, bottom], card + view.min.to_vec2())
}

#[test]
fn what_is_held_stays_under_the_mouse_in_every_frame() {
    let Some(mut bench) = Bench::open("fluid", CARD) else {
        return;
    };
    bench.select("card", [0.0, 0.0, 9.0], [0.0; 3]);
    let project = |bench: &mut Bench| {
        let view = bench.editor.find("viewport").unwrap();
        let size = glam::Vec2::new(view.width(), view.height());
        let camera = bench.editor.editor().view;
        let on = |point: Vec3| {
            let at = camera.project(point, size).unwrap();
            view.min + vec2(at.x, at.y)
        };
        // Of the front of the card.
        let (center, side) = (on(Vec3::Z * 0.005), on(Vec3::new(1.0, 0.0, 0.005)));
        (center, side.x - center.x)
    };
    let (center, half) = project(&mut bench);
    let from = bench.take("xy");
    let ([left, bottom], card) = edges(&mut bench, center, half);
    let (mut outline, mut picture) = (0.0_f32, 0.0_f32);
    let mut at = from;
    for frame in 0..40 {
        // Slow, fast, back and by parts of a point.
        let turn = frame as f32 * 0.35;
        at += vec2(turn.cos() * 13.3, turn.sin() * 9.7);
        bench.editor.frame(vec![Event::PointerMoved(at)]).unwrap();
        let by = at - from;
        let ([now_left, now_bottom], now_card) = edges(&mut bench, center + by, half);
        let off = vec2(now_left - left, now_bottom - bottom) - by;
        outline = outline.max(off.length());
        picture = picture.max((now_card - card - by).length());
    }
    println!("worst: outline {outline:.2} px, picture {picture:.2} px");
    assert!(outline < 1.0, "the outline was {outline} px away");
    assert!(picture < 1.0, "the picture was {picture} px away");
    bench.button(at, false);
    assert_eq!(bench.undo_all(), 1);
}

/// The corners of the convex shape around some points, in order.
fn hull(mut points: Vec<Pos2>) -> Vec<Pos2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let half = |points: &mut dyn Iterator<Item = Pos2>| {
        let mut side: Vec<Pos2> = Vec::new();
        for point in points {
            while let [.., a, b] = side[..]
                && (b - a).rot90().dot(point - a) >= 0.0
            {
                side.pop();
            }
            side.push(point);
        }
        side.pop();
        side
    };
    let mut around = half(&mut points.iter().copied());
    around.extend(half(&mut points.iter().rev().copied()));
    around
}

/// The middle of the area of a convex shape.
fn centroid(shape: &[Pos2]) -> Pos2 {
    let (mut sum, mut place) = (0.0, Vec2::ZERO);
    for pair in shape[1..].windows(2) {
        let (a, b) = (pair[0] - shape[0], pair[1] - shape[0]);
        let area = a.x * b.y - a.y * b.x;
        sum += area;
        place += (a + b) / 3.0 * area;
    }
    shape[0] + place / sum
}

/// How far the outline and the picture of what this frame shows are from where
/// the corners of the box are now, in pixels.
fn apart(bench: &mut Bench, on: impl Fn(Vec3) -> Pos2) -> (f32, f32) {
    let corners = (0..8).map(|corner| {
        let side = |axis: u32| if corner >> axis & 1 == 1 { 0.5 } else { -0.5 };
        on(bench.world("box", [side(0), side(1), side(2)]))
    });
    let shape = hull(corners.collect());
    let target = OffscreenTarget::new(bench.editor.gpu(), SIZE.0, SIZE.1).unwrap();
    bench.editor.paint(&target).unwrap();
    let whole = target.read_image(bench.editor.gpu()).unwrap();
    let mut off = Vec::new();
    for (index, &a) in shape.iter().enumerate() {
        let b = shape[(index + 1) % shape.len()];
        let across = (b - a).normalized().rot90();
        for part in [0.3, 0.5, 0.7] {
            let (mut sum, mut place) = (0.0, 0.0);
            for step in -16..=16 {
                let by = step as f32 * 0.25;
                let at = a.lerp(b, part) + across * by;
                let [r, _, b, _] = whole.get_pixel(at.x as u32, at.y as u32).0.map(f32::from);
                let blue = (b - r.max(60.0)).max(0.0);
                sum += blue;
                place += blue * by;
            }
            // A handle or a text may be over it there.
            if sum > 200.0 {
                off.push((place / sum).abs());
            }
        }
    }
    assert!(off.len() >= 6, "too little of the outline: {off:?}");
    off.sort_by(f32::total_cmp);
    let outline = off[off.len() / 2];

    let scene = bench.editor.scene_image().unwrap().unwrap();
    let corner = bench.editor.find("viewport").unwrap().min.to_vec2();
    let red = |[r, _, _]: [f32; 3]| if r > 90.0 { 1.0 } else { 0.0 };
    let expected = centroid(&shape);
    let seen = middle(&scene, expected - corner, Vec2::splat(170.0), red) + corner;
    (outline, seen.distance(expected))
}

#[test]
fn every_arrow_square_and_cube_follows_the_mouse_on_a_turned_box() {
    let entities = CARD.replace("card", "box").replace(
        "scale: (2, 2, 0.01)",
        "rotation: (20, 30, -10), scale: (1.2, 0.8, 1)",
    );
    let Some(mut bench) = Bench::open("follow", &entities) else {
        return;
    };
    let mut left = vec![
        "x", "y", "z", "xy", "xz", "yz", "size-x", "size-y", "size-z",
    ];
    for eye in [[3.0, 2.6, 5.0], [-4.0, 3.0, 3.5], [1.0, 5.0, -3.5]] {
        bench.select("box", eye, [0.0; 3]);
        let here = left.clone();
        for name in here {
            if !bench.has(&format!("viewport/handle/{name}")) {
                continue;
            }
            left.retain(|other| *other != name);
            follow(&mut bench, name);
            bench.look(eye, [0.0; 3]);
        }
    }
    assert!(left.is_empty(), "never seen: {left:?}");
}

/// Pulls a handle around, and looks at every frame.
fn follow(bench: &mut Bench, name: &str) {
    let rect = bench.editor.find("viewport").unwrap();
    let size = glam::Vec2::new(rect.width(), rect.height());
    let view = bench.editor.editor().view;
    let on = |point: Vec3| {
        let at = view.project(point, size).unwrap();
        rect.min + vec2(at.x, at.y)
    };
    let center = bench.world("box", [0.0; 3]);
    let own = |axis: usize| {
        let mut side = [0.0; 3];
        side[axis] = 0.5;
        (bench.world("box", side) - center).normalize()
    };
    let axis = |letter: &str| ["x", "y", "z"].iter().position(|name| *name == letter);
    let (along, held) = match (name, name.strip_prefix("size-")) {
        (_, Some(letter)) => (axis(letter), axis(letter)),
        _ => (axis(name), None),
    };
    let normal = match name {
        "yz" => own(0),
        "xz" => own(1),
        _ => own(2),
    };
    let way = along.map(own);
    // Where the mouse is on the arrow, or on the square: worked out here again,
    // and not with what the editor uses.
    let under = |at: Pos2| {
        let at = at - rect.min;
        let ray = view.ray(glam::Vec2::new(at.x, at.y), size);
        let look = ray.direction.normalize();
        match way {
            Some(way) => {
                let across = way.cross(look).cross(look).normalize();
                center + way * ((ray.origin - center).dot(across) / way.dot(across))
            }
            None => ray.origin + look * ((center - ray.origin).dot(normal) / look.dot(normal)),
        }
    };
    // What moves with the mouse, the box or only one of its faces, and what stays.
    let face = |side: f32| {
        let mut point = [0.0; 3];
        if let Some(axis) = held {
            point[axis] = side;
        }
        point
    };
    let from = bench.take(name);
    let moving = bench.world("box", face(0.5));
    let still = bench.world("box", face(-0.5));
    let grabbed = under(from) - moving;
    let out = (from - on(center)).normalized();
    let (mut point, mut outline, mut picture) = (0.0_f32, 0.0_f32, 0.0_f32);
    let mut at = from;
    for frame in 1..=14 {
        let turn = frame as f32 * 0.45;
        at = from + out * (turn.sin() * 28.0) + out.rot90() * (turn.cos() - 1.0) * 5.0;
        bench.editor.frame(vec![Event::PointerMoved(at)]).unwrap();
        let now = bench.world("box", face(0.5)) + grabbed;
        point = point.max(on(now).distance(on(under(at))));
        if held.is_some() {
            let other = bench.world("box", face(-0.5));
            assert!(near(other, still, 1e-3), "{name}: the other face moved");
        }
        let (lines, scene) = apart(bench, on);
        outline = outline.max(lines);
        picture = picture.max(scene);
    }
    println!("{name}: point {point:.2}, outline {outline:.2}, picture {picture:.2} px");
    assert!(point < 1.0, "{name}: the point was {point} px away");
    assert!(outline < 1.0, "{name}: the outline was {outline} px away");
    assert!(picture < 1.0, "{name}: the picture was {picture} px away");
    bench.button(at, false);
    assert_eq!(bench.undo_all(), 1, "{name}");
}

/// The number is changed by the panel, and the outline has to follow it too.
#[test]
fn the_outline_is_never_behind_the_inspector() {
    let Some(mut bench) = Bench::open("inspector", CARD) else {
        return;
    };
    bench.select("card", [0.0, 0.0, 9.0], [0.0; 3]);
    let view = bench.editor.find("viewport").unwrap();
    let mark = "inspector/Transform/position/x";
    let from = bench.editor.find(mark).unwrap().center();
    bench.editor.frame(vec![Event::PointerMoved(from)]).unwrap();
    bench.button(from, true);
    let mut at = from;
    let mut apart = Vec::new();
    let mut last: Option<f32> = None;
    for frame in 0..22 {
        // There and back, and fast enough to tell a frame from the next one.
        at.x += if (6..18).contains(&frame) {
            -20.0
        } else {
            20.0
        };
        bench.editor.frame(vec![Event::PointerMoved(at)]).unwrap();
        let camera = &bench.editor.editor().view;
        let size = glam::Vec2::new(view.width(), view.height());
        let on = |x: f32| {
            let place = bench.world("card", [x, 0.0, 0.5]);
            let at = camera.project(place, size).unwrap();
            view.min + vec2(at.x, at.y)
        };
        let (center, side) = (on(0.0), on(0.5));
        let ([left, _], card) = edges(&mut bench, center, side.x - center.x);
        apart.push(card.x - left);
        if let Some(last) = last.replace(card.x) {
            assert!((card.x - last).abs() > 3.0, "{frame}: {last} {card}");
        }
    }
    let most = apart.iter().copied().fold(f32::MIN, f32::max);
    let least = apart.iter().copied().fold(f32::MAX, f32::min);
    // The window is measured in whole pixels, and the card in halves.
    assert!(most - least < 1.5, "{apart:?}");
    bench.button(at, false);
    assert_eq!(bench.undo_all(), 1);
    bench
        .editor
        .click_at(pos2(at.x, at.y), PointerButton::Primary, 1)
        .unwrap();
}
