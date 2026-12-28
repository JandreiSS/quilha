//! Someone else changes the files while the editor has them open.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;
use std::path::PathBuf;

use common::{Folder, harness, root};
use egui::{Key, Modifiers};
use quilha_editor::{Harness, Request};
use quilha_engine::scene::{
    Command, ComponentData, ComponentKind, DiskState, Document, FieldValue, LightStatus,
};

const SIZE: (u32, u32) = (1600, 900);
const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;
const X: &str = "inspector/Transform/position/x";

const TWO: &str = r#"(id: "box", name: "Box", components: [Transform(), Shape(Cube)]),
    (id: "ball", name: "Ball", components: [Transform(position: (3, 0, 0)), Shape(Sphere)]),"#;

/// Both ends of `a.ron`.
struct Both {
    editor: Harness,
    folder: Folder,
}

impl Both {
    fn open(name: &str, entities: &str) -> Option<Self> {
        let folder = Folder::new(name, "models");
        let file = folder.0.join("a.ron");
        fs::write(&file, format!("(version: 1, entities: [{entities}])")).unwrap();
        // In the form that the editor writes.
        let text = Document::open(&file).unwrap().to_ron().unwrap();
        fs::write(&file, text).unwrap();
        let editor = harness(&folder.0, Some("a.ron"), SIZE)?;
        Some(Self { editor, folder })
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.0.join(name)
    }

    /// Changes the file as the MCP server does, and lets the editor look at the
    /// disk, as its window does once per second.
    fn outside(&mut self, command: Command) {
        let mut document = Document::open(self.file("a.ron")).unwrap();
        document.apply(command).unwrap();
        document
            .apply(Command::Save {
                path: None,
                overwrite: false,
            })
            .unwrap();
        self.look();
    }

    fn look(&mut self) {
        self.editor.editor_mut().poll_disk();
        self.editor.frame(Vec::new()).unwrap();
        self.editor.frame(Vec::new()).unwrap();
    }

    /// Moves the box here, without saving.
    fn mine(&mut self, x: &str) {
        self.editor.click("hierarchy/box").unwrap();
        self.editor.type_into(X, x).unwrap();
    }

    fn strip(&self) -> bool {
        self.editor.bench().marks().get("conflict/reload").is_some()
    }

    fn here(&self) -> &Document {
        self.editor.editor().document()
    }

    fn saved(&self, name: &str) -> Document {
        Document::open(self.file(name)).unwrap()
    }

    fn told(&self) -> String {
        let notices = self.editor.editor().notices().iter();
        let texts: Vec<&str> = notices.map(|notice| notice.text.as_str()).collect();
        texts.join("\n")
    }
}

fn x(document: &Document, entity: &str) -> f32 {
    let record = document.entity(entity).unwrap();
    let place = record.component(ComponentKind::Transform).unwrap();
    match place.field("position") {
        Some(FieldValue::Vec3([x, _, _])) => x,
        other => panic!("{other:?}"),
    }
}

fn move_to(entity: &str, x: f32) -> Command {
    let mut component = ComponentKind::Transform.default_data();
    let place = FieldValue::Vec3([x, 0.0, 0.0]);
    component.set_field("position", place).unwrap();
    Command::SetComponent {
        entity: entity.to_owned(),
        component,
    }
}

#[test]
fn what_someone_else_saves_is_shown_at_once() {
    let Some(mut both) = Both::open("reloads", TWO) else {
        return;
    };
    both.editor.click("hierarchy/ball").unwrap();
    both.editor.settle().unwrap();
    let before = both.editor.scene_image().unwrap().unwrap();
    both.outside(move_to("ball", 1.5));
    assert!(!both.strip());
    assert_eq!(x(both.here(), "ball"), 1.5);
    assert!(!both.editor.editor().has_unsaved());
    assert_eq!(both.editor.editor().selection(), Some("ball"));
    both.editor.settle().unwrap();
    let after = both.editor.scene_image().unwrap().unwrap();
    assert!(before != after, "the picture is the old one");

    // And the other way: the other end reads what is saved here.
    both.mine("-2");
    both.editor.press(Key::S, CTRL).unwrap();
    assert_eq!(x(&both.saved("a.ron"), "box"), -2.0, "{}", both.told());
    assert_eq!(x(&both.saved("a.ron"), "ball"), 1.5);
}

