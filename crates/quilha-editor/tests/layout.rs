//! What a person makes of the interface itself: its size, its panels and the
//! first screen. None of it is of the scene.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;
use std::time::Duration;

use common::{Folder, harness};
use egui::{Event, Key, Modifiers, PointerButton, vec2};
use quilha_editor::{Harness, Level};
use quilha_engine::render::RgbaImage;
use quilha_engine::scene::{ComponentKind, Document, FieldValue};

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;

fn open(folder: &Folder, scene: Option<&str>, size: (u32, u32)) -> Option<Harness> {
    let ball = "(id: \"ball\", name: \"Ball\", components: [Transform(position: (3, 0, 0)), \
                Shape(Sphere), Material(roughness: 0.2, metallic: 0.9)])";
    let file = folder.0.join("a.ron");
    fs::write(&file, format!("(version: 1, entities: [{ball}])")).unwrap();
    let text = Document::open(&file).unwrap().to_ron().unwrap();
    fs::write(&file, text).unwrap();
    let mut editor = harness(&folder.0, scene, size)?;
    editor.settle().unwrap();
    Some(editor)
}

fn sees(editor: &Harness, mark: &str) -> bool {
    editor.bench().marks().get(mark).is_some()
}

fn scale(editor: &Harness) -> (Option<u32>, f32) {
    let chosen = editor.bench().panel_sizes().scale;
    (chosen, editor.bench().context().zoom_factor())
}

fn material(editor: &Harness, name: &str) -> FieldValue {
    let ball = editor.editor().document().entity("ball").unwrap();
    let material = ball.component(ComponentKind::Material).unwrap();
    material.field(name).unwrap()
}

#[test]
fn the_interface_gets_larger_and_the_scene_keeps_its_pixels() {
    let folder = Folder::new("scale", "models");
    let Some(mut editor) = open(&folder, Some("a.ron"), (1920, 1080)) else {
        return;
    };
    let picture = |editor: &Harness| editor.scene_image().unwrap().unwrap().dimensions();
    let before = picture(&editor);
    for (key, chosen, zoom) in [
        (Key::Equals, Some(110), 1.1),
        (Key::Plus, Some(125), 1.25),
        (Key::Minus, Some(110), 1.1),
        (Key::Num0, None, 1.0),
        (Key::Minus, Some(90), 0.9),
    ] {
        editor.press(key, CTRL).unwrap();
        assert_eq!(scale(&editor), (chosen, zoom), "{key:?}");
    }
    editor.click("menubar/view/scale/150").unwrap();
    editor.settle().unwrap();
    assert_eq!(scale(&editor), (Some(150), 1.5));
    let after = picture(&editor);
    assert_ne!(after, before, "the panels take more of the window");
    let view = editor.bench().marks().get("viewport").unwrap().rect.size() * 1.5;
    assert!((view.x - after.0 as f32).abs() <= 1.0 && (view.y - after.1 as f32).abs() <= 1.0);
    // The mouse goes where the controls are.
    editor.click("hierarchy/ball").unwrap();
    assert_eq!(editor.editor().selection(), Some("ball"));
    assert_eq!(editor.image().unwrap().dimensions(), (1920, 1080));

    // A smaller window takes what fits, and remembers what was chosen.
    editor.resize((1280, 720));
    for _ in 0..3 {
        editor.frame(Vec::new()).unwrap();
    }
    assert_eq!(scale(&editor), (Some(150), 1.1));
    assert!(editor.click("menubar/view/scale/125").is_err(), "no room");
    editor.press(Key::Escape, NONE).unwrap();
    editor.press(Key::Escape, NONE).unwrap();
    editor.resize((1920, 1080));
    for _ in 0..3 {
        editor.frame(Vec::new()).unwrap();
    }
    assert_eq!(scale(&editor), (Some(150), 1.5));
    assert!(!editor.editor().has_unsaved(), "it is not of the scene");
}

