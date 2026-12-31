//! Pictures of the interface, for a person to look at:
//! `cargo test -p quilha-editor --test pictures -- --ignored`

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;
use std::path::Path;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use quilha_editor::{Edit, Harness, Language, Message, Number, Release, SMALLEST};
use quilha_engine::glam::Vec3;
use quilha_engine::render::RgbaImage;
use quilha_engine::scene::{Command, ComponentKind, MaterialFile, RecipeKind};

const WORKSHOP: &str = "demos/workshop/scenes/workshop.ron";
const ROOM: &str = "demos/model/scenes/proof-room.ron";
const LARGE: (u32, u32) = (2560, 1440);

fn open(language: Language, scene: Option<&str>, size: (u32, u32)) -> Harness {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut editor = Harness::open(&root, scene, size).unwrap();
    editor.editor_mut().language = language;
    editor.dress().unwrap();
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
#[ignore = "only a person can judge the pictures"]
fn the_materials() {
    for language in Language::ALL {
        materials(language);
    }
}

/// The boat and a ball, with a file of each recipe.
fn materials(language: Language) {
    let folder = common::Folder::new("pictures-materials", "models");
    fs::create_dir_all(folder.0.join("materials")).unwrap();
    for kind in RecipeKind::ALL {
        let name = format!("materials/{}.material.ron", kind.name().to_lowercase());
        let material = MaterialFile::from_recipe(kind);
        material.save(&folder.0.join(name), None).unwrap();
    }
    let scene = r#"(version: 1, entities: [
        (id: "camera", name: "Camera", components: [
            Transform(position: (3, 2.2, 5), rotation: (-12, 28, 0)), Camera()]),
        (id: "sun", name: "Sun", components: [Transform(rotation: (-40, 30, 0)), Sun()]),
        (id: "floor", name: "Floor", components: [
            Transform(scale: (12, 1, 12)), Shape(Plane),
            Surface(path: "materials/soil.material.ron")]),
        (id: "ball", name: "Ball", components: [
            Transform(position: (2.2, 0.5, 1)), Shape(Sphere),
            Surface(path: "materials/bark.material.ron")]),
        (id: "boat", name: "Boat", components: [
            Transform(position: (-0.5, 0, 0)), Model(path: "models/boat.glb"),
            Surface(parts: {"hull": "materials/wood.material.ron"})]),
    ])"#;
    fs::write(folder.0.join("a.ron"), scene).unwrap();
    let open = |size| {
        let mut editor = common::harness(&folder.0, Some("a.ron"), size).unwrap();
        editor.editor_mut().language = language;
        editor.dress().unwrap();
        editor.settle().unwrap();
        editor
    };
    let mut editor = open((1920, 1080));
    save(&mut editor, "materials-summary");
    editor.click("summary/material/1/swap").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "materials-swap");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.click("hierarchy/boat").unwrap();
    editor.click("assets/materials").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "materials-parts");
    editor.click("inspector/Surface/parts/hull/edit").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "materials-open");
    editor.click("material/texture").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "materials-kinds");
    editor.click("material/texture/Images").unwrap();
    editor.click("material/on/cube").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "materials-images");
    editor.click("assets/new-material").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "materials-new");
    for (size, name) in [
        ((1280, 720), "materials-small"),
        (SMALLEST, "materials-smallest"),
    ] {
        let mut editor = open(size);
        editor.click("hierarchy/ball").unwrap();
        editor.click("inspector/Surface/path/edit").unwrap();
        editor.leave().unwrap();
        save(&mut editor, name);
    }
}

