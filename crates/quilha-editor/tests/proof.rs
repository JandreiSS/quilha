//! The proof room, made from nothing with the mouse and the keyboard only, is the
//! file that the tools of the MCP server make too (`crates/quilha-mcp/tests`).

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;

use common::{Folder, harness, root};
use egui::{Key, Modifiers, PointerButton, Pos2, Rect, vec2};
use quilha_editor::{Harness, Language};
use quilha_engine::glam::Vec2;
use quilha_engine::scene::{ComponentKind, FieldValue, LightStatus};

const SIZE: (u32, u32) = (1600, 1000);
const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;
const SCENE: &str = "scenes/proof-room.ron";

const WALL: [f32; 3] = [0.62, 0.55, 0.44];
const WOOD: [f32; 3] = [0.3, 0.16, 0.07];
const CRATE: [f32; 3] = [0.42, 0.27, 0.13];

/// Someone who uses the editor. Nothing here changes the scene but clicks, keys
/// and drags.
struct Person(Harness);

impl Person {
    fn told(&self) -> String {
        self.0.editor().told().join("\n")
    }

    fn selection(&self) -> &str {
        self.0.editor().selection().unwrap_or_default()
    }

    /// As shown now, dropped or not.
    fn seen(&self, kind: ComponentKind, field: &str) -> FieldValue {
        let editor = self.0.editor();
        let component = editor.component(self.selection(), kind);
        component.unwrap().field(field).unwrap()
    }

    fn vec3(&self, field: &str) -> [f32; 3] {
        match self.seen(ComponentKind::Transform, field) {
            FieldValue::Vec3(value) => value,
            other => panic!("{other:?}"),
        }
    }

    fn click(&mut self, mark: &str) {
        self.0.click(mark).unwrap();
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.0.press(key, modifiers).unwrap();
    }

    fn select(&mut self, id: &str) {
        self.click(&format!("hierarchy/{id}"));
        assert_eq!(self.selection(), id);
    }

    /// With the button at the top of the tree.
    fn create(&mut self, template: &str, name: &str, parent: Option<&str>) {
        self.click("hierarchy/create");
        self.click(&format!("create/{template}"));
        self.0.write(name).unwrap();
        if let Some(parent) = parent {
            self.click("create/parent");
            self.click(&format!("create/parent/{parent}"));
        }
        self.created(name);
    }

    /// With the menu of the parent, which it already has then.
    fn create_below(&mut self, parent: &str, template: &str, name: &str) {
        self.0.right_click(&format!("hierarchy/{parent}")).unwrap();
        self.click("menu/create");
        self.click(&format!("create/{template}"));
        self.0.write(name).unwrap();
        self.created(name);
    }

    fn created(&mut self, name: &str) {
        self.press(Key::Enter, NONE);
        let record = self.0.editor().document().entity(self.selection());
        let made = record.map(|record| record.name.as_str());
        assert_eq!(made, Some(name), "{}", self.told());
    }

    fn add(&mut self, component: &str) {
        self.click("inspector/add");
        self.click(&format!("inspector/add/{component}"));
    }

    /// Types in the first field and goes to the next ones with Tab.
    fn fill(&mut self, first: &str, values: &[f32]) {
        self.click(&format!("inspector/{first}"));
        for (index, value) in values.iter().enumerate() {
            if index > 0 {
                self.press(Key::Tab, NONE);
            }
            self.0.write(&value.to_string()).unwrap();
        }
        self.press(Key::Enter, NONE);
    }

    fn position(&mut self, value: [f32; 3]) {
        self.fill("Transform/position/x", &value);
    }

    fn scale(&mut self, value: [f32; 3]) {
        self.fill("Transform/scale/x", &value);
    }

    fn material(&mut self, color: [f32; 3], roughness: f32) {
        self.add("Material");
        let [r, g, b] = color;
        self.fill("Material/color/r", &[r, g, b, roughness]);
    }

    /// Pulls a handle little by little, the way `to` tells from the center and the
    /// handle, until the numbers are the ones wanted, and lets go there.
    fn pull(
        &mut self,
        handle: &str,
        to: impl Fn(Pos2, Pos2) -> egui::Vec2,
        done: impl Fn(&Self) -> bool,
    ) {
        let view = self.0.find("viewport").unwrap();
        let at = self.0.find(&format!("viewport/handle/{handle}")).unwrap();
        let mut at = at.center();
        let step = to(self.center(view), at).normalized() * 2.0;
        self.0.frame(vec![egui::Event::PointerMoved(at)]).unwrap();
        self.0.button(at, PointerButton::Primary, true).unwrap();
        while !done(self) {
            self.0.slide(at, at + step, 1).unwrap();
            at += step;
            assert!(view.contains(at), "{handle}: {:?}", self.0.editor().draft());
        }
        self.0.button(at, PointerButton::Primary, false).unwrap();
        self.0.frame(Vec::new()).unwrap();
        assert!(self.0.editor().draft().is_none());
        assert!(done(self), "{handle}: {}", self.told());
    }

