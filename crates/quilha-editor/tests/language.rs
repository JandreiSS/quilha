//! The interface in each language: it says the same, it is used in the same way
//! and it changes at once.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;
use std::process::Command as Program;

use common::{Folder, harness};
use egui::{Key, Modifiers};
use quilha_editor::{Edit, Harness, Language, Message};
use quilha_engine::scene::{Command, ComponentKind, Document};

const SIZE: (u32, u32) = (1600, 900);
const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;
const EN: Language = Language::English;
const PT: Language = Language::Portuguese;

const LIT: &str = r#"
    (id: "box", name: "Box", components: [Transform(), Shape(Cube), Material()]),
    (id: "beam", name: "Beam", components: [Transform(), SpotLight()]),"#;

fn open(folder: &Folder, language: Language) -> Option<Harness> {
    let file = folder.0.join("a.ron");
    fs::write(&file, format!("(version: 1, entities: [{LIT}])")).unwrap();
    // In the form that the editor writes.
    let text = Document::open(&file).unwrap().to_ron().unwrap();
    fs::write(&file, text).unwrap();
    let mut editor = harness(&folder.0, Some("a.ron"), SIZE)?;
    editor.editor_mut().language = language;
    Some(editor)
}

fn has(editor: &Harness, mark: &str) -> bool {
    editor.bench().marks().get(mark).is_some()
}

#[test]
fn the_same_clicks_do_the_same_in_each_language() {
    let make = |language: Language| {
        let folder = Folder::new(&format!("same-{}", language.code()), "models");
        let mut editor = open(&folder, language)?;
        let mut marks = Vec::new();
        let mut note = |editor: &Harness| {
            let names = editor.bench().marks().names();
            marks.push(names.map(str::to_owned).collect::<Vec<String>>());
        };
        editor.click("hierarchy/beam").unwrap();
        note(&editor);
        editor
            .type_into("inspector/SpotLight/inner_angle", "80")
            .unwrap();
        note(&editor);
        editor.click("inspector/add").unwrap();
        note(&editor);
        editor.click("inspector/add/Body").unwrap();
        editor.press(Key::Escape, NONE).unwrap();
        editor.click("hierarchy/box").unwrap();
        editor.click("inspector/Shape/variant").unwrap();
        note(&editor);
        editor.click("inspector/Shape/variant/Sphere").unwrap();
        editor.click("hierarchy/create").unwrap();
        editor.click("create/point-light").unwrap();
        editor.write("Lamp").unwrap();
        note(&editor);
        editor.press(Key::Enter, NONE).unwrap();
        editor.press(Key::F1, NONE).unwrap();
        note(&editor);
        let editor = editor.editor();
        Some((editor.document().to_ron().unwrap(), marks))
    };
    let (Some(english), Some(portuguese)) = (make(EN), make(PT)) else {
        return;
    };
    assert_eq!(english.0, portuguese.0);
    assert_eq!(english.1, portuguese.1);
    assert!(english.0.contains("Lamp") && english.0.contains("Sphere"));
}

/// Takes a handle, types while it is held and lets it go.
fn pull(editor: &mut Harness, handle: &str, typed: &str) {
    let mark = format!("viewport/handle/{handle}");
    let from = editor.find(&mark).unwrap().center();
    let to = from + egui::vec2(20.0, 9.0);
    let left = egui::PointerButton::Primary;
    editor.frame(vec![egui::Event::PointerMoved(from)]).unwrap();
    editor.button(from, left, true).unwrap();
    editor.slide(from, to, 4).unwrap();
    editor.write(typed).unwrap();
    editor.button(to, left, false).unwrap();
    editor.frame(Vec::new()).unwrap();
}

#[test]
fn handles_and_values_are_the_same_in_each_language() {
    let make = |language: Language| {
        let folder = Folder::new(&format!("values-{}", language.code()), "models");
        let mut editor = open(&folder, language)?;
        editor.click("hierarchy/box").unwrap();
        editor.press(Key::F, NONE).unwrap();
        // The opposite face stays: it grows by 0.5 m to one side.
        pull(&mut editor, "size-x", "1,5");
        let sized = editor.editor().document().to_ron().unwrap();
        assert!(sized.contains("(0.25, 0.0, 0.0)") && sized.contains("(1.5, 1.0, 1.0)"));
        editor.type_into("viewport/value", "2.0").unwrap();
        pull(&mut editor, "turn-y", "-7.5");
        editor.type_into("viewport/value", "-22,5").unwrap();
        editor.press(Key::PageUp, NONE).unwrap();
        assert!(has(&editor, "viewport/value"));
        let marks = editor.bench().marks().names().map(str::to_owned);
        let marks: Vec<String> = marks.collect();
        for _ in 0..60 {
            editor.frame(Vec::new()).unwrap();
        }
        Some((editor.editor().document().to_ron().unwrap(), marks))
    };
    let (Some(english), Some(portuguese)) = (make(EN), make(PT)) else {
        return;
    };
    assert_eq!(english, portuguese);
    for part in ["(0.5, 0.01, 0.0)", "(0.0, -22.5, 0.0)", "(2.0, 1.0, 1.0)"] {
        assert!(english.0.contains(part), "{part}: {}", english.0);
    }
}