#[test]
#[ignore = "only a person can judge the pictures"]
fn the_library() {
    let folder = common::Folder::new("pictures-library", "models");
    for name in ["characters", "materials", "scenes"] {
        fs::create_dir_all(folder.0.join(name)).unwrap();
    }
    let write = |name: &str, bytes: &[u8]| fs::write(folder.0.join(name), bytes).unwrap();
    let pack = include_bytes!("data/packs/quaternius-1.clip");
    write("characters/quaternius-1.clip", pack);
    write(
        "characters/person.glb",
        include_bytes!("data/packs/person.glb"),
    );
    let stone = MaterialFile::from_recipe(RecipeKind::Stone);
    let place = folder.0.join("materials/stone.material.ron");
    stone.save(&place, None).unwrap();
    let scene = r#"(version: 1, entities: [
        (id: "camera", name: "Camera", components: [
            Transform(position: (2, 1.6, 4), rotation: (-6, 26, 0)), Camera()]),
        (id: "sun", name: "Sun", components: [Transform(rotation: (-40, 30, 0)), Sun()]),
        (id: "floor", name: "Floor", components: [Transform(scale: (12, 1, 12)), Shape(Plane),
            Surface(path: "../materials/stone.material.ron")]),
        (id: "hero", name: "Hero", components: [Transform(), Walker()]),
        (id: "body", name: "Body", parent: "hero", components: [
            Transform(), Model(path: "../characters/person.glb"),
            Locomotion(idle: "../characters/quaternius-1.clip#Nod",
                walk: "../characters/quaternius-1.clip#Walk_Loop")]),
    ])"#;
    write("scenes/a.ron", scene.as_bytes());
    for language in Language::ALL {
        library(
            language,
            &folder.0,
            "scenes/a.ron",
            "materials/stone.material.ron",
        );
    }
}

/// The animations beside a material that is open.
fn library(language: Language, folder: &Path, scene: &str, material: &str) {
    let mut editor = Harness::open(folder, Some(scene), (1600, 900)).unwrap();
    editor.editor_mut().language = language;
    editor.dress().unwrap();
    editor.settle().unwrap();
    editor.click("bottom/library").unwrap();
    save(&mut editor, "library");
    editor.click("hierarchy/body").unwrap();
    editor.click("library/clip/Walk_Loop").unwrap();
    save(&mut editor, "library-actor");
    let open = Edit::OpenMaterial(material.to_owned());
    editor.editor_mut().perform(open);
    save(&mut editor, "library-material");
    editor.click("bottom/files").unwrap();
    save(&mut editor, "library-files");
}

#[test]
#[ignore = "takes a while, and only a person can judge the pictures"]
fn every_part_of_the_interface() {
    for language in Language::ALL {
        photograph(language);
    }
}

fn photograph(language: Language) {
    for (size, name) in [
        (LARGE, "workshop"),
        ((1920, 1080), "window"),
        ((1280, 720), "small"),
        (SMALLEST, "smallest"),
    ] {
        let mut editor = open(language, Some(WORKSHOP), size);
        editor.click("hierarchy/crate-1").unwrap();
        editor.leave().unwrap();
        save(&mut editor, name);
    }
    menus(language);
    workshop(language);
    room(language);
    beginning(language);
    flat(language);
    updates(language);
}

fn updates(language: Language) {
    let mut editor = open(language, Some(WORKSHOP), (1920, 1080));
    editor.click("menubar/help").unwrap();
    save(&mut editor, "menu-help");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    let notes = Message::new(
        "- Faster shadows.\n- The door of the workshop closes again.".to_owned(),
        "- Sombras mais rápidas.\n- A porta da oficina volta a fechar.".to_owned(),
    );
    let release = Release {
        number: Number::parse("0.2.0").unwrap(),
        notes,
    };
    editor.editor_mut().looked_for_update(Ok(Some(release)));
    editor.leave().unwrap();
    save(&mut editor, "update");
}

/// A small 2D scene, with images of the demo of 2D.
fn level() -> common::Folder {
    let folder = common::Folder::new("pictures-flat", "models");
    let assets = common::root().join("demos/grove/assets");
    fs::create_dir_all(folder.0.join("images")).unwrap();
    for name in [
        "ball",
        "crate-light",
        "crate-heavy",
        "board",
        "lantern",
        "stump",
    ] {
        let file = format!("{name}.png");
        fs::copy(assets.join(&file), folder.0.join("images").join(file)).unwrap();
    }
    let scene = r#"(version: 1, entities: [
        (id: "camera", name: "Camera", components: [
            Transform(position: (0, 2, 0)), Camera2d(height: 8, background: (0.05, 0.08, 0.12))]),
        (id: "floor", name: "Floor", components: [
            Transform(position: (0, -0.5, 0)), BoxCollider2d(width: 14, height: 1)]),
        (id: "crate", name: "Crate", components: [
            Transform(position: (-2, 0.5, 0)), Sprite(image: "images/crate-light.png"),
            Body2d(Dynamic), BoxCollider2d()]),
        (id: "ball", name: "Ball", components: [
            Transform(position: (1.5, 0.5, 0)), Sprite(image: "images/ball.png"),
            Body2d(Dynamic), BallCollider2d()]),
        (id: "plank", name: "Plank", components: [
            Transform(position: (0, 2.5, 0), rotation: (0, 0, 20)),
            Sprite(image: "images/board.png", width: 4, height: 0.5),
            Body2d(Dynamic), BoxCollider2d(width: 4, height: 0.5), Hinge2d()]),
        (id: "walker", name: "Walker", components: [
            Transform(position: (4, 0, 0)), Walker2d()]),
    ])"#;
    fs::write(folder.0.join("level.ron"), scene).unwrap();
    folder
}