    /// With the arrows, by what one sees, in steps of 1 and of 10 cm.
    fn keys_to(&mut self, end: [f32; 3]) {
        for step in [0.1, 0.01] {
            let keys = if step == 0.1 { Modifiers::SHIFT } else { NONE };
            for key in [
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::ArrowUp,
                Key::ArrowDown,
            ] {
                let away = |person: &Self| {
                    let now = person.vec3("position");
                    now.iter().zip(end).map(|(a, b)| (a - b).abs()).sum::<f32>()
                };
                loop {
                    let before = away(self);
                    if before < step - 1e-4 {
                        break;
                    }
                    self.press(key, keys);
                    if away(self) > before {
                        // The other way, then.
                        let back = match key {
                            Key::ArrowLeft => Key::ArrowRight,
                            Key::ArrowRight => Key::ArrowLeft,
                            Key::ArrowUp => Key::ArrowDown,
                            _ => Key::ArrowUp,
                        };
                        self.press(back, keys);
                        break;
                    }
                }
            }
        }
        for _ in 0..60 {
            self.0.frame(Vec::new()).unwrap();
        }
        assert_eq!(self.vec3("position"), end);
        assert!(self.0.editor().draft().is_none());
    }

    /// Of the selection, on the screen.
    fn center(&self, view: Rect) -> Pos2 {
        let editor = self.0.editor();
        let place = editor.preview().matrix(self.selection()).unwrap();
        let place = place.w_axis.truncate();
        let size = Vec2::new(view.width(), view.height());
        let at = editor.view.project(place, size).unwrap();
        view.min + vec2(at.x, at.y)
    }

    fn outdoors(&mut self) {
        self.create("sun", "Sun", None);
        self.fill("Sun/direction/x", &[0.8, -0.6, 0.25]);
        self.fill("Sun/color/r", &[14.0, 12.0, 9.0, 30.0]);
        self.create("sky", "Sky", None);
        self.fill("Sky/zenith/r", &[0.3, 0.55, 1.1]);
        self.fill("Sky/horizon/r", &[1.1, 1.3, 1.5]);
        self.fill("Sky/ground/r", &[0.3, 0.28, 0.22]);

        self.create("plane", "Ground", None);
        self.position([0.0, -0.1, 0.0]);
        self.scale([60.0, 1.0, 60.0]);
        self.material([0.12, 0.17, 0.06], 1.0);
        self.add("BoxCollider");
        self.fill("BoxCollider/size/x", &[1.0, 0.1, 1.0]);
        self.fill("BoxCollider/offset/x", &[0.0, -0.05, 0.0]);
    }

    fn wall(&mut self, name: &str, position: [f32; 3], scale: [f32; 3]) {
        self.create("cube", name, Some("room"));
        self.position(position);
        self.scale(scale);
        self.material(WALL, 0.9);
        self.add("BoxCollider");
    }

    fn room(&mut self) {
        self.create("empty", "Room", None);
        self.position([0.0; 3]);
        self.create_below("room", "cube", "Floor");
        self.position([0.0, -0.25, 0.0]);
        self.scale([6.4, 0.5, 5.4]);
        self.material([0.32, 0.2, 0.11], 0.5);
        self.add("BoxCollider");
        self.create_below("room", "cube", "Rug");
        self.position([-0.75, 0.01, -0.5]);
        self.scale([2.8, 0.02, 2.0]);
        self.material([0.32, 0.05, 0.04], 1.0);

        self.wall("North wall", [0.0, 1.5, -2.6], [6.4, 3.0, 0.2]);
        self.wall("East wall", [3.1, 1.5, 0.0], [0.2, 3.0, 5.0]);
        let left = "South wall left of the door";
        self.wall(left, [-1.1, 1.5, 2.6], [4.2, 3.0, 0.2]);
        let right = "South wall right of the door";
        self.wall(right, [2.6, 1.5, 2.6], [1.2, 3.0, 0.2]);
        let above = "South wall above the door";
        self.wall(above, [1.5, 2.6, 2.6], [1.0, 0.8, 0.2]);
        let below = "West wall below the window";
        self.wall(below, [-3.1, 0.5, 0.0], [0.2, 1.0, 5.0]);
        let above = "West wall above the window";
        self.wall(above, [-3.1, 2.6, 0.0], [0.2, 0.8, 5.0]);

        // The other side of the window is a copy, moved by its handle.
        let beside = "West wall beside the window";
        self.wall(beside, [-3.1, 1.6, -1.75], [0.2, 1.2, 1.5]);
        self.press(Key::D, CTRL);
        let copy = "west-wall-beside-the-window-2";
        assert_eq!(self.selection(), copy);
        // With the whole room in sight, to see where it goes.
        self.select("room");
        self.press(Key::F, NONE);
        self.select(copy);
        self.pull(
            "z",
            |center, handle| handle - center,
            |person| person.vec3("position")[2] > 1.0,
        );
        // Close to it, and then exactly there, from where it was.
        self.0.type_into("viewport/value", "3,5").unwrap();
        assert_eq!(self.vec3("position"), [-3.1, 1.6, 1.75]);

        self.create("cube", "Window sill", Some("room"));
        self.position([-3.0, 1.0, 0.0]);
        self.scale([0.5, 0.1, 2.2]);
        self.material(WOOD, 0.55);
        self.create("cube", "Ceiling", Some("room"));
        self.position([0.0, 3.1, 0.0]);
        self.scale([6.4, 0.2, 5.4]);
        self.material([0.7, 0.68, 0.62], 0.95);
        self.create("empty", "Light volume", Some("room"));
        self.position([0.0, 1.5, 0.0]);
        self.scale([6.0, 3.0, 5.0]);
        self.add("LightVolume");
    }