#[test]
fn the_name_of_a_new_entity_is_in_the_language() {
    let folder = Folder::new("names", "models");
    let Some(mut editor) = open(&folder, PT) else {
        return;
    };
    let mut create = |language: Language| {
        editor.click("hierarchy/create").unwrap();
        editor.click("create/spot-light").unwrap();
        // Even if it changes now.
        editor.editor_mut().language = language;
        editor.press(Key::Enter, NONE).unwrap();
        let id = editor.editor().selection().unwrap();
        editor.editor().document().entity(id).unwrap().name.clone()
    };
    assert_eq!(create(EN), "Spot light");
    assert_eq!(create(PT), "Refletor");
}

/// The pictures tell: after the change, nothing is left of the other language.
#[test]
fn everything_in_sight_changes_at_once() {
    #[derive(Clone, Copy, Debug)]
    enum Open {
        Notices,
        Conflict,
        Create,
        SaveAs,
        Question,
        Value,
    }
    let show = |what: Open, first: Language, then: Language| {
        let folder = Folder::new("change", "models");
        let mut editor = open(&folder, first)?;
        editor.click("hierarchy/beam").unwrap();
        // It is refused, and told next to its field and in the list.
        editor
            .type_into("inspector/SpotLight/inner_angle", "80")
            .unwrap();
        // What the threads tell.
        editor
            .editor_mut()
            .bake_ended(Err(Message::of(|language| language.name().to_owned())));
        match what {
            Open::Notices => {}
            Open::Conflict => {
                let y = "inspector/Transform/position/y";
                editor.type_into(y, "1").unwrap();
                let text = fs::read_to_string(folder.0.join("a.ron")).unwrap();
                fs::write(folder.0.join("a.ron"), text.replace("Beam", "Ray")).unwrap();
                editor.editor_mut().poll_disk();
                assert!(editor.editor().conflict());
            }
            Open::Value => {
                editor.click("hierarchy/box").unwrap();
                editor.press(Key::F, NONE).unwrap();
                pull(&mut editor, "x", "");
                assert!(has(&editor, "viewport/value"));
            }
            Open::Create => editor.press(Key::A, Modifiers::SHIFT).unwrap(),
            Open::SaveAs => {
                let modifiers = CTRL | Modifiers::SHIFT;
                editor.press(Key::S, modifiers).unwrap();
                editor.press(Key::A, CTRL).unwrap();
                editor.write("../a").unwrap();
            }
            Open::Question => {
                editor
                    .editor_mut()
                    .perform(Edit::Command(Command::RemoveComponent {
                        entity: "box".to_owned(),
                        component: ComponentKind::Material,
                    }));
                editor.editor_mut().perform(Edit::Close { discard: false });
                assert!(editor.editor().question().is_some());
            }
        }
        editor.leave().unwrap();
        editor.settle().unwrap();
        editor.editor_mut().language = then;
        // More than one, for a dialog to find its size again.
        for _ in 0..4 {
            editor.frame(Vec::new()).unwrap();
        }
        editor.settle().unwrap();
        Some(editor.image().unwrap())
    };
    for what in [
        Open::Notices,
        Open::Conflict,
        Open::Create,
        Open::SaveAs,
        Open::Question,
        Open::Value,
    ] {
        let (Some(always), Some(changed)) = (show(what, EN, EN), show(what, PT, EN)) else {
            return;
        };
        let other = show(what, PT, PT).unwrap();
        assert!(always != other, "{what:?} has no text");
        if always != changed {
            // To see where.
            let out = common::root().join("out");
            fs::create_dir_all(&out).unwrap();
            always.save(out.join("editor-language-always.png")).unwrap();
            changed
                .save(out.join("editor-language-changed.png"))
                .unwrap();
            panic!("{what:?} kept something: see out/editor-language-*.png");
        }
    }
}

#[test]
fn the_menu_changes_the_language() {
    let folder = Folder::new("menu", "models");
    let Some(mut editor) = open(&folder, PT) else {
        return;
    };
    for language in [EN, PT] {
        editor.click("toolbar/language").unwrap();
        let choice = format!("toolbar/language/{}", language.code());
        editor.click(&choice).unwrap();
        assert_eq!(editor.editor().language, language);
        assert!(!has(&editor, &choice), "it closes");
    }
    // It is not a change of the scene.
    assert!(!editor.editor().has_unsaved());
}