fn flat(language: Language) {
    let folder = level();
    let open = |scene: Option<&str>, size| {
        let mut editor = common::harness(&folder.0, scene, size).unwrap();
        editor.editor_mut().language = language;
        editor.dress().unwrap();
        editor.settle().unwrap();
        editor
    };
    for (size, name) in [
        ((1920, 1080), "2d-window"),
        ((1280, 720), "2d-small"),
        (SMALLEST, "2d-smallest"),
    ] {
        let mut editor = open(Some("level.ron"), size);
        editor.click("hierarchy/plank").unwrap();
        editor.leave().unwrap();
        save(&mut editor, name);
    }
    let mut editor = open(Some("level.ron"), (1920, 1080));
    save(&mut editor, "2d-summary");
    editor.click("menubar/create").unwrap();
    editor.click("menubar/create/sprite").unwrap();
    save(&mut editor, "2d-menu-create");
    for _ in 0..2 {
        editor.press(Key::Escape, Modifiers::NONE).unwrap();
    }
    editor.click("menubar/file").unwrap();
    save(&mut editor, "2d-menu-file");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.click("hierarchy/walker").unwrap();
    editor.click("inspector/add").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "2d-add");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.click("hierarchy/ball").unwrap();
    editor.click("assets/images").unwrap();
    editor.click("inspector/Sprite/image/list").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "2d-images");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.press(Key::F1, Modifiers::NONE).unwrap();
    save(&mut editor, "2d-shortcuts");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();

    let mut editor = open(None, (1920, 1080));
    save(&mut editor, "2d-start");
    editor.click("start/new-2d").unwrap();
    save(&mut editor, "2d-new");

    let grove = common::root().join("demos/grove/scenes/grove.ron");
    if grove.exists() {
        let mut editor = self::open(language, Some("demos/grove/scenes/grove.ron"), LARGE);
        save(&mut editor, "2d-grove");
        editor.click("tools/colliders/all").unwrap();
        editor.leave().unwrap();
        save(&mut editor, "2d-grove-colliders");
    }
}

fn menus(language: Language) {
    let mut editor = open(language, Some(WORKSHOP), (1920, 1080));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let recent = [WORKSHOP, ROOM].map(|path| root.join(path).display().to_string());
    editor.set_recent(&recent);
    editor.click("hierarchy/lamp-bench-light").unwrap();
    for (mark, name) in [
        ("toolbar/recent", "menu-file"),
        ("menubar/edit", "menu-edit"),
        ("menubar/create", "menu-create"),
        ("menubar/view/colliders", "menu-view"),
        ("menubar/view/resolution", "menu-resolution"),
        ("tools/snap/meters", "menu-snap"),
        ("inspector/SpotLight/menu", "menu-component"),
    ] {
        editor.click(mark).unwrap();
        save(&mut editor, name);
        for _ in 0..2 {
            editor.press(Key::Escape, Modifiers::NONE).unwrap();
        }
        editor.click("hierarchy/lamp-bench-light").unwrap();
    }
    editor.right_click("hierarchy/lamp-bench-light").unwrap();
    save(&mut editor, "menu-context");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    // A tip, which takes a while to come.
    let at = editor.find("tools/snap").unwrap().center();
    editor.frame(vec![Event::PointerMoved(at)]).unwrap();
    for _ in 0..60 {
        editor.frame(Vec::new()).unwrap();
    }
    save(&mut editor, "tip");
}