/// A number being typed is a change too, and is not taken from under the hands.
#[test]
fn what_is_being_typed_is_not_lost() {
    let Some(mut both) = Both::open("typed", TWO) else {
        return;
    };
    both.editor.click("hierarchy/box").unwrap();
    both.editor.click(X).unwrap();
    both.editor.write("-2").unwrap();
    both.outside(move_to("ball", 1.5));
    assert!(!both.strip());
    both.editor.press(Key::Enter, NONE).unwrap();
    both.look();
    assert!(both.strip());
    assert_eq!(x(both.here(), "box"), -2.0);
    assert_eq!(x(&both.saved("a.ron"), "ball"), 1.5);
}

/// Nothing is lost by itself on either side, even if one saves without looking.
fn conflict(name: &str) -> Option<Both> {
    let mut both = Both::open(name, TWO)?;
    both.mine("-2");
    assert!(!both.strip());
    both.outside(move_to("ball", 1.5));
    assert!(both.strip());
    both.editor.press(Key::S, CTRL).unwrap();
    assert!(both.strip());
    assert_eq!((x(both.here(), "box"), x(both.here(), "ball")), (-2.0, 3.0));
    let saved = both.saved("a.ron");
    assert_eq!((x(&saved, "box"), x(&saved, "ball")), (0.0, 1.5));
    Some(both)
}

#[test]
fn a_conflict_is_settled_with_theirs() {
    let Some(mut both) = conflict("theirs") else {
        return;
    };
    both.editor.click("conflict/reload").unwrap();
    both.editor.frame(Vec::new()).unwrap();
    assert!(!both.strip());
    assert_eq!((x(both.here(), "box"), x(both.here(), "ball")), (0.0, 1.5));
    assert!(!both.editor.editor().has_unsaved());
}

#[test]
fn a_conflict_is_settled_with_mine() {
    let Some(mut both) = conflict("mine") else {
        return;
    };
    both.editor.click("conflict/keep-mine").unwrap();
    both.look();
    assert!(!both.strip());
    // Nothing is written before one saves.
    assert_eq!(x(&both.saved("a.ron"), "ball"), 1.5);
    assert!(both.editor.editor().has_unsaved());

    // What comes after the choice was not part of it.
    both.outside(move_to("ball", 7.0));
    assert!(both.strip());
    both.editor.press(Key::S, CTRL).unwrap();
    assert_eq!(x(&both.saved("a.ron"), "ball"), 7.0);
    both.editor.click("conflict/keep-mine").unwrap();
    both.editor.press(Key::S, CTRL).unwrap();
    let saved = both.saved("a.ron");
    assert_eq!((x(&saved, "box"), x(&saved, "ball")), (-2.0, 3.0));
    both.look();
    assert!(!both.strip() && !both.editor.editor().has_unsaved());
}

#[test]
fn a_conflict_is_settled_with_two_files() {
    let Some(mut both) = conflict("two") else {
        return;
    };
    // Giving up in the dialog settles nothing.
    both.editor.click("conflict/save-as").unwrap();
    both.editor.click("dialog/cancel").unwrap();
    both.editor.frame(Vec::new()).unwrap();
    assert!(both.strip());
    both.editor.click("conflict/save-as").unwrap();
    both.editor.type_into("dialog/path", "b").unwrap();
    both.look();
    assert!(!both.strip(), "{}", both.told());
    let (theirs, mine) = (both.saved("a.ron"), both.saved("b.ron"));
    assert_eq!((x(&theirs, "box"), x(&theirs, "ball")), (0.0, 1.5));
    assert_eq!((x(&mine, "box"), x(&mine, "ball")), (-2.0, 3.0));
    // From now on it is the new one that is open.
    assert_eq!(both.here().path(), mine.path());
    assert!(!both.editor.editor().has_unsaved());
}

