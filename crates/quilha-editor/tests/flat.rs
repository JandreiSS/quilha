//! A 2D scene in the editor: the view from the front, the handles that stay in
//! the plane and what can be created, by the names of the controls.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;

use common::{Folder, harness};
use egui::{Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, TouchPhase, vec2};
use quilha_editor::Harness;
use quilha_engine::render::RgbaImage;
use quilha_engine::scene::{ComponentData, ComponentKind, FieldValue};

const SIZE: (u32, u32) = (1600, 900);
const NONE: Modifiers = Modifiers::NONE;
/// Meters that fit vertically in the first view of a camera of 10.
const SEEN: f32 = 13.0;

/// A camera, a sprite 4 meters wide whose left half is transparent, and a box
/// without a picture.
const SCENE: &str = r#"(version: 1, entities: [
    (id: "camera", name: "Camera", components: [Transform(), Camera2d()]),
    (id: "hero", name: "Hero", components: [
        Transform(), Sprite(image: "images/half.png", width: 4, height: 8)]),
    (id: "block", name: "Block", components: [
        Transform(position: (6, 0, 0)), BoxCollider2d(width: 2, height: 2)]),
])"#;

/// Twice as tall as wide.
fn project(name: &str, scene: Option<&str>) -> Folder {
    let folder = Folder::new(name, "models");
    fs::create_dir_all(folder.0.join("images")).unwrap();
    let half = RgbaImage::from_fn(32, 64, |x, _| {
        let alpha = if x < 16 { 0 } else { 255 };
        [200, 120, 40, alpha].into()
    });
    half.save(folder.0.join("images/half.png")).unwrap();
    if let Some(scene) = scene {
        fs::write(folder.0.join("level.ron"), scene).unwrap();
    }
    folder
}

fn open(folder: &Folder) -> Option<Harness> {
    let mut editor = harness(&folder.0, Some("level.ron"), SIZE)?;
    editor.settle().unwrap();
    Some(editor)
}

/// Where a point of the XY plane is, while the view was not moved.
fn screen(editor: &mut Harness, x: f32, y: f32) -> Pos2 {
    let view = editor.find("viewport").unwrap();
    view.center() + vec2(x, -y) * (view.height() / SEEN)
}

fn click(editor: &mut Harness, at: Pos2) {
    editor.click_at(at, PointerButton::Primary, 1).unwrap();
}

fn selected(editor: &Harness) -> Option<&str> {
    editor.editor().selection()
}

fn numbers(editor: &Harness, entity: &str, name: &str) -> [f32; 3] {
    let record = editor.editor().document().entity(entity).unwrap();
    let transform = record.component(ComponentKind::Transform).unwrap();
    match transform.field(name).unwrap() {
        FieldValue::Vec3(value) => value,
        other => panic!("{other:?}"),
    }
}

fn told(editor: &Harness) -> String {
    editor.editor().told().join("\n")
}

fn has(editor: &Harness, entity: &str, kind: ComponentKind) -> bool {
    let record = editor.editor().document().entity(entity).unwrap();
    record.component(kind).is_some()
}

#[test]
fn a_new_2d_scene_starts_with_a_camera_and_is_seen_from_the_front() {
    let folder = project("flat-new", None);
    let Some(mut editor) = harness(&folder.0, None, SIZE) else {
        return;
    };
    editor.settle().unwrap();
    editor.editor_mut().language = quilha_editor::Language::English;
    editor.click("start/new-2d").unwrap();
    editor.type_into("dialog/path", "level").unwrap();
    editor.settle().unwrap();
    let entities = editor.editor().document().entities();
    assert_eq!(entities.len(), 1, "{}", told(&editor));
    assert!(has(&editor, "camera", ComponentKind::Camera2d));
    // Nothing of 3D is offered, and there is no light to bake.
    assert!(editor.find("toolbar/bake").is_err());
    editor.click("menubar/create").unwrap();
    for name in ["empty", "box-2d", "ball-2d", "walker-2d"] {
        editor.find(&format!("menubar/create/{name}")).unwrap();
    }
    for name in ["cube", "sun", "camera", "point-light", "model"] {
        let gone = editor.find(&format!("menubar/create/{name}"));
        assert!(gone.is_err(), "{name}");
    }
    editor.press(Key::Escape, NONE).unwrap();
    editor.press(Key::S, Modifiers::COMMAND).unwrap();
    let saved = fs::read_to_string(folder.0.join("level.ron")).unwrap();
    assert!(saved.contains("Camera2d"), "{saved}");

    // What is created goes to the plane, in the middle of the view.
    editor.click("menubar/create").unwrap();
    editor.click("menubar/create/box-2d").unwrap();
    assert_eq!(numbers(&editor, "box-2d", "position"), [0.0; 3]);
    editor.click("menubar/create").unwrap();
    editor.click("menubar/create/sprite").unwrap();
    editor
        .click("menubar/create/sprite/images/half.png")
        .unwrap();
    let record = editor.editor().document().entity("half").unwrap();
    let Some(ComponentData::Sprite(sprite)) = record.component(ComponentKind::Sprite) else {
        panic!("{}", told(&editor));
    };
    // As tall as the shape of the image asks.
    assert_eq!((sprite.width, sprite.height), (1.0, 2.0));
}

