//! Pictures of the interface, for a person to look at:
//! `cargo test -p quilha-editor --test pictures -- --ignored`

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;
use std::path::Path;

use egui::{Key, Modifiers};
use quilha_editor::{Edit, Harness, Language, SMALLEST};
use quilha_engine::glam::Vec3;
use quilha_engine::scene::{Command, ComponentKind};

const WORKSHOP: &str = "demos/workshop/scenes/workshop.ron";
const ROOM: &str = "demos/model/scenes/proof-room.ron";
const LARGE: (u32, u32) = (2560, 1440);

fn open(language: Language, scene: Option<&str>, size: (u32, u32)) -> Harness {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut editor = Harness::open(&root, scene, size).unwrap();
    editor.editor_mut().language = language;
    editor.settle().unwrap();
    editor
}

fn save(editor: &mut Harness, name: &str) {
    editor.settle().unwrap();
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&out).unwrap();
    let image = editor.image().unwrap();
    let language = editor.editor().language.code();
    let name = format!("editor-{language}-{name}.png");
    image.save(out.join(name)).unwrap();
}

#[test]
#[ignore = "takes a while, and only a person can judge the pictures"]
fn every_part_of_the_interface() {
    for language in Language::ALL {
        photograph(language);
    }
}

fn photograph(language: Language) {
    for (size, name) in [(LARGE, "spot"), ((1280, 720), "small-spot")] {
        let mut editor = open(language, Some(WORKSHOP), size);
        editor.click("hierarchy/lamp-bench-light").unwrap();
        save(&mut editor, name);
    }
    let mut editor = open(language, Some(WORKSHOP), LARGE);
    editor.click("hierarchy/crate-1").unwrap();
    save(&mut editor, "workshop");
    editor.click("tools/colliders").unwrap();
    save(&mut editor, "combo");
    editor.click("tools/colliders/all").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "colliders");
    editor.click("inspector/add").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "add");
    editor.write("col").unwrap();
    save(&mut editor, "add-search");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.press(Key::F1, Modifiers::NONE).unwrap();
    save(&mut editor, "shortcuts");

    let mut editor = open(language, Some(ROOM), LARGE);
    editor.click("hierarchy/floor").unwrap();
    editor.click("inspector/Material/color/swatch").unwrap();
    save(&mut editor, "proof-room");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.click("hierarchy/create").unwrap();
    editor.click("create/point-light").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "create");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    let floor = "floor".to_owned();
    editor.click("inspector/Transform/scale/y").unwrap();
    editor.press(Key::A, Modifiers::COMMAND).unwrap();
    editor.write("-1").unwrap();
    save(&mut editor, "typing-error");
    editor.press(Key::Enter, Modifiers::NONE).unwrap();
    save(&mut editor, "error");
    let editor_ = editor.editor_mut();
    editor_.perform(Edit::Command(Command::RemoveComponent {
        entity: floor,
        component: ComponentKind::Material,
    }));
    editor.press(Key::O, Modifiers::COMMAND).unwrap();
    save(&mut editor, "open");
    editor.write("harbor").unwrap();
    editor.press(Key::Enter, Modifiers::NONE).unwrap();
    save(&mut editor, "unsaved");

    let mut editor = open(language, Some(ROOM), (1280, 720));
    editor.click("hierarchy/floor").unwrap();
    save(&mut editor, "small");
    editor.press(Key::F1, Modifiers::NONE).unwrap();
    save(&mut editor, "small-shortcuts");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.click("toolbar/language").unwrap();
    editor.click("toolbar/language").unwrap();
    editor.click("inspector/add").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "small-add");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.editor_mut().perform(Edit::Play);
    save(&mut editor, "playing");

    let mut editor = open(language, Some(ROOM), SMALLEST);
    editor.click("hierarchy/floor").unwrap();
    editor.click("inspector/name").unwrap();
    editor.press(Key::A, Modifiers::COMMAND).unwrap();
    editor.write(" ").unwrap();
    editor.press(Key::S, Modifiers::COMMAND).unwrap();
    save(&mut editor, "smallest");

    let mut editor = open(language, None, LARGE);
    editor.click("toolbar/new").unwrap();
    editor.write("cenas/nova").unwrap();
    save(&mut editor, "new");
    editor.press(Key::Enter, Modifiers::NONE).unwrap();
    editor.click("tools/grid").unwrap();
    save(&mut editor, "empty");
    let boat = "demos/model/assets/boat.glb".to_owned();
    editor.editor_mut().perform(Edit::PlaceModel {
        model: boat,
        at: Vec3::ZERO,
    });
    editor.click("tools/turn").unwrap();
    save(&mut editor, "boat");
}

#[test]
#[ignore = "only a person can judge the pictures"]
fn a_conflict_and_a_model_that_is_missing() {
    for language in Language::ALL {
        conflict(language);
    }
}

fn conflict(language: Language) {
    let folder = common::Folder::new("pictures", "models");
    let file = folder.0.join("a.ron");
    let scene = |x: f32| {
        format!(
            r#"(version: 1, entities: [(id: "boat", name: "Boat", components: [
            Transform(position: ({x:?}, 0.0, 0.0)), Model(path: "models/late.glb")])])"#
        )
    };
    fs::write(&file, scene(0.0)).unwrap();
    let mut editor = common::harness(&folder.0, Some("a.ron"), (1280, 720)).unwrap();
    editor.editor_mut().language = language;
    editor.click("hierarchy/boat").unwrap();
    let x = "inspector/Transform/position/x";
    editor.type_into(x, "1").unwrap();
    fs::write(&file, scene(2.0)).unwrap();
    editor.editor_mut().poll_disk();
    editor.leave().unwrap();
    save(&mut editor, "conflict");
}
