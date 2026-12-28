//! What is still in the hands of a person, a handle or half of a text, when
//! something else happens.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;

use common::{Folder, harness};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
use quilha_editor::{Answer, Edit, EditorError, Harness, Language, Request, recover};
use quilha_engine::scene::{Command, ComponentKind, DiskState, Document, FieldValue};

const SIZE: (u32, u32) = (1600, 900);
const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;
const NAME: &str = "inspector/name";

const FAMILY: &str = r#"
    (id: "base", name: "Base", components: [Transform()]),
    (id: "box", name: "Box", parent: "base", components: [Transform(), Shape(Cube)]),
    (id: "ball", name: "Ball", components: [Transform(position: (3, 0, 0)), Shape(Sphere)]),"#;

const BOAT: &str = r#"(id: "boat", name: "Boat", components: [
    Transform(), Model(path: "models/boat.glb"), Animation(clip: "one")]),"#;

struct Desk {
    editor: Harness,
    folder: Folder,
}

impl Desk {
    fn open(name: &str, entities: &str) -> Option<Self> {
        Self::sized(name, entities, SIZE)
    }

    fn sized(name: &str, entities: &str, size: (u32, u32)) -> Option<Self> {
        let folder = Folder::new(&format!("editing-{name}"), "models");
        let file = folder.0.join("a.ron");
        fs::write(&file, format!("(version: 1, entities: [{entities}])")).unwrap();
        // In the form that the editor writes.
        let text = Document::open(&file).unwrap().to_ron().unwrap();
        fs::write(&file, text).unwrap();
        let editor = harness(&folder.0, Some("a.ron"), size)?;
        Some(Self { editor, folder })
    }

    fn here(&self) -> &Document {
        self.editor.editor().document()
    }

    fn saved(&self) -> Document {
        Document::open(self.folder.0.join("a.ron")).unwrap()
    }

    /// Changes the file as someone else, and looks at the disk as the window does.
    fn outside(&mut self, command: Command) {
        let mut document = self.saved();
        document.apply(command).unwrap();
        let save = Command::Save {
            path: None,
            overwrite: false,
        };
        document.apply(save).unwrap();
        self.look();
    }

    fn look(&mut self) {
        self.editor.editor_mut().poll_disk();
        self.editor.frame(Vec::new()).unwrap();
        self.editor.frame(Vec::new()).unwrap();
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.editor.press(key, modifiers).unwrap();
    }

    fn click(&mut self, mark: &str) {
        self.editor.click(mark).unwrap();
    }

    /// Types over what a field has, and leaves it there.
    fn write(&mut self, mark: &str, text: &str) {
        self.click(mark);
        self.press(Key::A, CTRL);
        self.press(Key::Delete, NONE);
        self.editor.write(text).unwrap();
    }

    /// Takes the handle of X and pulls it. Returns where the mouse is.
    fn pull(&mut self, entity: &str) -> Pos2 {
        self.click(&format!("hierarchy/{entity}"));
        self.press(Key::F, NONE);
        let from = self.editor.find("viewport/handle/x").unwrap().center();
        let center = self.editor.find("viewport").unwrap().center();
        let to = from + (from - center);
        self.editor.frame(vec![Event::PointerMoved(from)]).unwrap();
        self.button(from, true);
        self.slide(from, to);
        assert!(self.editor.editor().draft().is_some());
        to
    }

    fn button(&mut self, at: Pos2, down: bool) {
        let button = PointerButton::Primary;
        self.editor.button(at, button, down).unwrap();
    }

    fn slide(&mut self, from: Pos2, to: Pos2) {
        self.editor.slide(from, to, 8).unwrap();
    }

    fn conflict(&self) -> bool {
        self.editor.editor().conflict()
    }

    fn told(&self) -> String {
        self.editor.editor().told().join("\n")
    }

