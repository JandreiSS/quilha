//! Materials, made and used with the mouse and the keyboard only.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;

use common::Folder;
use egui::{Key, Modifiers, PointerButton};
use quilha_editor::{Edit, Harness, UsedMaterial};
use quilha_engine::render::RgbaImage;
use quilha_engine::scene::{
    ComponentData, ComponentKind, Document, Images, MaterialFile, Recipe, RecipeKind, Surface,
    Texture, check_materials,
};

const SCENE: &str = r#"(version: 1, entities: [
    (id: "camera", components: [Transform(position: (0, 1, 6)), Camera()]),
    (id: "box", components: [Transform(position: (-2, 0.5, 0)), Shape(Cube)]),
    (id: "ball", components: [Transform(position: (2, 0.5, 0)), Shape(Sphere), Material()]),
    (id: "boat", components: [Transform(position: (0, 0, -3)), Model(path: "../models/boat.glb")]),
])"#;

fn open(name: &str) -> Option<(Folder, Harness)> {
    let folder = Folder::new(name, "models");
    fs::create_dir_all(folder.0.join("scenes")).unwrap();
    let file = folder.0.join("scenes/a.ron");
    fs::write(&file, SCENE).unwrap();
    // In the form that the editor writes, without a question about comments.
    let text = Document::open(&file).unwrap().to_ron().unwrap();
    fs::write(&file, text).unwrap();
    let mut editor = common::harness(&folder.0, Some("scenes/a.ron"), (1600, 900))?;
    // Names of files in English, whatever the language of who runs the tests.
    editor.editor_mut().language = quilha_editor::Language::English;
    editor.settle().unwrap();
    Some((folder, editor))
}

fn told(editor: &Harness) -> String {
    editor.editor().told().join("\n")
}

fn write(folder: &Folder, path: &str, material: &MaterialFile) {
    let file = folder.0.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    material.save(&file, None).unwrap();
}

fn read(folder: &Folder, path: &str) -> MaterialFile {
    MaterialFile::open(&folder.0.join(path)).unwrap().0
}

fn surface(editor: &Harness, entity: &str) -> Option<Surface> {
    let record = editor.editor().document().entity(entity).unwrap();
    match record.component(ComponentKind::Surface)? {
        ComponentData::Surface(surface) => Some(surface.clone()),
        other => panic!("{other:?}"),
    }
}

fn undo(editor: &mut Harness) {
    editor.press(Key::Z, Modifiers::COMMAND).unwrap();
}

fn redo(editor: &mut Harness) {
    editor.press(Key::Y, Modifiers::COMMAND).unwrap();
}

#[test]
fn a_material_is_made_changed_used_and_undone() {
    let Some((folder, mut editor)) = open("materials-make") else {
        return;
    };
    let plain = editor.scene_image().unwrap().unwrap();
    editor.click("hierarchy/box").unwrap();
    editor.click("bottom/files").unwrap();
    editor.click("assets/new-material").unwrap();
    editor.click("new-material/Stone").unwrap();
    editor.click("dialog/ok").unwrap();
    editor.settle().unwrap();
    let path = "materials/stone.material.ron";
    let open = editor
        .editor()
        .material()
        .unwrap_or_else(|| panic!("{}", told(&editor)));
    assert_eq!(open.path, path);
    assert_eq!(
        read(&folder, path),
        MaterialFile::from_recipe(RecipeKind::Stone)
    );

    editor.click("material/apply").unwrap();
    editor.settle().unwrap();
    let used = surface(&editor, "box").unwrap();
    assert_eq!(used.path, "../materials/stone.material.ron");
    let stone = editor.scene_image().unwrap().unwrap();
    assert!(stone != plain, "the box did not change");

    // Each settled change goes to the file, and is one step.
    editor
        .type_into("material/MaterialFile/roughness", "0.25")
        .unwrap();
    editor.click("material/another-seed").unwrap();
    editor.click("material/Recipe/pixels").unwrap();
    editor.click("material/Recipe/pixels/128").unwrap();
    let recipe = |material: &MaterialFile| match &material.texture {
        Texture::Recipe(recipe) => recipe.clone(),
        other => panic!("{other:?}"),
    };
    let now = read(&folder, path);
    let start = Recipe::new(RecipeKind::Stone);
    assert_eq!((now.roughness, recipe(&now).pixels), (0.25, 128.0));
    assert_ne!(recipe(&now).seed, start.seed);

    // A drag shows it before it is decided, and Esc takes it back.
    let line = editor.find("material/Recipe/relief/slider").unwrap();
    let from = line.center();
    editor.button(from, PointerButton::Primary, true).unwrap();
    let to = line.right_center();
    editor.frame(vec![egui::Event::PointerMoved(to)]).unwrap();
    editor.frame(Vec::new()).unwrap();
    assert!(editor.editor().material().unwrap().is_draft());
    assert_eq!(read(&folder, path), now, "a draft was written");
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    editor.button(to, PointerButton::Primary, false).unwrap();
    editor.frame(Vec::new()).unwrap();
    let open = editor.editor().material().expect("Esc closed it");
    assert!(!open.is_draft());
    assert_eq!(read(&folder, path), now);

    // Backwards through the material and then through the scene.
    undo(&mut editor);
    undo(&mut editor);
    assert_eq!(recipe(&read(&folder, path)), start);
    redo(&mut editor);
    assert_ne!(recipe(&read(&folder, path)).seed, start.seed);
    undo(&mut editor);
    undo(&mut editor);
    assert_eq!(
        read(&folder, path),
        MaterialFile::from_recipe(RecipeKind::Stone)
    );
    assert!(surface(&editor, "box").is_some());
    undo(&mut editor);
    assert_eq!(surface(&editor, "box"), None, "{}", told(&editor));

    // The next one gets another name, and Esc leaves the panel.
    editor.click("material/duplicate").unwrap();
    editor.settle().unwrap();
    assert!(folder.0.join("materials/stone-2.material.ron").exists());
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    assert!(editor.editor().material().is_none());
    assert_eq!(editor.editor().selection(), Some("box"));
    editor.find("inspector/name").unwrap();
}