    fn table(&mut self) {
        self.create("empty", "Table", None);
        self.position([-0.75, 0.0, -0.75]);
        self.create_below("table", "cube", "Table top");
        self.position([0.0, 0.75, 0.0]);
        self.scale([1.8, 0.1, 0.9]);
        self.material(WOOD, 0.55);
        self.add("BoxCollider");
        self.create_below("table", "cube", "Table leg");
        self.position([-0.8, 0.35, -0.35]);
        self.scale([0.1, 0.7, 0.1]);
        self.material(WOOD, 0.55);
        self.add("BoxCollider");
        // A copy comes right after what it is a copy of.
        for (id, [x, z]) in [
            ("table-leg-2", [0.8, -0.35]),
            ("table-leg-3", [-0.8, 0.35]),
            ("table-leg-4", [0.8, 0.35]),
        ] {
            self.select("table-leg");
            self.press(Key::D, CTRL);
            assert_eq!(self.selection(), id);
            self.position([x, 0.35, z]);
        }
    }

    /// Tried where it is not wanted, taken back, and made with its own name: the id
    /// comes from the name that it is created with.
    fn boat(&mut self) {
        let before = self.0.editor().document().to_ron().unwrap();
        let from = self.0.find("assets/assets/boat.glb").unwrap().center();
        let to = self.0.find("viewport").unwrap().center();
        self.0.drag(from, to, 8).unwrap();
        assert_eq!(self.selection(), "boat", "{}", self.told());
        self.press(Key::Delete, NONE);
        self.press(Key::Z, CTRL);
        assert!(self.0.editor().document().entity("boat").is_some());
        self.press(Key::Z, CTRL);
        assert_eq!(self.0.editor().document().to_ron().unwrap(), before);

        self.create("empty", "Toy boat", None);
        self.position([-1.0, 0.8, -0.75]);
        self.fill("Transform/rotation/y", &[75.0]);
        self.scale([0.2; 3]);
        self.add("Model");
        self.click("inspector/add/model/assets/boat.glb");
        self.0
            .drag_to("hierarchy/toy-boat", "hierarchy/table")
            .unwrap();
        let boat = self.0.editor().document().entity("toy-boat").unwrap();
        assert_eq!(boat.parent.as_deref(), Some("table"), "{}", self.told());
    }

    fn lamp(&mut self) {
        self.create("empty", "Lamp", None);
        self.position([-0.25, 2.25, -0.75]);
        self.create_below("lamp", "cube", "Lamp cord");
        self.position([0.0, 0.4, 0.0]);
        self.scale([0.02, 0.7, 0.02]);
        self.material([0.02; 3], 0.6);
        self.create_below("lamp", "sphere", "Lamp bulb");
        self.scale([0.2; 3]);
        self.material([0.9; 3], 0.3);
        self.fill("Material/emissive/r", &[9.0, 6.2, 3.6]);
        self.create_below("lamp", "point-light", "Lamp light");
        self.fill("Transform/position/y", &[-0.15]);
        self.fill("PointLight/color/r", &[4.0, 2.8, 1.7, 8.0]);
        self.click("inspector/PointLight/shadows");
    }

    fn loose(&mut self, name: &str, mass: f32) {
        self.create("cube", name, None);
        self.material(CRATE, 0.8);
        self.add("BoxCollider");
        self.fill("BoxCollider/mass", &[mass]);
        self.add("Body");
        self.click("inspector/Body/variant");
        self.click("inspector/Body/variant/Dynamic");
    }