    fn rect(&self, mark: &str) -> Rect {
        let marks = self.editor.bench().marks();
        marks
            .get(mark)
            .unwrap_or_else(|| panic!("no {mark}"))
            .visible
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

fn name(document: &Document, entity: &str) -> String {
    document.entity(entity).unwrap().name.clone()
}

fn text(document: &Document, kind: ComponentKind, field: &str) -> String {
    let record = document.entity("boat").unwrap();
    match record.component(kind).unwrap().field(field) {
        Some(FieldValue::Text(text)) => text,
        other => panic!("{other:?}"),
    }
}

fn rename(entity: &str, name: &str) -> Command {
    Command::Rename {
        entity: entity.to_owned(),
        name: name.to_owned(),
    }
}

/// Neither key does anything until the handle is let go.
#[test]
fn a_key_does_not_change_whose_handle_it_is() {
    for (key, modifiers) in [(Key::Delete, NONE), (Key::D, CTRL)] {
        let Some(mut desk) = Desk::open("keys", FAMILY) else {
            return;
        };
        let at = desk.pull("box");
        desk.press(key, modifiers);
        let to = at + vec2(60.0, 0.0);
        desk.slide(at, to);
        desk.button(to, false);
        desk.editor.frame(Vec::new()).unwrap();
        assert_eq!(x(desk.here(), "base"), 0.0, "{key:?} moved the parent");
        assert_eq!(desk.here().entities().len(), 3, "{key:?}");
        assert!(x(desk.here(), "box") > 0.2, "{key:?}");
        // One step for all of the drag.
        desk.press(Key::Z, CTRL);
        assert!(!desk.here().can_undo(), "{key:?}");
    }
}

#[test]
fn a_handle_is_let_go_when_its_entity_is_not_the_selection() {
    let gone = Edit::Command(Command::Delete {
        entity: "base".to_owned(),
    });
    for edit in [Edit::Select(Some("ball".to_owned())), gone] {
        let Some(mut desk) = Desk::open("whose", FAMILY) else {
            return;
        };
        let at = desk.pull("base");
        desk.editor.editor_mut().perform(edit.clone());
        let to = at + vec2(60.0, 0.0);
        desk.slide(at, to);
        assert_eq!(x(desk.here(), "ball"), 3.0, "{edit:?}");
        assert!(desk.editor.editor().draft().is_none(), "{edit:?}");
        desk.button(to, false);
        // And it does not wait for the next one that is selected.
        desk.click("hierarchy/ball");
        desk.slide(at, to);
        assert!(desk.editor.editor().draft().is_none(), "{edit:?}");
        desk.press(Key::Escape, NONE);
        assert_eq!(x(desk.here(), "ball"), 3.0, "{edit:?}");
    }
}

/// The numbers and the tree are dragged too.
#[test]
fn a_key_does_nothing_while_a_number_or_a_row_is_dragged() {
    let Some(mut desk) = Desk::open("others", FAMILY) else {
        return;
    };
    desk.click("hierarchy/box");
    for mark in ["inspector/Transform/position/z", "hierarchy/box"] {
        let from = desk.editor.find(mark).unwrap().center();
        let to = from + vec2(30.0, 0.0);
        desk.editor.frame(vec![Event::PointerMoved(from)]).unwrap();
        desk.button(from, true);
        desk.slide(from, to);
        desk.press(Key::Delete, NONE);
        desk.press(Key::D, CTRL);
        desk.slide(to, to + vec2(10.0, 0.0));
        desk.button(to, false);
        desk.editor.frame(Vec::new()).unwrap();
        assert_eq!(desk.here().entities().len(), 3, "{mark}");
        assert_eq!(desk.editor.editor().selection(), Some("box"), "{mark}");
    }
}

#[test]
fn a_text_is_saved_while_it_is_typed() {
    let Some(mut desk) = Desk::open("save", BOAT) else {
        return;
    };
    desk.click("hierarchy/boat");
    desk.write(NAME, "Navio");
    assert!(desk.editor.editor().has_unsaved(), "nobody knows of it");
    desk.press(Key::S, CTRL);
    assert_eq!(name(&desk.saved(), "boat"), "Navio", "{}", desk.told());
    assert!(!desk.editor.editor().has_unsaved());
    // The cursor stays where it was.
    desk.editor.write("s").unwrap();
    desk.press(Key::S, CTRL);
    assert_eq!(name(&desk.saved(), "boat"), "Navios");

    let path = "inspector/Model/path";
    desk.write(path, "models/other.glb");
    desk.press(Key::S, CTRL);
    let saved = text(&desk.saved(), ComponentKind::Model, "path");
    assert_eq!(saved, "models/other.glb");
    desk.write("inspector/Animation/clip", "two");
    desk.press(Key::S, CTRL);
    let saved = text(&desk.saved(), ComponentKind::Animation, "clip");
    assert_eq!(saved, "two");

    desk.click("hierarchy/boat");
    desk.press(Key::F2, NONE);
    desk.editor.write("Barco").unwrap();
    // The button is on as soon as there is something to save.
    desk.click("toolbar/save");
    assert_eq!(name(&desk.saved(), "boat"), "Barco", "{}", desk.told());

    // Any field, even one that is not of the scene.
    desk.write(NAME, "Barca");
    desk.press(Key::Enter, NONE);
    desk.click("hierarchy/search");
    desk.press(Key::S, CTRL);
    assert_eq!(name(&desk.saved(), "boat"), "Barca");
}

#[test]
fn a_text_being_typed_is_played_kept_and_asked_about() {
    let Some(mut desk) = Desk::open("leave", FAMILY) else {
        return;
    };
    desk.click("hierarchy/ball");
    desk.write(NAME, "Bola");
    desk.press(Key::F5, NONE);
    let asked = desk.editor.editor_mut().take_requests();
    let [Request::Play(document)] = &asked[..] else {
        panic!("{} requests", asked.len());
    };
    assert_eq!(name(document, "ball"), "Bola");
    desk.editor.editor_mut().play_ended(Ok(()));

    desk.write(NAME, "Bolinha");
    let kept = recover(desk.editor.editor_mut()).unwrap().unwrap();
    assert_eq!(name(&Document::open(kept).unwrap(), "ball"), "Bolinha");
    desk.press(Key::S, CTRL);

    desk.write(NAME, "Esfera");
    let close = Edit::Close { discard: false };
    desk.editor.editor_mut().perform(close);
    assert!(desk.editor.editor().question().is_some());
    assert!(desk.editor.editor_mut().take_requests().is_empty());
    let save = Edit::Answer(Answer::Save);
    desk.editor.editor_mut().perform(save);
    assert_eq!(name(&desk.saved(), "ball"), "Esfera");
    let asked = desk.editor.editor_mut().take_requests();
    assert!(matches!(asked[..], [Request::Close]));

    // What was given up is not a change.
    desk.write(NAME, "Nada");
    desk.press(Key::Escape, NONE);
    assert!(!desk.editor.editor().has_unsaved());
    assert_eq!(name(desk.here(), "ball"), "Esfera");
}

#[test]
fn a_text_that_is_refused_is_told_and_stays() {
    let Some(mut desk) = Desk::open("refused", FAMILY) else {
        return;
    };
    desk.click("hierarchy/ball");
    let blank = "o nome está em branco";
    for leaving in [None, Some(Key::Enter), Some(Key::Tab)] {
        desk.write(NAME, "  ");
        if let Some(key) = leaving {
            desk.press(key, NONE);
        }
        desk.click("toolbar/save");
        assert!(desk.told().contains(blank), "{leaving:?}");
        assert!(desk.editor.editor().has_unsaved(), "{leaving:?}");
        desk.editor.find("inspector/name/error").unwrap();
        assert_eq!(name(&desk.saved(), "ball"), "Ball");
        // Not even with another entity in sight.
        desk.click("hierarchy/box");
        assert_eq!(desk.editor.editor().selection(), Some("ball"));
        desk.click(NAME);
        desk.press(Key::Escape, NONE);
        assert!(!desk.editor.editor().has_unsaved(), "{leaving:?}");
    }

    // One can still leave, which asks first.
    desk.write(NAME, " ");
    let close = Edit::Close { discard: false };
    desk.editor.editor_mut().perform(close);
    assert!(desk.editor.editor().question().is_some());
    let save = Edit::Answer(Answer::Save);
    desk.editor.editor_mut().perform(save);
    assert!(desk.editor.editor_mut().take_requests().is_empty());
    assert!(desk.editor.editor().has_unsaved());

    desk.write(NAME, "Bola");
    desk.press(Key::S, CTRL);
    assert_eq!(name(&desk.saved(), "ball"), "Bola");
}

#[test]
fn a_field_in_focus_does_not_undo_what_someone_else_wrote() {
    let Some(mut desk) = Desk::open("focus", FAMILY) else {
        return;
    };
    desk.click("hierarchy/ball");
    for (field, theirs) in [(NAME, "One"), ("hierarchy/rename", "Two")] {
        if field == NAME {
            desk.click(field);
        } else {
            desk.press(Key::F2, NONE);
        }
        desk.outside(rename("ball", theirs));
        assert!(!desk.conflict());
        assert_eq!(name(desk.here(), "ball"), theirs);
        desk.press(Key::Enter, NONE);
        assert_eq!(name(desk.here(), "ball"), theirs, "{field}");
        assert!(!desk.here().can_undo() && !desk.here().is_modified());
    }
    // A number is not either.
    desk.click("inspector/Transform/position/x");
    let mut place = ComponentKind::Transform.default_data();
    let at = FieldValue::Vec3([7.0, 0.0, 0.0]);
    place.set_field("position", at).unwrap();
    desk.outside(Command::SetComponent {
        entity: "ball".to_owned(),
        component: place,
    });
    // The number of now is the one that is typed after.
    desk.press(Key::End, NONE);
    desk.editor.write("5").unwrap();
    desk.press(Key::Enter, NONE);
    assert_eq!(x(desk.here(), "ball"), 75.0);
    desk.press(Key::Z, CTRL);
    desk.press(Key::S, CTRL);

    // And the entity may be gone.
    desk.click(NAME);
    desk.editor.editor_mut().perform(Edit::Commit);
    fs::remove_file(desk.folder.0.join("a.ron")).unwrap();
    let text = desk.here().to_ron().unwrap();
    fs::write(desk.folder.0.join("a.ron"), text).unwrap();
    desk.editor
        .editor_mut()
        .perform(Edit::Reload { discard: true });
    desk.click(NAME);
    desk.outside(Command::Delete {
        entity: "ball".to_owned(),
    });
    assert!(desk.here().entity("ball").is_none());
    assert!(!desk.editor.editor().has_unsaved());
    let errors = desk.editor.editor().notices().iter();
    let errors = errors.filter(|notice| notice.level == quilha_editor::Level::Error);
    assert_eq!(errors.count(), 0, "{}", desk.told());
}

#[test]
fn a_text_being_typed_is_a_change_for_the_disk() {
    let Some(mut desk) = Desk::open("typed", FAMILY) else {
        return;
    };
    desk.click("hierarchy/ball");
    desk.write(NAME, "Mine");
    desk.outside(rename("ball", "Theirs"));
    assert!(desk.conflict());
    assert_eq!(name(desk.here(), "ball"), "Ball");
    desk.press(Key::S, CTRL);
    assert!(desk.conflict());
    assert_eq!(name(&desk.saved(), "ball"), "Theirs");
    assert_eq!(name(desk.here(), "ball"), "Mine");
    desk.click("conflict/keep-mine");
    desk.press(Key::S, CTRL);
    assert_eq!(name(&desk.saved(), "ball"), "Mine");
}

/// All of it, with the buttons, or a person could not go on.
#[test]
fn every_dialog_fits_in_a_small_window() {
    let sizes = [(1280, 720), (960, 600)];
    for (size, language) in sizes
        .into_iter()
        .flat_map(|size| Language::ALL.map(|language| (size, language)))
    {
        let Some(mut desk) = Desk::sized("fits", FAMILY, size) else {
            return;
        };
        desk.editor.editor_mut().language = language;
        let screen = Rect::from_min_max(pos2(0.0, 0.0), pos2(size.0 as f32, size.1 as f32));
        for (key, modifiers, marks) in [
            (Key::F1, NONE, &["dialog/title", "dialog/cancel"][..]),
            (Key::N, CTRL, &["dialog/path", "dialog/ok"]),
            (Key::O, CTRL, &["dialog/path", "dialog/ok"]),
            (
                Key::S,
                CTRL | Modifiers::SHIFT,
                &["dialog/path", "dialog/ok"],
            ),
            (Key::A, Modifiers::SHIFT, &["create/empty", "dialog/ok"]),
        ] {
            desk.press(key, modifiers);
            for mark in marks {
                let rect = desk.rect(mark);
                assert!(screen.contains_rect(rect), "{mark} at {rect:?}, {size:?}");
            }
            desk.click("dialog/cancel");
            let left = desk.editor.bench().marks().get("dialog/cancel");
            assert!(left.is_none(), "{key:?} did not close");
        }
        // The last line of the list can be reached.
        desk.press(Key::F1, NONE);
        desk.editor.find("dialog/last").unwrap();
    }
}

#[test]
fn a_small_window_still_shows_the_scene() {
    for size in [(960, 600), (1280, 720)] {
        let Some(mut desk) = Desk::sized("small", FAMILY, size) else {
            return;
        };
        for language in Language::ALL {
            desk.editor.editor_mut().language = language;
            desk.click("hierarchy/ball");
            let view = desk.rect("viewport");
            let (width, height) = (view.width(), view.height());
            assert!(width >= 380.0 && height >= 260.0, "{width}x{height}");
            // Whatever is at the right end of the bar is in sight too, and does not
            // cover what is at the left.
            let last = desk.rect("toolbar/panel/inspector");
            assert!(last.right() <= size.0 as f32 && last.width() > 20.0);
            let (left, right) = (desk.rect("toolbar/redo"), desk.rect("toolbar/bake"));
            assert!(left.right() < right.left(), "{left:?} {right:?}");
            // The longest that the bar can be.
            desk.write("inspector/Transform/position/x", "7");
            desk.press(Key::Enter, NONE);
            let right = desk.rect("toolbar/bake");
            for mark in ["toolbar/scene", "toolbar/unsaved"] {
                if let Some(left) = desk.editor.bench().marks().get(mark) {
                    let left = left.rect;
                    assert!(left.right() <= right.left(), "{mark} {left:?} {right:?}");
                }
            }
            desk.press(Key::Z, CTRL);
        }
    }
    // One that gets smaller takes the panels along.
    let Some(mut desk) = Desk::sized("shrinks", FAMILY, (2560, 1440)) else {
        return;
    };
    desk.editor.resize((960, 600));
    desk.editor.settle().unwrap();
    let view = desk.rect("viewport");
    assert!(view.width() >= 240.0 && view.height() >= 200.0, "{view:?}");
}

#[test]
fn a_model_that_is_not_there_is_told_in_a_few_words() {
    let scene = r#"
        (id: "late", name: "Late", components: [Transform(), Model(path: "models/late.glb")]),
        (id: "bad", name: "Bad", components: [Transform(), Model(path: "models/bad.glb")]),"#;
    let folder = "model";
    let Some(mut desk) = Desk::open(folder, scene) else {
        return;
    };
    desk.editor.settle().unwrap();
    let told = desk.editor.editor().model_problems();
    let late = told.iter().find(|text| text.contains("late.glb")).unwrap();
    assert!(late.starts_with("O arquivo models/late.glb não existe."));
    assert!(!late.contains("Detalhe") && late.matches("late.glb").count() == 1);

    fs::write(desk.folder.0.join("models/bad.glb"), "not a model").unwrap();
    desk.editor.editor_mut().perform(Edit::RetryModels);
    desk.editor.settle().unwrap();
    let told = desk.editor.editor().model_problems();
    let bad = told.iter().find(|text| text.contains("bad.glb")).unwrap();
    assert!(
        bad.contains("não abriu") && bad.contains("Detalhe"),
        "{bad}"
    );
    assert_eq!(told.len(), 2);
    assert_eq!(desk.here().disk_state(), DiskState::Same);
    assert!(matches!(
        desk.editor.click("nothing"),
        Err(EditorError::NoMark { .. })
    ));
}