#[test]
fn a_3d_scene_offers_sprites_and_no_2d_physics() {
    let cube = r#"(version: 1, entities: [(id: "box", components: [Shape(Cube)])])"#;
    let folder = project("flat-3d", Some(cube));
    let Some(mut editor) = open(&folder) else {
        return;
    };
    editor.click("menubar/create").unwrap();
    editor.find("menubar/create/sprite").unwrap();
    editor.find("menubar/create/cube").unwrap();
    assert!(editor.find("menubar/create/box-2d").is_err());
    assert!(editor.find("menubar/create/camera-2d").is_err());
}

#[test]
fn the_handles_stay_in_the_plane() {
    let folder = project("flat-handles", Some(SCENE));
    let Some(mut editor) = open(&folder) else {
        return;
    };
    editor.click("hierarchy/hero").unwrap();
    editor.settle().unwrap();
    for name in ["x", "y", "xy", "size-x", "size-y", "turn-z", "all"] {
        editor.find(&format!("viewport/handle/{name}")).unwrap();
    }
    for name in ["z", "xz", "yz", "size-z", "turn-x", "turn-y"] {
        let there = editor.find(&format!("viewport/handle/{name}"));
        assert!(there.is_err(), "{name}");
    }
    let from = editor.find("viewport/handle/xy").unwrap().center();
    editor.drag(from, from + vec2(120.0, -80.0), 8).unwrap();
    let [x, y, z] = numbers(&editor, "hero", "position");
    assert!(x > 1.0 && y > 0.5 && z == 0.0, "{x} {y} {z}");

    // Sized as a whole, the depth stays.
    let from = editor.find("viewport/handle/all").unwrap().center();
    editor.drag(from, from + vec2(60.0, -60.0), 8).unwrap();
    let [x, y, z] = numbers(&editor, "hero", "scale");
    assert!(x > 1.1 && y > 1.1 && z == 1.0, "{x} {y} {z}");

    // The arrows move in X and Y, and Alt turns around Z.
    let before = numbers(&editor, "hero", "position");
    editor.press(Key::ArrowUp, NONE).unwrap();
    editor.press(Key::PageUp, NONE).unwrap();
    editor.press(Key::ArrowLeft, Modifiers::ALT).unwrap();
    editor.press(Key::ArrowUp, Modifiers::ALT).unwrap();
    // The keys become a change after a while.
    for _ in 0..90 {
        editor.frame(Vec::new()).unwrap();
    }
    let after = numbers(&editor, "hero", "position");
    assert!((after[1] - before[1] - 0.01).abs() < 1e-5, "{after:?}");
    assert_eq!((after[0], after[2]), (before[0], 0.0));
    assert_eq!(numbers(&editor, "hero", "rotation"), [0.0, 0.0, 5.0]);
}

#[test]
fn a_click_takes_what_is_seen() {
    let folder = project("flat-pick", Some(SCENE));
    let Some(mut editor) = open(&folder) else {
        return;
    };
    // The sprite, by its opaque half only.
    let opaque = screen(&mut editor, 1.0, -3.0);
    click(&mut editor, opaque);
    assert_eq!(selected(&editor), Some("hero"));
    let clear = screen(&mut editor, -1.0, -3.0);
    click(&mut editor, clear);
    assert_eq!(selected(&editor), None);
    // A collider without a picture.
    let block = screen(&mut editor, 6.5, 0.5);
    click(&mut editor, block);
    assert_eq!(selected(&editor), Some("block"));
}

#[test]
fn the_right_button_drags_the_view_and_the_wheel_zooms_around_the_pointer() {
    let folder = project("flat-view", Some(SCENE));
    let Some(mut editor) = open(&folder) else {
        return;
    };
    let at = screen(&mut editor, 1.0, -3.0);
    let moved = at + vec2(-90.0, 50.0);
    editor.frame(vec![Event::PointerMoved(at)]).unwrap();
    editor.button(at, PointerButton::Secondary, true).unwrap();
    editor.slide(at, moved, 6).unwrap();
    assert!(!editor.is_looking(), "the mouse is not held");
    editor
        .button(moved, PointerButton::Secondary, false)
        .unwrap();
    editor.settle().unwrap();
    // What was under the pointer went with it.
    click(&mut editor, moved);
    assert_eq!(selected(&editor), Some("hero"));
    click(&mut editor, at);
    assert_eq!(selected(&editor), None);

    // Closer, the same point stays under the pointer: the edge of the opaque
    // half, a little to each side of it.
    let edge = screen(&mut editor, 0.0, -3.0) + vec2(-90.0, 50.0);
    editor.frame(vec![Event::PointerMoved(edge)]).unwrap();
    editor
        .frame(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, 300.0),
            phase: TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: NONE,
        }])
        .unwrap();
    editor.settle().unwrap();
    click(&mut editor, edge + vec2(12.0, 0.0));
    assert_eq!(selected(&editor), Some("hero"));
    click(&mut editor, edge - vec2(12.0, 0.0));
    assert_eq!(selected(&editor), None);
    // It did come closer: the 2 meters of the half are over 3 of the first view.
    let view = editor.find("viewport").unwrap();
    let far = edge + vec2(view.height() / SEEN * 3.0, 0.0);
    click(&mut editor, far);
    assert_eq!(selected(&editor), Some("hero"));
    assert!(!editor.editor().has_unsaved());
}