/// What the milestone promises: every material of the scene is another one, also
/// those of the parts of a model, without leaving the editor.
#[test]
fn every_material_of_the_scene_is_swapped() {
    let Some((folder, mut editor)) = open("materials-swap") else {
        return;
    };
    for kind in RecipeKind::ALL {
        let mut material = MaterialFile::from_recipe(kind);
        if let Texture::Recipe(recipe) = &mut material.texture {
            recipe.pixels = 128.0;
        }
        let name = kind.name().to_lowercase();
        write(
            &folder,
            &format!("materials/{name}.material.ron"),
            &material,
        );
    }
    editor.settle().unwrap();
    // Until the list of files has them.
    for _ in 0..600 {
        editor.frame(Vec::new()).unwrap();
    }
    editor.settle().unwrap();
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    let before = editor.editor().materials_in_use();
    // The box, the ball, which has the same plain one, and the 9 parts of the boat.
    assert_eq!(before.len(), 10, "{before:?}");
    let names = RecipeKind::ALL.map(|kind| kind.name().to_lowercase());
    let mut steps = 0;
    loop {
        let uses = editor.editor().materials_in_use();
        let is_file = |used: &quilha_editor::Use| matches!(used.material, UsedMaterial::File(_));
        let Some(at) = uses.iter().position(|used| !is_file(used)) else {
            break;
        };
        let name = &names[steps % names.len()];
        let mark = format!("summary/material/{at}/swap");
        editor.click(&mark).unwrap();
        let choice = format!("{mark}/materials/{name}.material.ron");
        editor.click(&choice).unwrap();
        steps += 1;
        assert!(steps <= 10, "{}", told(&editor));
        // Two that became the same are one line, and what is below it moves.
        editor.settle().unwrap();
    }
    assert_eq!(steps, 10);
    editor.settle().unwrap();
    let boat = surface(&editor, "boat").unwrap();
    assert_eq!(boat.parts.len(), 9);
    for name in ["box", "ball"] {
        assert!(!surface(&editor, name).unwrap().path.is_empty());
    }
    let errors = check_materials(editor.editor().document());
    assert!(errors.is_empty(), "{errors:?}");
    assert!(editor.editor().preview().material_errors().is_empty());

    // One part of the boat, by its name.
    editor.click("hierarchy/boat").unwrap();
    let mark = "inspector/Surface/parts/sail";
    editor.click(mark).unwrap();
    editor
        .click(&format!("{mark}/materials/leaf.material.ron"))
        .unwrap();
    let boat = surface(&editor, "boat").unwrap();
    assert_eq!(boat.parts["sail"], "../materials/leaf.material.ron");
    editor.click(&format!("{mark}/edit")).unwrap();
    assert_eq!(
        editor.editor().material().unwrap().path,
        "materials/leaf.material.ron"
    );

    for _ in 0..=steps {
        undo(&mut editor);
    }
    assert_eq!(editor.editor().materials_in_use(), before);
}

#[test]
fn a_material_is_dropped_on_what_it_covers() {
    let Some((folder, mut editor)) = open("materials-drop") else {
        return;
    };
    let red = MaterialFile {
        color: [1.0, 0.0, 0.0],
        ..MaterialFile::default()
    };
    write(&folder, "red.material.ron", &red);
    for _ in 0..600 {
        editor.frame(Vec::new()).unwrap();
    }
    editor.settle().unwrap();
    editor.click("assets/materials").unwrap();
    editor.click("hierarchy/ball").unwrap();
    editor.press(Key::F, Modifiers::NONE).unwrap();
    editor.settle().unwrap();
    // The ball is in the middle of the view now.
    let from = editor.find("assets/red.material.ron").unwrap().center();
    let to = editor.find("viewport").unwrap().center();
    editor.drag(from, to, 8).unwrap();
    editor.settle().unwrap();
    assert_eq!(
        surface(&editor, "ball")
            .unwrap_or_else(|| panic!("{}", told(&editor)))
            .path,
        "../red.material.ron"
    );
    let image = editor.scene_image().unwrap().unwrap();
    let [r, g, b, _] = image.get_pixel(image.width() / 2, image.height() / 2).0;
    assert!(r > 80 && r > 2 * g && r > 2 * b, "{r} {g} {b}");
}