#[test]
fn a_search_finds_both_names() {
    let folder = Folder::new("search", "models");
    let Some(mut editor) = open(&folder, PT) else {
        return;
    };
    let search = |editor: &mut Harness, field: &str, text: &str| {
        editor.click(field).unwrap();
        editor.press(Key::A, CTRL).unwrap();
        editor.press(Key::Delete, NONE).unwrap();
        editor.write(text).unwrap();
        editor.frame(Vec::new()).unwrap();
    };

    // Entities, by what they are.
    for text in ["refletor", "SpotLight", "beam"] {
        search(&mut editor, "hierarchy/search", text);
        assert!(has(&editor, "hierarchy/beam"), "{text}");
        assert!(!has(&editor, "hierarchy/box"), "{text}");
    }
    // Fields, even of a component that is closed.
    editor.click("hierarchy/beam").unwrap();
    editor.click("inspector/SpotLight").unwrap();
    for text in ["angulo int", "Ângulo Int", "inner_"] {
        search(&mut editor, "inspector/search", text);
        assert!(has(&editor, "inspector/SpotLight/inner_angle"), "{text}");
        assert!(!has(&editor, "inspector/SpotLight/range"), "{text}");
        assert!(!has(&editor, "inspector/Transform"), "{text}");
    }
    search(&mut editor, "inspector/search", "transforma");
    assert!(has(&editor, "inspector/Transform/position/x"));
    assert!(!has(&editor, "inspector/SpotLight"));
    search(&mut editor, "inspector/search", "nada disso");
    assert!(!has(&editor, "inspector/Transform"));
    search(&mut editor, "inspector/search", "");
    assert!(has(&editor, "inspector/Transform"));

    // Components to add. The field has the focus as soon as it opens.
    for text in ["personagem", "walker"] {
        editor.click("inspector/add").unwrap();
        editor.write(text).unwrap();
        editor.frame(Vec::new()).unwrap();
        assert!(has(&editor, "inspector/add/Walker"), "{text}");
        assert!(!has(&editor, "inspector/add/Body"), "{text}");
        editor.press(Key::Escape, NONE).unwrap();
        editor.press(Key::Escape, NONE).unwrap();
        editor.click("hierarchy/beam").unwrap();
        assert!(!has(&editor, "inspector/add/Walker"));
    }
}

/// What a person chose does not change a picture, nor the other way around.
#[test]
fn a_picture_does_not_know_the_preferences() {
    if harness(&common::root(), None, SIZE).is_none() {
        return;
    }
    let folder = Folder::new("preferences", "models");
    let shot = |name: &str, preferences: Option<&str>| {
        let home = folder.0.join(name);
        let file = home.join("Quilha/editor.ron");
        fs::create_dir_all(home.join("Quilha")).unwrap();
        if let Some(text) = preferences {
            fs::write(&file, text).unwrap();
        }
        let picture = home.join("picture.png");
        let done = Program::new(env!("CARGO_BIN_EXE_quilha-editor"))
            .args(["--language", "pt", "--size", "1280x720", "--project"])
            .arg(&folder.0)
            .arg("--shot")
            .arg(&picture)
            .env("APPDATA", &home)
            .env("XDG_CONFIG_HOME", &home)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        let after = fs::read_to_string(&file).ok();
        assert_eq!(after.as_deref(), preferences);
        fs::read(picture).unwrap()
    };
    let none = shot("none", None);
    let some = shot(
        "some",
        Some("(version: 1, language: Some(en), grid: true, panels: (hierarchy: Some(200)))"),
    );
    assert!(none == some);
}

/// The size of a panel is the same in the next window.
#[test]
fn a_panel_keeps_the_size_it_was_given() {
    let folder = Folder::new("panels", "models");
    let Some(mut editor) = open(&folder, PT) else {
        return;
    };
    editor.settle().unwrap();
    assert_eq!(editor.bench().panel_sizes(), Default::default());
    let edge = |editor: &Harness| editor.bench().marks().get("viewport").unwrap().rect;
    let before = edge(&editor);
    // The edge between the hierarchy and the picture.
    let from = before.left_center() + egui::vec2(-1.0, 0.0);
    editor.drag(from, from + egui::vec2(60.0, 0.0), 6).unwrap();
    editor.settle().unwrap();
    let after = edge(&editor);
    assert!((after.left() - before.left() - 60.0).abs() < 4.0);
    let sizes = editor.bench().panel_sizes();
    assert!(sizes.hierarchy.is_some() && sizes.inspector.is_none());

    // As the window does: before its first frame.
    let gpu = quilha_engine::render::Gpu::headless().unwrap();
    let project = quilha_engine::Project::open(&folder.0).unwrap();
    let format = quilha_engine::render::OffscreenTarget::FORMAT;
    let mut new = quilha_editor::Editor::new(project);
    new.perform(Edit::Open {
        path: "a.ron".to_owned(),
        discard: false,
    });
    let mut bench = quilha_editor::Workbench::new(&gpu, format, new);
    bench.set_panel_sizes(sizes);
    let (width, height) = (SIZE.0 as f32, SIZE.1 as f32);
    for _ in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, height),
            )),
            ..Default::default()
        };
        bench.update(&gpu, input).unwrap();
    }
    let again = bench.marks().get("viewport").unwrap().rect;
    assert!(
        (again.left() - after.left()).abs() < 1.0,
        "{again:?} {after:?}"
    );
    assert_eq!(bench.panel_sizes(), sizes);
}