#[test]
fn what_needs_something_else_is_added_with_one_click() {
    let empty = r#"(version: 1, entities: [
        (id: "camera", components: [Transform(), Camera2d()]),
        (id: "thing", name: "Thing", components: [Transform()]),
    ])"#;
    let folder = project("flat-add", Some(empty));
    let Some(mut editor) = open(&folder) else {
        return;
    };
    editor.click("hierarchy/thing").unwrap();
    editor.click("inspector/add").unwrap();
    // Nothing of 3D is told.
    assert!(editor.find("inspector/add/Shape").is_err());
    assert!(editor.find("inspector/add/Model").is_err());
    editor.click("inspector/add/Hinge2d").unwrap();
    for kind in [
        ComponentKind::Hinge2d,
        ComponentKind::Body2d,
        ComponentKind::BoxCollider2d,
    ] {
        assert!(has(&editor, "thing", kind), "{}", told(&editor));
    }
    editor.press(Key::Z, Modifiers::COMMAND).unwrap();
    assert!(!has(&editor, "thing", ComponentKind::BoxCollider2d));
    assert!(!editor.editor().document().can_undo(), "one step");

    editor.click("inspector/add").unwrap();
    editor.click("inspector/add/SpriteAnimation").unwrap();
    editor.click("inspector/add/image/images/half.png").unwrap();
    assert!(has(&editor, "thing", ComponentKind::Sprite));
    assert!(
        has(&editor, "thing", ComponentKind::SpriteAnimation),
        "{}",
        told(&editor)
    );
    // Columns are whole, and a drag goes by them.
    let field = "inspector/Sprite/columns";
    let from = editor.find(field).unwrap().center();
    editor.drag(from, from + vec2(23.0, 0.0), 5).unwrap();
    let record = editor.editor().document().entity("thing").unwrap();
    let sprite = record.component(ComponentKind::Sprite).unwrap();
    assert_eq!(
        sprite.field("columns"),
        Some(FieldValue::Number(3.0)),
        "{}",
        told(&editor)
    );
}

#[test]
fn an_image_of_the_list_of_files_goes_to_the_scene() {
    let folder = project("flat-files", Some(SCENE));
    let Some(mut editor) = open(&folder) else {
        return;
    };
    editor.click("assets/images").unwrap();
    editor.double_click("assets/images/half.png").unwrap();
    assert_eq!(selected(&editor), Some("half"), "{}", told(&editor));
    assert_eq!(numbers(&editor, "half", "position"), [0.0; 3]);

    // Dropped somewhere, it goes there.
    let to = screen(&mut editor, -5.0, 2.0);
    let from = editor.find("assets/images/half.png").unwrap().center();
    editor.drag(from, to, 10).unwrap();
    let [x, y, z] = numbers(&editor, "half-2", "position");
    assert!((x + 5.0).abs() < 0.05 && (y - 2.0).abs() < 0.05, "{x} {y}");
    assert_eq!(z, 0.0);
}

#[test]
fn frames_out_of_the_image_are_told_at_the_field_that_asks_for_them() {
    let scene = r#"(version: 1, entities: [
        (id: "camera", components: [Transform(), Camera2d()]),
        (id: "hero", components: [
            Transform(), Sprite(image: "images/half.png", columns: 2),
            SpriteAnimation(count: 2)]),
    ])"#;
    let folder = project("flat-frames", Some(scene));
    for (kind, field) in [("SpriteAnimation", "count"), ("Sprite", "frame")] {
        // Each in an editor of its own, without what the other was told.
        let Some(mut editor) = open(&folder) else {
            return;
        };
        editor.click("hierarchy/hero").unwrap();
        let mark = format!("inspector/{kind}/{field}");
        editor.type_into(&mark, "7").unwrap();
        editor.settle().unwrap();
        editor.find(&format!("{mark}/error")).unwrap();
        for other in ["SpriteAnimation/count", "Sprite/frame"] {
            let found = editor.find(&format!("inspector/{other}/error"));
            assert_eq!(found.is_ok(), mark.ends_with(other), "{mark}: {other}");
        }
    }
}