/// An AI, or a person with another program, may change the same file.
/// The same name, but another picture.
#[test]
fn an_image_that_changes_is_read_again() {
    let Some((folder, mut editor)) = open("materials-image") else {
        return;
    };
    let paint = |color: [u8; 3]| {
        let image = RgbaImage::from_fn(4, 4, |_, _| [color[0], color[1], color[2], 255].into());
        image.save(folder.0.join("paint.png")).unwrap();
    };
    paint([255, 0, 0]);
    let path = "painted.material.ron";
    let painted = MaterialFile {
        texture: Texture::Images(Images {
            color: "paint.png".to_owned(),
            ..Images::default()
        }),
        ..MaterialFile::default()
    };
    write(&folder, path, &painted);
    for edit in [
        Edit::ApplyMaterial {
            entity: "box".to_owned(),
            part: None,
            material: path.to_owned(),
        },
        Edit::OpenMaterial(path.to_owned()),
    ] {
        editor.editor_mut().perform(edit);
    }
    editor.settle().unwrap();
    // The first look is what the next ones are compared to.
    editor.editor_mut().poll_disk();
    let before = editor.scene_image().unwrap().unwrap();
    paint([0, 0, 255]);
    // Whatever the clock of the disk.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let file = folder.0.join("paint.png");
    let file = fs::File::options().write(true).open(file).unwrap();
    file.set_modified(later).unwrap();
    editor.editor_mut().poll_disk();
    editor.settle().unwrap();
    assert!(editor.scene_image().unwrap().unwrap() != before);
}

/// Leaving in the middle of a change does not leave the smaller textures behind.
#[test]
fn a_draft_does_not_stay_in_the_scene() {
    let Some((folder, mut editor)) = open("materials-draft") else {
        return;
    };
    let path = "bark.material.ron";
    let bark = MaterialFile::from_recipe(RecipeKind::Bark);
    write(&folder, path, &bark);
    editor.editor_mut().perform(Edit::ApplyMaterial {
        entity: "box".to_owned(),
        part: None,
        material: path.to_owned(),
    });
    editor
        .editor_mut()
        .perform(Edit::OpenMaterial(path.to_owned()));
    editor.settle().unwrap();
    let mut other = bark.clone();
    if let Texture::Recipe(recipe) = &mut other.texture {
        recipe.scale += 2.0;
    }
    editor
        .editor_mut()
        .perform(Edit::DraftMaterial(other.clone()));
    editor.settle().unwrap();
    let draft = editor.scene_image().unwrap().unwrap();
    editor.editor_mut().perform(Edit::Commit);
    editor.editor_mut().perform(Edit::CloseMaterial);
    editor.settle().unwrap();
    let after = editor.scene_image().unwrap().unwrap();
    assert_eq!(read(&folder, path), other);
    assert!(after != draft);
    editor
        .editor_mut()
        .perform(Edit::OpenMaterial(path.to_owned()));
    editor.settle().unwrap();
    assert!(editor.scene_image().unwrap().unwrap() == after);
}

#[test]
fn a_change_from_outside_is_seen_and_not_lost() {
    let Some((folder, mut editor)) = open("materials-outside") else {
        return;
    };
    let path = "red.material.ron";
    let red = MaterialFile {
        color: [1.0, 0.0, 0.0],
        ..MaterialFile::default()
    };
    write(&folder, path, &red);
    editor.editor_mut().perform(Edit::ApplyMaterial {
        entity: "box".to_owned(),
        part: None,
        material: path.to_owned(),
    });
    editor
        .editor_mut()
        .perform(Edit::OpenMaterial(path.to_owned()));
    editor.settle().unwrap();
    let before = editor.scene_image().unwrap().unwrap();

    let blue = MaterialFile {
        color: [0.0, 0.0, 1.0],
        ..red.clone()
    };
    let (_, text) = MaterialFile::open(&folder.0.join(path)).unwrap();
    blue.save(&folder.0.join(path), Some(&text)).unwrap();
    editor.editor_mut().poll_disk();
    editor.settle().unwrap();
    assert_eq!(editor.editor().material().unwrap().shown(), &blue);
    assert!(editor.scene_image().unwrap().unwrap() != before);

    // What was here can be taken back.
    undo(&mut editor);
    assert_eq!(read(&folder, path), red);
}
