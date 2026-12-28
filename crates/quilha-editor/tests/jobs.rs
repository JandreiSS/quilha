//! The game in its own process, the bake in its thread, and what is kept when the
//! editor has to stop. No window is opened: the games here only take steps.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use quilha_editor::{Edit, Editor, Jobs, Language, Level, Playing, recover};
use quilha_engine::Project;
use quilha_engine::render::{Gpu, Lighting, RenderError};
use quilha_engine::scene::{
    self, ComponentData, Document, LightStatus, Model, check_light, light_path,
};

/// A game that would only end after years.
const FOREVER: &str = "18446744073709551615";
const LONG: Duration = Duration::from_secs(120);

/// A project in a folder that is removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("quilha-jobs-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn open(&self, entities: &str) -> Editor {
        let path = self.0.join("a.ron");
        fs::write(&path, format!("(version: 1, entities: [{entities}])")).unwrap();
        // In the form that the editor writes, without a question about comments.
        let text = Document::open(&path).unwrap().to_ron().unwrap();
        fs::write(&path, text).unwrap();
        let mut editor = Editor::new(Project::open(&self.0).unwrap());
        editor.perform(Edit::Open {
            path: "a.ron".to_owned(),
            discard: false,
        });
        assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
        editor
    }

    fn names(&self) -> Vec<String> {
        let found = fs::read_dir(&self.0).unwrap();
        let names = found.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<String> = names.collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const WALKER: &str = r#"(id: "me", name: "Me", components: [Transform(), Walker()]),"#;

fn errors(editor: &Editor) -> Vec<&str> {
    let notices = editor.notices().iter();
    let errors = notices.filter(|notice| notice.level == Level::Error);
    errors
        .map(|notice| notice.text.get(editor.language))
        .collect()
}

/// This editor, which plays without a window.
fn steps(count: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_quilha-editor"));
    command.args(["--steps", count]);
    command
}

fn jobs() -> (Jobs, Receiver<()>) {
    let (sender, woken) = channel();
    let jobs = Jobs::new(move || {
        let _ = sender.send(());
    });
    (jobs.with_program(|| Ok(steps("30"))), woken)
}

/// A change that is not in the file, and that no game can play.
fn missing_model(editor: &mut Editor) {
    let path = "nowhere.glb".to_owned();
    editor.perform(Edit::Command(scene::Command::SetComponent {
        entity: "me".to_owned(),
        component: ComponentData::Model(Model { path }),
    }));
    assert!(editor.has_unsaved() && errors(editor).is_empty());
}

#[test]
fn a_game_that_ends_leaves_the_editor_as_it_was() {
    let folder = Folder::new("ends");
    let mut editor = folder.open(WALKER);
    // The child takes it, also where nothing can trace.
    editor.options.lighting = Lighting::Traced;
    let (mut jobs, woken) = jobs();
    editor.perform(Edit::Play);
    assert!(!jobs.serve(&mut editor));
    assert!(editor.is_playing());
    woken.recv_timeout(LONG).unwrap();
    jobs.collect(&mut editor);
    assert!(!editor.is_playing() && !editor.has_unsaved());
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(folder.names(), ["a.ron"]);
}

/// The file is fine: only the scene as it is in the editor has the error.
#[test]
fn what_is_not_saved_is_played_and_its_error_is_told() {
    let folder = Folder::new("unsaved");
    let mut editor = folder.open(WALKER);
    missing_model(&mut editor);
    let (mut jobs, woken) = jobs();
    editor.perform(Edit::Play);
    jobs.serve(&mut editor);
    woken.recv_timeout(LONG).unwrap();
    jobs.collect(&mut editor);
    assert!(!editor.is_playing() && editor.has_unsaved());
    // It came from another process, and still follows the language.
    for (language, start) in [
        (Language::Portuguese, "O teste parou: Um modelo"),
        (Language::English, "The game stopped: A model"),
    ] {
        editor.language = language;
        let errors = errors(&editor);
        assert!(
            errors.len() == 1 && errors[0].starts_with(start),
            "{errors:?}"
        );
        assert!(errors[0].contains("nowhere.glb"), "{errors:?}");
    }
}

#[test]
fn a_program_that_does_not_open_is_told() {
    let folder = Folder::new("program");
    let mut editor = folder.open(WALKER);
    let mut jobs = Jobs::new(|| {}).with_program(|| Ok(Command::new("quilha-is-not-here")));
    editor.perform(Edit::Play);
    jobs.serve(&mut editor);
    assert!(!editor.is_playing());
    assert!(errors(&editor)[0].contains("O teste não abriu"));
}

#[test]
fn the_button_stops_the_game() {
    let folder = Folder::new("stop");
    let mut editor = folder.open(WALKER);
    let (jobs, woken) = jobs();
    let mut jobs = jobs.with_program(|| Ok(steps(FOREVER)));
    editor.perform(Edit::Play);
    jobs.serve(&mut editor);
    // It is still there after the time that a short one takes.
    assert!(woken.recv_timeout(Duration::from_secs(2)).is_err());
    jobs.collect(&mut editor);
    assert!(editor.is_playing());
    editor.perform(Edit::StopPlay);
    jobs.serve(&mut editor);
    woken.recv_timeout(LONG).unwrap();
    jobs.collect(&mut editor);
    assert!(!editor.is_playing());
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
}

/// More text than fits in a pipe, to a child that does not read any of it.
#[test]
fn a_child_that_does_not_read_stops_nobody() {
    let folder = Folder::new("large");
    let many: String = (0..3000)
        .map(|n| format!("(id: \"box-{n}\", components: [Transform(), Shape(Cube)]),"))
        .collect();
    let editor = folder.open(&many);
    let (sender, woken) = channel();
    let start = Instant::now();
    // It refuses the arguments at once.
    let mut command = Command::new(env!("CARGO_BIN_EXE_quilha-editor"));
    command.arg("--not-an-option");
    let wake = move || sender.send(()).unwrap();
    let mut playing = Playing::start(command, editor.document(), editor.language, wake).unwrap();
    woken.recv_timeout(LONG).unwrap();
    let error = playing.ended().unwrap().unwrap_err();
    for (language, code) in [
        (Language::English, "code 0x2"),
        (Language::Portuguese, "código 0x2"),
    ] {
        assert!(error.get(language).contains(code), "{error:?}");
    }
    assert!(start.elapsed() < LONG);
}

/// Even if it was killed, and so had no time to stop the game.
#[test]
fn the_game_ends_with_the_editor() {
    let folder = Folder::new("orphan");
    let editor = folder.open(WALKER);
    let text = editor.document().to_ron().unwrap();
    let mut child = steps(FOREVER)
        .arg("--play")
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    std::io::Write::write_all(&mut stdin, format!("{}\n{text}", text.len()).as_bytes()).unwrap();
    std::thread::sleep(Duration::from_secs(1));
    assert!(child.try_wait().unwrap().is_none());
    drop(stdin);
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > LONG {
            child.kill().unwrap();
            panic!("it goes on alone");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

const LIT: &str = r#"
    (id: "floor", components: [Shape(Plane)]),
    (id: "volume", components: [Transform(scale: (2.0, 2.0, 2.0)), LightVolume()]),
"#;

#[test]
fn a_bake_ends_with_the_light_or_with_the_reason() {
    match Gpu::headless() {
        Err(RenderError::NoAdapter { .. }) if std::env::var_os("QUILHA_REQUIRE_GPU").is_none() => {
            eprintln!("skipped: no GPU");
            return;
        }
        gpu => drop(gpu.unwrap()),
    }
    let folder = Folder::new("bake");
    let mut editor = folder.open(LIT);
    let (mut jobs, woken) = jobs();
    let mut bake = |editor: &mut Editor| {
        editor.perform(Edit::Bake);
        jobs.serve(editor);
        assert!(editor.is_baking());
        woken.recv_timeout(LONG).unwrap();
        jobs.collect(editor);
        assert!(!editor.is_baking());
    };
    bake(&mut editor);
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(folder.names(), ["a.light", "a.ron"]);
    let scene = folder.0.join("a.ron");
    let light = check_light(&Document::open(&scene).unwrap()).unwrap();
    assert_eq!(light, LightStatus::Current);

    // A folder is where the file should go.
    fs::remove_file(light_path(&scene)).unwrap();
    fs::create_dir_all(light_path(&scene).join("full")).unwrap();
    bake(&mut editor);
    let errors = errors(&editor);
    assert!(errors[0].contains("A luz não foi refeita"), "{errors:?}");
    assert_eq!(folder.names(), ["a.light", "a.ron"]);
}

#[test]
fn what_was_not_saved_goes_to_new_files() {
    let folder = Folder::new("recover");
    let mut editor = folder.open(WALKER);
    assert!(recover(&mut editor).is_none());
    assert_eq!(folder.names(), ["a.ron"]);

    let before = fs::read_to_string(folder.0.join("a.ron")).unwrap();
    // Also what is still being dragged.
    editor.perform(Edit::Draft {
        entity: "me".to_owned(),
        component: ComponentData::Transform(scene::Transform {
            position: [7.0, 0.0, 0.0],
            ..Default::default()
        }),
    });
    let first = recover(&mut editor).unwrap().unwrap();
    let second = recover(&mut editor).unwrap().unwrap();
    assert_eq!(first, folder.0.join("a.recuperada.ron"));
    assert_eq!(second, folder.0.join("a.recuperada-2.ron"));
    let kept = Document::open(&first).unwrap();
    assert_eq!(kept.entities(), editor.document().entities());
    assert!(kept.to_ron().unwrap().contains("7.0"));
    let after = fs::read_to_string(folder.0.join("a.ron")).unwrap();
    assert_eq!(after, before);

    // One without a file goes to the folder of the project.
    let mut editor = Editor::new(Project::open(&folder.0).unwrap());
    editor.perform(Edit::Command(scene::Command::Create {
        id: None,
        name: "Box".to_owned(),
        parent: None,
        components: Vec::new(),
    }));
    let path = recover(&mut editor).unwrap().unwrap();
    assert_eq!(path.file_name(), Some("cena.recuperada.ron".as_ref()));
    editor.language = Language::English;
    let path = recover(&mut editor).unwrap().unwrap();
    assert_eq!(path.file_name(), Some("scene.recovered.ron".as_ref()));
    assert_eq!(path.parent(), Some(Path::new(&folder.0)));
}

/// The part of the program that the editor runs, by itself.
#[test]
fn a_scene_that_did_not_come_is_explained() {
    let child = Command::new(env!("CARGO_BIN_EXE_quilha-editor"))
        .args(["--play", "--steps", "1"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!child.status.success());
    let told = String::from_utf8(child.stderr).unwrap();
    assert!(told.contains("erro: a cena a testar não chegou"), "{told}");
    assert!(
        told.contains("error: the scene to play did not come"),
        "{told}"
    );
}