#[test]
fn panels_go_away_and_come_back() {
    let folder = Folder::new("hide", "models");
    let Some(mut editor) = open(&folder, Some("a.ron"), (1600, 900)) else {
        return;
    };
    let view = |editor: &Harness| editor.bench().marks().get("viewport").unwrap().rect;
    let first = view(&editor);
    for (button, menu, inside) in [
        ("hierarchy", "hierarchy", "hierarchy/ball"),
        ("inspector", "inspector", "summary/notices"),
        ("bottom", "files", "assets/search"),
    ] {
        assert!(sees(&editor, inside), "{inside}");
        let button = format!("toolbar/panel/{button}");
        editor.click(&button).unwrap();
        assert!(!sees(&editor, inside), "{inside}");
        let more = view(&editor);
        assert!(more.area() > first.area());
        editor.click(&format!("menubar/view/{menu}")).unwrap();
        editor.frame(Vec::new()).unwrap();
        assert!(sees(&editor, inside), "{inside}");
        assert_eq!(view(&editor), first);
        editor.click(&button).unwrap();
        editor.click(&button).unwrap();
        assert_eq!(view(&editor), first);
    }
    editor.click("toolbar/panel/bottom").unwrap();
    editor.click("status/notices").unwrap();
    assert!(!sees(&editor, "assets/search"), "it opens on the notices");
    let sizes = editor.bench().panel_sizes();
    assert!(!sizes.hide_bottom && !sizes.files_in_lines);
    editor.click("assets/lines").unwrap();
    assert!(editor.bench().panel_sizes().files_in_lines);
}

#[test]
fn panels_fit_the_window_and_grow_back_with_it() {
    let folder = Folder::new("fit", "models");
    let Some(mut editor) = open(&folder, Some("a.ron"), (1600, 900)) else {
        return;
    };
    let view = |editor: &Harness| editor.bench().marks().get("viewport").unwrap().rect;
    let from = view(&editor).left_center() - egui::vec2(1.0, 0.0);
    let to = from + egui::vec2(110.0, 0.0);
    editor.drag(from, to, 6).unwrap();
    editor.settle().unwrap();
    let (large, sizes) = (view(&editor), editor.bench().panel_sizes());
    assert!(sizes.hierarchy.is_some());

    editor.resize((960, 600));
    editor.settle().unwrap();
    let small = view(&editor);
    assert!(small.left() < large.left() - 100.0, "{small:?} {large:?}");
    assert!(small.width() > 300.0 && small.height() > 250.0, "{small:?}");

    editor.resize((1600, 900));
    editor.settle().unwrap();
    assert_eq!(view(&editor), large);
    assert_eq!(editor.bench().panel_sizes(), sizes);
}

