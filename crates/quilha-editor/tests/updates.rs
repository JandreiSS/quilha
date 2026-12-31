//! Being told about a new version, by the names of the controls. Nothing here
//! touches the network: what the window would find is told by the test.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::sync::mpsc::channel;
use std::time::Duration;

use egui::{Key, Modifiers};
use quilha_editor::{
    Edit, Editor, Harness, Installed, Jobs, Language, Message, Number, Question, Release, Request,
    Source, Updating,
};
use quilha_engine::Project;
use quilha_engine::scene::Command;

const SIZE: (u32, u32) = (1600, 900);

fn release(number: &str) -> Release {
    Release {
        number: Number::parse(number).unwrap(),
        notes: Message::new("Faster.".to_owned(), "Mais rápida.".to_owned()),
    }
}

fn found(editor: &mut Harness, number: &str) {
    let editor = editor.editor_mut();
    editor.looked_for_update(Ok(Some(release(number))));
}

/// A dialog is measured in its first frames, and only then can be used.
fn click(editor: &mut Harness, mark: &str) {
    for _ in 0..3 {
        editor.frame(Vec::new()).unwrap();
    }
    editor.click(mark).unwrap();
}

/// The names of what the window was asked for, which are not kept.
fn requests(editor: &mut Harness) -> Vec<String> {
    let requests = editor.editor_mut().take_requests();
    let name = |request| match request {
        Request::LookForUpdate => "look".to_owned(),
        Request::FetchUpdate(number) => format!("fetch {number}"),
        Request::InstallUpdate => "install".to_owned(),
        Request::Close => "close".to_owned(),
        _ => "other".to_owned(),
    };
    requests.into_iter().map(name).collect()
}

#[test]
fn the_menu_looks_and_tells_whatever_happens() {
    let folder = common::Folder::new("updates-menu", "models");
    let Some(mut editor) = common::harness(&folder.0, None, SIZE) else {
        return;
    };
    editor.click("toolbar/update").unwrap();
    assert_eq!(requests(&mut editor), ["look"]);
    assert_eq!(editor.editor().updating(), Some(&Updating::Looking));

    editor.editor_mut().looked_for_update(Ok(None));
    click(&mut editor, "update/close");
    assert_eq!(editor.editor().updating(), None);

    editor.click("toolbar/update").unwrap();
    let error = Message::new("offline".to_owned(), "sem rede".to_owned());
    editor.editor_mut().looked_for_update(Err(error.clone()));
    assert_eq!(editor.editor().updating(), Some(&Updating::Failed(error)));
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    assert_eq!(editor.editor().updating(), None);
}

#[test]
fn when_it_opens_only_a_new_version_is_told() {
    let folder = common::Folder::new("updates-open", "models");
    let Some(mut editor) = common::harness(&folder.0, None, SIZE) else {
        return;
    };
    editor.editor_mut().look_quietly_for_update();
    assert_eq!(requests(&mut editor), ["look"]);
    let error = Message::new(String::new(), String::new());
    for nothing in [Ok(None), Err(error)] {
        editor.editor_mut().looked_for_update(nothing);
        assert_eq!(editor.editor().updating(), None);
    }

    found(&mut editor, "9.0.0");
    click(&mut editor, "update/later");
    assert_eq!(editor.editor().updating(), None);

    found(&mut editor, "9.0.0");
    click(&mut editor, "update/skip");
    found(&mut editor, "9.0.0");
    assert_eq!(editor.editor().updating(), None, "it was skipped");
    found(&mut editor, "9.0.1");
    assert!(editor.editor().updating().is_some(), "but not the next");
    click(&mut editor, "update/later");

    // Who asks is told even about a skipped one.
    editor.click("toolbar/update").unwrap();
    found(&mut editor, "9.0.0");
    assert!(matches!(
        editor.editor().updating(),
        Some(Updating::Found(_))
    ));
}