#[test]
fn a_model_that_was_missing_is_tried_again() {
    let late = r#"(id: "boat", name: "Boat", components: [
        Transform(), Model(path: "models/late.glb")]),"#;
    let Some(mut both) = Both::open("late", late) else {
        return;
    };
    both.editor.settle().unwrap();
    let retry = "notices/model/0/retry";
    both.editor.find(retry).unwrap();
    // Still not there: it is told again.
    both.editor.click(retry).unwrap();
    both.editor.settle().unwrap();
    both.editor.find(retry).unwrap();
    assert!(both.editor.editor().preview().bounds("boat").is_none());
    let before = both.editor.scene_image().unwrap().unwrap();

    fs::copy(both.file("models/boat.glb"), both.file("models/late.glb")).unwrap();
    both.editor.click(retry).unwrap();
    both.editor.settle().unwrap();
    assert!(both.editor.editor().preview().model_errors().is_empty());
    assert!(both.editor.bench().marks().get(retry).is_none());
    assert!(both.editor.editor().preview().bounds("boat").is_some());
    let after = both.editor.scene_image().unwrap().unwrap();
    assert!(before != after, "the boat is not in the picture");
    assert!(!both.editor.editor().has_unsaved());
}

/// The sign over the picture, for a light that is not there and for an old one.
#[test]
fn the_light_is_asked_for_over_the_picture() {
    let folder = Folder::new("light", "assets");
    fs::create_dir(folder.0.join("scenes")).unwrap();
    for file in ["proof-room.ron", "proof-room.light"] {
        let from = root().join("demos/model/scenes").join(file);
        fs::copy(from, folder.0.join("scenes").join(file)).unwrap();
    }
    let scene = "scenes/proof-room.ron";
    let Some(mut editor) = harness(&folder.0, Some(scene), SIZE) else {
        return;
    };
    editor.settle().unwrap();
    let sign = "viewport/bake";
    assert_eq!(editor.editor().light_status(), LightStatus::Current);
    assert!(editor.bench().marks().get(sign).is_none());

    // An old one, with changes that are not in the file yet.
    editor.click("hierarchy/rug").unwrap();
    editor
        .type_into("inspector/Material/color/b", "0.4")
        .unwrap();
    assert_eq!(editor.editor().light_status(), LightStatus::Outdated);
    editor.click(sign).unwrap();
    let asked = editor.editor_mut().take_requests();
    let [Request::Bake(document)] = &asked[..] else {
        panic!("{} requests", asked.len());
    };
    assert_eq!(document.disk_state(), DiskState::Same);
    let rug = document.entity("rug").unwrap();
    let Some(ComponentData::Material(rug)) = rug.component(ComponentKind::Material) else {
        panic!("the rug has no material");
    };
    assert_eq!(rug.color[2], 0.4);

    // Not twice at the same time.
    editor.frame(Vec::new()).unwrap();
    assert!(editor.bench().marks().get(sign).is_none());
    assert!(editor.click("toolbar/bake").is_err());
    editor.editor_mut().bake_ended(Err("no light".to_owned()));
    editor.frame(Vec::new()).unwrap();
    editor.find(sign).unwrap();

    // And one that is gone.
    fs::remove_file(folder.0.join("scenes/proof-room.light")).unwrap();
    editor.editor_mut().poll_disk();
    editor.settle().unwrap();
    assert_eq!(editor.editor().light_status(), LightStatus::Missing);
    editor.click(sign).unwrap();
    let asked = editor.editor_mut().take_requests();
    assert!(matches!(asked[..], [Request::Bake(_)]));
}