fn workshop(language: Language) {
    let mut editor = open(language, Some(WORKSHOP), LARGE);
    save(&mut editor, "summary");
    editor.click("hierarchy/crate-1").unwrap();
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
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.click("assets/lines").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "list");
}

fn room(language: Language) {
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
    editor.click("assets/scenes").unwrap();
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
    editor.press(Key::F1, Modifiers::NONE).unwrap();
    save(&mut editor, "small-shortcuts");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.click("inspector/add").unwrap();
    editor.leave().unwrap();
    save(&mut editor, "small-add");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.editor_mut().perform(Edit::Play);
    save(&mut editor, "playing");
}

fn beginning(language: Language) {
    let mut editor = open(language, None, SMALLEST);
    save(&mut editor, "small-start");
    let mut editor = open(language, None, LARGE);
    save(&mut editor, "start");
    editor.click("menubar/create").unwrap();
    let model = *editor.bench().marks().get("menubar/create/model").unwrap();
    let at = model.rect.center();
    editor.frame(vec![Event::PointerMoved(at)]).unwrap();
    // Until the tip comes.
    for _ in 0..60 {
        editor.frame(Vec::new()).unwrap();
    }
    save(&mut editor, "start-create");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.leave().unwrap();
    editor.editor_mut().perform(Edit::Open {
        path: "cenas/sala.ron".to_owned(),
        discard: false,
    });
    save(&mut editor, "start-error");
    editor.click("toolbar/new").unwrap();
    editor.write("cenas/nova").unwrap();
    save(&mut editor, "new");
    editor.press(Key::Enter, Modifiers::NONE).unwrap();
    editor.leave().unwrap();
    save(&mut editor, "empty");
    let boat = "demos/model/assets/boat.glb".to_owned();
    editor.editor_mut().perform(Edit::PlaceModel {
        model: boat,
        at: Vec3::ZERO,
    });
    editor.click("tools/axes").unwrap();
    editor.click("tools/grid").unwrap();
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
    editor.dress().unwrap();
    editor.click("hierarchy/boat").unwrap();
    let x = "inspector/Transform/position/x";
    editor.type_into(x, "1").unwrap();
    fs::write(&file, scene(2.0)).unwrap();
    editor.editor_mut().poll_disk();
    editor.leave().unwrap();
    save(&mut editor, "conflict");
}