#[test]
fn updating_asks_about_unsaved_changes_and_loses_nothing() {
    let folder = common::Folder::new("updates-unsaved", "models");
    let Some(mut editor) = common::harness(&folder.0, None, SIZE) else {
        return;
    };
    let new = Edit::New {
        path: "a.ron".to_owned(),
        discard: false,
    };
    editor.editor_mut().perform(new);
    editor.editor_mut().perform(Edit::Command(Command::Create {
        id: None,
        name: "Lamp".to_owned(),
        parent: None,
        components: Vec::new(),
    }));
    found(&mut editor, "9.0.0");
    click(&mut editor, "update/now");
    let question = editor.editor().question();
    assert!(matches!(question, Some(Question::Unsaved { .. })));
    click(&mut editor, "question/no");
    assert!(requests(&mut editor).is_empty());

    click(&mut editor, "update/now");
    click(&mut editor, "question/save");
    assert!(!editor.editor().has_unsaved());
    assert!(folder.0.join("a.ron").is_file());
    assert_eq!(requests(&mut editor), ["fetch 9.0.0"]);

    // It cannot be left half way, and what fails is told.
    editor.press(Key::Escape, Modifiers::NONE).unwrap();
    let updating = editor.editor().updating();
    assert!(matches!(updating, Some(Updating::Fetching(_))));
    editor.editor_mut().update_fetched(Ok(()));
    assert_eq!(requests(&mut editor), ["install"]);
    let error = Message::new("no".to_owned(), "não".to_owned());
    editor.editor_mut().update_fetched(Err(error));
    click(&mut editor, "update/close");
}

/// From a folder without releases, and by a program that nothing installed.
#[test]
fn the_jobs_tell_the_end_of_what_was_asked() {
    let folder = common::Folder::new("updates-jobs", "models");
    let mut editor = Editor::new(Project::open(&folder.0).unwrap());
    let (sender, woken) = channel();
    let jobs = Jobs::new(move || sender.send(()).unwrap());
    assert!(!jobs.can_update(), "the tests are not installed");
    let mut jobs = jobs.with_updates(Source::folder("file:///nothing/here"), None);

    editor.perform(Edit::LookForUpdate);
    assert!(!jobs.serve(&mut editor));
    woken.recv_timeout(Duration::from_secs(60)).unwrap();
    jobs.collect(&mut editor);
    assert!(matches!(editor.updating(), Some(Updating::Failed(_))));

    editor.perform(Edit::LeaveUpdate);
    editor.looked_for_update(Ok(Some(release("9.0.0"))));
    editor.perform(Edit::Update { discard: false });
    assert!(!jobs.serve(&mut editor), "it stays open");
    let Some(Updating::Failed(why)) = editor.updating() else {
        panic!("{:?}", editor.updating());
    };
    assert!(why.get(Language::English).contains("source code"));

    let jobs = jobs.with_updates(Source::default(), Some(Installed::Setup));
    assert!(jobs.can_update());
}

/// The whole way, as the window does it: finds, fetches, checks and runs the
/// installer, which then opens the new editor. See `docs/M11.md` for the folder.
#[test]
#[ignore = "installs what QUILHA_UPDATES has on this computer"]
fn a_release_in_a_folder_is_installed() {
    let from = std::env::var("QUILHA_UPDATES").unwrap();
    let folder = common::Folder::new("updates-real", "models");
    let mut editor = Editor::new(Project::open(&folder.0).unwrap());
    let (sender, woken) = channel();
    let jobs = Jobs::new(move || sender.send(()).unwrap());
    let mut jobs = jobs.with_updates(Source::folder(&from), Some(Installed::Setup));
    let mut wait = |jobs: &mut Jobs, editor: &mut Editor| {
        assert!(!jobs.serve(editor));
        woken.recv_timeout(Duration::from_secs(60)).unwrap();
        jobs.collect(editor);
    };

    editor.perform(Edit::LookForUpdate);
    wait(&mut jobs, &mut editor);
    let updating = editor.updating();
    assert!(matches!(updating, Some(Updating::Found(_))), "{updating:?}");
    editor.perform(Edit::Update { discard: false });
    wait(&mut jobs, &mut editor);
    assert!(jobs.serve(&mut editor), "{:?}", editor.updating());
}