    fn crates(&mut self) {
        self.loose("Crate", 15.0);
        // Turned and sized by its handles, in steps.
        self.press(Key::F, NONE);
        self.click("tools/snap");
        self.pull(
            "turn-y",
            |_, _| vec2(1.0, 0.0),
            |person| person.vec3("rotation") == [0.0, 15.0, 0.0],
        );
        self.pull(
            "all",
            |_, _| vec2(-1.0, 1.0),
            |person| person.vec3("scale") == [0.6; 3],
        );
        self.click("tools/snap");
        // And the last centimeters with the keys.
        self.position([1.48, 0.3, -1.4]);
        self.press(Key::PageUp, NONE);
        self.press(Key::PageDown, NONE);
        self.keys_to([1.5, 0.3, -1.5]);

        self.loose("Small crate", 5.0);
        self.position([1.5, 0.8, -1.5]);
        self.fill("Transform/rotation/y", &[45.0]);
        self.scale([0.4; 3]);
    }

    fn player(&mut self) {
        self.create("empty", "Player", None);
        self.position([1.75, 0.0, 1.75]);
        self.fill("Transform/rotation/y", &[45.0]);
        self.add("Walker");
        self.create_below("player", "camera", "Eyes");
        self.position([0.0, 1.65, 0.0]);
        self.fill("Transform/rotation/x", &[-15.0]);
        self.fill("Camera/fov_y", &[65.0]);
        self.fill("Camera/exposure", &[0.5]);
    }

    /// Back to the start of the work and forward again.
    fn regret(&mut self) {
        let before = self.0.editor().document().to_ron().unwrap();
        for _ in 0..12 {
            self.press(Key::Z, CTRL);
        }
        assert_ne!(self.0.editor().document().to_ron().unwrap(), before);
        for _ in 0..11 {
            self.press(Key::Y, CTRL);
        }
        self.click("toolbar/redo");
        assert_eq!(self.0.editor().document().to_ron().unwrap(), before);
    }
}

#[test]
fn a_room_made_by_hand_is_the_reference_byte_by_byte() {
    make(Language::Portuguese);
}

/// The names in it are typed, so the file is the same.
#[test]
fn a_room_made_in_english_is_the_reference_byte_by_byte() {
    make(Language::English);
}

fn make(language: Language) {
    let code = language.code();
    let folder = Folder::new(&format!("proof-{code}"), "assets");
    let Some(mut editor) = harness(&folder.0, None, SIZE) else {
        return;
    };
    editor.editor_mut().language = language;
    let mut person = Person(editor);
    person.click("toolbar/new");
    person.0.write("scenes/proof-room").unwrap();
    person.press(Key::Enter, NONE);

    person.outdoors();
    person.room();
    person.table();
    person.regret();
    person.boat();
    person.lamp();
    person.crates();
    person.player();
    person.press(Key::S, CTRL);
    assert!(!person.0.editor().has_unsaved(), "{}", person.told());

    let made = fs::read_to_string(folder.0.join(SCENE)).unwrap();
    let reference = root().join("demos/model/scenes/proof-room.ron");
    let expected = fs::read_to_string(&reference).unwrap();
    let lines = made.lines().zip(expected.lines()).enumerate();
    let first = lines.into_iter().find(|(_, (a, b))| a != b);
    assert!(first.is_none(), "line, made and expected: {first:?}");
    assert!(made == expected, "it differs from {}", reference.display());

    // What was made bit by bit looks like the file opened at once, with the light
    // of the reference, which has to be of this room too.
    let light = reference.with_extension("light");
    fs::copy(light, folder.0.join(SCENE).with_extension("light")).unwrap();
    let scene = Some("demos/model/scenes/proof-room.ron");
    let mut opened = harness(&root(), scene, SIZE).unwrap();
    opened.settle().unwrap();
    opened.image().unwrap();
    let mut editor = person.0;
    editor.editor_mut().poll_disk();
    editor.editor_mut().view.camera = opened.editor().view.camera;
    editor.leave().unwrap();
    editor.settle().unwrap();
    assert_eq!(editor.editor().light_status(), LightStatus::Current);
    let image = editor.image().unwrap();
    let out = root().join("out");
    fs::create_dir_all(&out).unwrap();
    image
        .save(out.join(format!("editor-proof-made-{code}.png")))
        .unwrap();
    let made = editor.scene_image().unwrap().unwrap();
    let opened = opened.scene_image().unwrap().unwrap();
    assert_eq!(made.dimensions(), opened.dimensions());
    let pairs = made.as_raw().iter().zip(opened.as_raw());
    let worst = pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert_eq!(worst, 0, "the pictures differ");
}