/// The handles from many sides, near and far, and in the hand.
#[test]
#[ignore = "only a person can judge the pictures"]
fn the_handles() {
    let folder = common::Folder::new("handles", "models");
    let scene = r#"(version: 1, entities: [
        (id: "sun", name: "Sun", components: [Sun()]),
        (id: "floor", name: "Floor", components: [Transform(scale: (12.0, 1.0, 12.0)), Shape(Plane),
            Material(color: (0.35, 0.36, 0.38), roughness: 0.9)]),
        (id: "box", name: "Box", components: [Transform(position: (0.0, 0.5, 0.0),
            rotation: (0.0, 25.0, 0.0)), Shape(Cube), Material(color: (0.45, 0.28, 0.12))]),
        (id: "white", name: "White", components: [Transform(position: (2.5, 0.4, -0.5),
            scale: (0.8, 0.8, 0.8)), Shape(Sphere), Material(color: (0.9, 0.9, 0.9))]),
        (id: "tilted", name: "Tilted", components: [Transform(position: (-2.5, 0.8, 0.0),
            rotation: (30.0, 40.0, 20.0), scale: (1.2, 0.4, 0.8)), Shape(Cube),
            Material(color: (0.1, 0.2, 0.45))]),
        (id: "lamp", name: "Lamp", components: [Transform(position: (0.0, 2.2, -1.5)),
            PointLight(color: (3.0, 2.6, 2.0))]),
    ])"#;
    fs::write(folder.0.join("a.ron"), scene).unwrap();
    let mut editor = common::harness(&folder.0, Some("a.ron"), (1600, 900)).unwrap();
    let look = |editor: &mut Harness, from: [f32; 3], to: [f32; 3]| {
        let view = &mut editor.editor_mut().view;
        view.camera.position = Vec3::from_array(from);
        view.camera = view.camera.look_at(Vec3::from_array(to));
        view.jumped();
        editor.leave().unwrap();
        editor.settle().unwrap();
    };
    let crop = |editor: &mut Harness, name: &str| {
        editor.settle().unwrap();
        let area = editor.bench().marks().get("viewport").unwrap().rect;
        let image = editor.image().unwrap();
        let [x, y] = [area.left() as u32, area.top() as u32];
        let (width, height) = (area.width() as u32, area.height() as u32);
        let part = RgbaImage::from_fn(width, height, |i, j| *image.get_pixel(x + i, y + j));
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
        fs::create_dir_all(&out).unwrap();
        part.save(out.join(format!("gizmo-{name}.png"))).unwrap();
    };
    for (entity, name, from, to) in [
        ("box", "box", [3.0, 2.6, 4.2], [0.0, 0.5, 0.0]),
        ("box", "near", [1.0, 1.3, 1.5], [0.0, 0.5, 0.0]),
        ("box", "far", [9.0, 7.0, 14.0], [0.0, 0.5, 0.0]),
        ("box", "front", [0.3, 0.9, 5.0], [0.0, 0.6, 0.0]),
        ("box", "above", [0.2, 6.0, 1.0], [0.0, 0.5, 0.0]),
        ("box", "behind", [-3.0, 1.8, -4.0], [0.0, 0.5, 0.0]),
        ("white", "white", [4.5, 2.0, 3.5], [2.5, 0.4, -0.5]),
        ("tilted", "tilted", [-0.5, 2.6, 4.2], [-2.5, 0.8, 0.0]),
        ("lamp", "lamp", [2.0, 3.0, 2.5], [0.0, 2.0, -1.5]),
    ] {
        editor.click(&format!("hierarchy/{entity}")).unwrap();
        look(&mut editor, from, to);
        crop(&mut editor, name);
        if name == "tilted" {
            editor.press(Key::X, Modifiers::NONE).unwrap();
            crop(&mut editor, "tilted-world");
            editor.press(Key::X, Modifiers::NONE).unwrap();
        }
    }

    editor.click("hierarchy/box").unwrap();
    look(&mut editor, [3.0, 2.6, 4.2], [0.0, 0.5, 0.0]);
    let at = |editor: &mut Harness, handle: &str| -> Pos2 {
        editor
            .find(&format!("viewport/handle/{handle}"))
            .unwrap()
            .center()
    };
    for handle in ["x", "size-y", "turn-y", "xz", "all"] {
        let from = at(&mut editor, handle);
        editor.frame(vec![Event::PointerMoved(from)]).unwrap();
        crop(&mut editor, &format!("over-{handle}"));
    }
    for (handle, by, typed) in [
        ("x", vec2(70.0, 25.0), ""),
        ("xz", vec2(60.0, 40.0), ""),
        ("size-y", vec2(0.0, -60.0), ""),
        ("size-x", vec2(40.0, 10.0), "1,2.5"),
        ("turn-y", vec2(90.0, -10.0), ""),
        ("turn-z", vec2(20.0, 60.0), "4,5,"),
        ("all", vec2(60.0, -40.0), ""),
    ] {
        let from = at(&mut editor, handle);
        editor.frame(vec![Event::PointerMoved(from)]).unwrap();
        editor.button(from, PointerButton::Primary, true).unwrap();
        editor.slide(from, from + by, 6).unwrap();
        editor.write(typed).unwrap();
        crop(&mut editor, &format!("held-{handle}"));
        if handle == "x" {
            editor
                .button(from + by, PointerButton::Primary, false)
                .unwrap();
            editor
                .frame(vec![Event::PointerMoved(pos2(400.0, 400.0))])
                .unwrap();
            crop(&mut editor, "after-x");
            editor.click("viewport/value").unwrap();
            crop(&mut editor, "typing-x");
            editor.press(Key::Escape, Modifiers::NONE).unwrap();
        } else {
            editor.press(Key::Escape, Modifiers::NONE).unwrap();
            editor
                .button(from + by, PointerButton::Primary, false)
                .unwrap();
        }
        editor.leave().unwrap();
    }
    editor.press(Key::ArrowRight, Modifiers::NONE).unwrap();
    editor.press(Key::ArrowUp, Modifiers::SHIFT).unwrap();
    let image = editor.image().unwrap();
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    image.save(out.join("gizmo-keys.png")).unwrap();
}