/// Nothing is drawn again and again while nobody does anything.
#[test]
fn the_window_sleeps_when_nothing_happens() {
    let folder = Folder::new("rest", "models");
    for scene in [None, Some("a.ron")] {
        let Some(mut editor) = open(&folder, scene, (1280, 720)) else {
            return;
        };
        editor.dress().unwrap();
        let sleeps = |editor: &mut Harness, what: &str| {
            // The pictures of the files come from another thread.
            for _ in 0..400 {
                editor.frame(Vec::new()).unwrap();
                if editor.rest() == Duration::MAX {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let causes = editor.bench().context().repaint_causes();
            panic!("{scene:?}, {what}: {:?} for {causes:?}", editor.rest());
        };
        sleeps(&mut editor, "start");
        editor.click("menubar/view").unwrap();
        sleeps(&mut editor, "menu");
        editor.press(Key::Escape, NONE).unwrap();
        editor.press(Key::F1, NONE).unwrap();
        sleeps(&mut editor, "dialog");
        editor.press(Key::Escape, NONE).unwrap();
        if scene.is_some() {
            editor.click("hierarchy/ball").unwrap();
            sleeps(&mut editor, "selection");
            editor.click("toolbar/panel/bottom").unwrap();
            sleeps(&mut editor, "panel");
        }
    }
}

#[test]
fn a_model_is_placed_from_lines_and_from_tiles() {
    let folder = Folder::new("files", "models");
    let Some(mut editor) = open(&folder, Some("a.ron"), (1600, 900)) else {
        return;
    };
    for (index, form) in ["assets/lines", "assets/tiles"].into_iter().enumerate() {
        editor.click(form).unwrap();
        editor
            .drag_to("assets/models/boat.glb", "viewport")
            .unwrap();
        let count = editor.editor().document().entities().len();
        assert_eq!(count, 2 + index, "{form}");
    }
    editor.click("assets/scenes").unwrap();
    assert!(!sees(&editor, "assets/models/boat.glb") && sees(&editor, "assets/a.ron"));
}

#[test]
fn a_slider_moves_a_number_in_one_step_and_a_component_goes_back_to_default() {
    let folder = Folder::new("slider", "models");
    let Some(mut editor) = open(&folder, Some("a.ron"), (1600, 900)) else {
        return;
    };
    editor.click("hierarchy/ball").unwrap();
    let before = material(&editor, "roughness");
    let line = editor.find("inspector/Material/roughness/slider").unwrap();
    let from = line.left_center() + vec2(line.width() * 0.2, 0.0);
    editor.drag(from, line.right_center(), 6).unwrap();
    assert_eq!(material(&editor, "roughness"), FieldValue::Number(1.0));
    editor.press(Key::Z, CTRL).unwrap();
    assert_eq!(material(&editor, "roughness"), before, "one step");
    assert!(!editor.editor().document().can_undo());

    editor.click("inspector/Material/reset").unwrap();
    let default = ComponentKind::Material.default_data();
    for name in ["roughness", "metallic"] {
        assert_eq!(Some(material(&editor, name)), default.field(name), "{name}");
    }
    editor.press(Key::Z, CTRL).unwrap();
    assert_eq!(material(&editor, "roughness"), before);
}

#[test]
fn the_first_screen_opens_a_scene_or_starts_an_empty_one() {
    let folder = Folder::new("start", "models");
    let recent = [folder.0.join("a.ron").display().to_string()];
    for (mark, entities) in [
        ("start/scene/a.ron", 1),
        ("start/recent/0", 1),
        ("start/empty", 0),
    ] {
        let Some(mut editor) = open(&folder, None, (1600, 900)) else {
            return;
        };
        editor.set_recent(&recent);
        editor.frame(Vec::new()).unwrap();
        assert!(!sees(&editor, "viewport"));
        editor.click(mark).unwrap();
        editor.settle().unwrap();
        assert!(sees(&editor, "viewport") && !sees(&editor, "start/new"));
        let document = editor.editor().document();
        assert_eq!(document.entities().len(), entities, "{mark}");
    }
}

/// The last button of a long inspector can be seen whole, with air below it.
#[test]
fn the_inspector_scrolls_to_its_end() {
    let Some(mut editor) = harness(
        &common::root(),
        Some("demos/model/scenes/proof-room.ron"),
        (1280, 720),
    ) else {
        return;
    };
    editor.settle().unwrap();
    editor.click("hierarchy/floor").unwrap();
    let button = editor.find("inspector/add").unwrap();
    let mark = *editor.bench().marks().get("inspector/add").unwrap();
    assert_eq!(mark.visible, mark.rect);
    let bottom = editor.bench().marks().get("viewport").unwrap().rect;
    assert!(button.bottom() + 16.0 <= bottom.bottom(), "{button:?}");
}

/// Whether there is a card about an error, with a button to close it.
fn told(editor: &Harness) -> bool {
    let notices = editor.editor().notices();
    let error = notices.iter().find(|notice| notice.level == Level::Error);
    let mark = error.map(|error| format!("notices/{}/close", error.id));
    mark.is_some_and(|mark| {
        let mark = editor.bench().marks().get(&mark);
        mark.is_some_and(|mark| mark.visible == mark.rect)
    })
}

#[test]
fn the_first_screen_tells_why_a_scene_did_not_open() {
    let folder = Folder::new("broken", "models");
    fs::write(folder.0.join("broken.ron"), "(version: 1, entities: [").unwrap();
    // From the command line.
    let Some(mut editor) = open(&folder, Some("broken.ron"), (1600, 900)) else {
        return;
    };
    assert!(sees(&editor, "start/new") && told(&editor), "command line");

    let mut other = open(&folder, None, (1600, 900)).unwrap();
    assert!(!told(&other));
    other.click("start/scene/broken.ron").unwrap();
    other.settle().unwrap();
    assert!(sees(&other, "start/new") && told(&other), "card");

    // A recent one that is not there anymore.
    let gone = folder.0.join("gone.ron");
    fs::copy(folder.0.join("a.ron"), &gone).unwrap();
    let mut last = open(&folder, None, (1280, 720)).unwrap();
    last.set_recent(&[gone.display().to_string()]);
    last.frame(Vec::new()).unwrap();
    fs::remove_file(&gone).unwrap();
    last.click("start/recent/0").unwrap();
    last.settle().unwrap();
    assert!(sees(&last, "start/new") && told(&last), "recent");

    // It goes away when it is closed.
    let id = editor.editor().notices()[0].id;
    editor.click(&format!("notices/{id}/close")).unwrap();
    editor.frame(Vec::new()).unwrap();
    assert!(!told(&editor) && sees(&editor, "start/new"));
}

/// A click far down in a long list must not look as if nothing happened.
#[test]
fn an_error_comes_into_sight_on_a_first_screen_that_scrolls() {
    let folder = Folder::new("far", "models");
    for index in 0..12 {
        let scene = folder.0.join(format!("b{index}.ron"));
        fs::write(scene, "(version: 1, entities: [])").unwrap();
    }
    fs::write(folder.0.join("z.ron"), "(version: 1, entities: [").unwrap();
    let Some(mut editor) = open(&folder, None, (960, 600)) else {
        return;
    };
    // Twice: the second error is as much news as the first.
    for _ in 0..2 {
        editor.click("start/scene/z.ron").unwrap();
        editor.settle().unwrap();
        let id = editor.editor().notices().last().unwrap().id;
        let mark = format!("notices/{id}/close");
        let mark = *editor.bench().marks().get(&mark).unwrap();
        assert_eq!(mark.visible, mark.rect);
    }
}

#[test]
fn a_model_waits_for_the_scene_to_have_a_file() {
    let folder = Folder::new("early", "models");
    let Some(mut editor) = open(&folder, None, (1600, 900)) else {
        return;
    };
    let item = |editor: &mut Harness| {
        editor.click("menubar/create").unwrap();
        editor.frame(Vec::new()).unwrap();
        let mark = *editor.bench().marks().get("menubar/create/model").unwrap();
        editor.press(Key::Escape, NONE).unwrap();
        mark.enabled
    };
    assert!(!item(&mut editor), "first screen");
    editor.click("start/empty").unwrap();
    editor.settle().unwrap();
    assert!(!item(&mut editor), "no file");
    let mut editor = open(&folder, Some("a.ron"), (1600, 900)).unwrap();
    assert!(item(&mut editor));
    editor
        .click("menubar/create/model/models/boat.glb")
        .unwrap();
    editor.settle().unwrap();
    assert_eq!(editor.editor().document().entities().len(), 2);
}

#[test]
fn esc_in_the_middle_of_a_slider_takes_the_value_back() {
    let folder = Folder::new("escape", "models");
    let Some(mut editor) = open(&folder, Some("a.ron"), (1600, 900)) else {
        return;
    };
    editor.click("hierarchy/ball").unwrap();
    let before = material(&editor, "roughness");
    let line = editor.find("inspector/Material/roughness/slider").unwrap();
    let from = line.left_center() + vec2(line.width() * 0.2, 0.0);
    // A press that did not move yet, one that did, and one that went on after Esc.
    for (first, then) in [(0, 0), (4, 0), (4, 4)] {
        let to = line.right_center();
        editor.leave().unwrap();
        editor.frame(vec![Event::PointerMoved(from)]).unwrap();
        editor.button(from, PointerButton::Primary, true).unwrap();
        editor.slide(from, to, first).unwrap();
        editor.press(Key::Escape, NONE).unwrap();
        editor.slide(to, line.center(), then).unwrap();
        let at = if then > 0 { line.center() } else { to };
        let at = if first > 0 { at } else { from };
        editor.button(at, PointerButton::Primary, false).unwrap();
        editor.frame(Vec::new()).unwrap();
        let case = format!("{first} and {then}");
        assert_eq!(material(&editor, "roughness"), before, "{case}");
        assert!(editor.editor().draft().is_none(), "{case}");
        assert!(!editor.editor().document().can_undo(), "{case}");
        assert_eq!(editor.editor().selection(), Some("ball"), "{case}");
    }
    // The next one is a drag as any other.
    editor.drag(from, line.right_center(), 6).unwrap();
    assert_eq!(material(&editor, "roughness"), FieldValue::Number(1.0));
}

#[test]
fn saving_works_with_a_menu_or_a_color_open() {
    let folder = Folder::new("popup", "models");
    let Some(mut editor) = open(&folder, Some("a.ron"), (1600, 900)) else {
        return;
    };
    let on_disk = |name: &str| {
        let document = Document::open(folder.0.join("a.ron")).unwrap();
        let ball = document.entity("ball").unwrap();
        let material = ball.component(ComponentKind::Material).unwrap();
        material.field(name).unwrap()
    };
    editor.click("hierarchy/ball").unwrap();
    // A number that is still being typed.
    editor.click("inspector/Material/color/swatch").unwrap();
    editor.click("inspector/Material/color/strength").unwrap();
    editor.press(Key::A, CTRL).unwrap();
    editor.write("0.25").unwrap();
    editor.press(Key::S, CTRL).unwrap();
    editor.settle().unwrap();
    assert!(!editor.editor().has_unsaved());
    let color = on_disk("color");
    assert_eq!(color, material(&editor, "color"));
    let FieldValue::Vec3([red, green, blue]) = color else {
        panic!("{color:?}");
    };
    assert_eq!(red.max(green).max(blue), 0.25);
    assert!(!sees(&editor, "inspector/Material/color/picker"), "closed");
    editor.press(Key::Z, CTRL).unwrap();
    assert!(!editor.editor().document().can_undo(), "one step");

    // With only a menu there, which Esc still closes and nothing else.
    editor.click("menubar/view").unwrap();
    editor.press(Key::Escape, NONE).unwrap();
    assert_eq!(editor.editor().selection(), Some("ball"));
    editor.click("menubar/view").unwrap();
    editor.press(Key::Delete, NONE).unwrap();
    assert!(editor.editor().document().entity("ball").is_some());
    editor.press(Key::S, CTRL).unwrap();
    editor.settle().unwrap();
    assert!(!editor.editor().has_unsaved());
    assert_eq!(on_disk("color"), material(&editor, "color"));
    assert!(!sees(&editor, "menubar/view/colliders"), "closed");
}

/// A scene in the list of files looks as its models do now, also with the editor
/// open all the time.
#[test]
fn the_picture_of_a_scene_follows_its_models() {
    let folder = Folder::new("follow", "models");
    let boat = "(id: \"boat\", name: \"Boat\", components: [Transform(), \
                Model(path: \"models/later.glb\")])";
    let text = format!("(version: 1, entities: [{boat}])");
    fs::write(folder.0.join("b.ron"), text).unwrap();
    let Some(mut editor) = open(&folder, Some("a.ron"), (1600, 900)) else {
        return;
    };
    editor.dress().unwrap();
    editor.click("assets/scenes").unwrap();
    editor.leave().unwrap();
    let picture = |editor: &mut Harness| {
        // Half a minute: long enough to look at every file again, one per frame.
        editor.pace(1.0);
        for _ in 0..30 {
            editor.frame(Vec::new()).unwrap();
        }
        editor.settle().unwrap();
        let area = editor.find("assets/b.ron").unwrap();
        let (at, size) = (area.min, area.size() * vec2(1.0, 0.7));
        let image = editor.image().unwrap();
        RgbaImage::from_fn(size.x as u32, size.y as u32, |x, y| {
            *image.get_pixel(at.x as u32 + x, at.y as u32 + y)
        })
    };
    let without = picture(&mut editor);
    assert!(without == picture(&mut editor), "the same without changes");
    let models = folder.0.join("models");
    fs::copy(models.join("boat.glb"), models.join("later.glb")).unwrap();
    let with = picture(&mut editor);
    assert!(with != without, "the model came");
    fs::remove_file(models.join("later.glb")).unwrap();
    assert!(picture(&mut editor) == without, "the model went away");
}
