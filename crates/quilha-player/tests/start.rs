//! A package that cannot start says why. No window is opened: the errors come
//! before it, and what would open Notepad is watched instead.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use quilha_player::{ERROR_FILE, MANIFEST_FILE, execute, is_headless};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("quilha player é {name} {}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).expect("a folder for the test");
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The exit code, the text of `erro.txt` and how many times it was shown, as
/// opened with two clicks.
fn double_click(folder: &Path) -> (u8, String, usize) {
    let mut shown = 0;
    let args = [OsString::from("game")];
    let code = execute(args, folder, false, &mut |_| shown += 1);
    let text = fs::read_to_string(folder.join(ERROR_FILE)).unwrap_or_default();
    (code, text, shown)
}

#[test]
fn a_broken_package_leaves_the_cause_in_a_file() {
    let folder = Folder::new("broken");
    let (code, text, shown) = double_click(&folder.0);
    assert_eq!((code, shown), (1, 1));
    assert!(
        text.contains(MANIFEST_FILE) && text.contains("data"),
        "{text}"
    );

    for (manifest, cause) in [
        ("(name: \"a\")", "scene"),
        ("(name: \"a\", scene: \"../x.ron\")", "../x.ron"),
        ("(name: \"a\", scene: \"gone.ron\")", "gone.ron"),
    ] {
        fs::write(folder.0.join(MANIFEST_FILE), manifest).unwrap();
        let (code, text, shown) = double_click(&folder.0);
        assert_eq!((code, shown), (1, 1), "{manifest}");
        assert!(text.contains(cause), "{manifest}: {text}");
    }
}

#[test]
fn an_image_that_cannot_be_read_stops_the_game() {
    let folder = Folder::new("images");
    let data = folder.0.join("data");
    fs::create_dir_all(&data).expect("a folder for the test");
    fs::write(
        data.join("s.ron"),
        r#"(version: 1, entities: [(id: "a", components: [Sprite(image: "ball.png")])])"#,
    )
    .unwrap();
    let manifest = "(name: \"a\", scene: \"s.ron\")";
    fs::write(folder.0.join(MANIFEST_FILE), manifest).unwrap();
    // Missing, then broken.
    for contents in [None, Some("not a picture")] {
        if let Some(contents) = contents {
            fs::write(data.join("ball.png"), contents).unwrap();
        }
        let (code, text, shown) = double_click(&folder.0);
        assert_eq!((code, shown), (1, 1), "{contents:?}");
        assert!(text.contains("ball.png"), "{text}");
    }
}

/// The exit code, what was shown and whether `erro.txt` was left.
fn start_with(folder: &Path, args: &[&str], console: bool) -> (u8, usize, bool) {
    let _ = fs::remove_file(folder.join(ERROR_FILE));
    let mut shown = 0;
    let args = ["game"].iter().chain(args).map(OsString::from);
    let code = execute(args, folder, console, &mut |_| shown += 1);
    (code, shown, folder.join(ERROR_FILE).exists())
}

#[test]
fn an_argument_that_is_not_understood_is_told_without_a_console() {
    let folder = Folder::new("arguments");
    // As a file dropped on the program.
    let dropped = ["C:/photos/a.jpg"];
    assert_eq!(start_with(&folder.0, &dropped, false), (2, 1, true));
    let text = fs::read_to_string(folder.0.join(ERROR_FILE)).unwrap();
    assert!(text.contains("a.jpg"), "{text}");
    assert_eq!(start_with(&folder.0, &dropped, true), (2, 0, false));
    for args in [
        &["--help"][..],
        &["--version"],
        &["--play", "--steps", "x"],
        &["--play=a.ron", "extra"],
    ] {
        let (_, shown, written) = start_with(&folder.0, args, false);
        assert_eq!((shown, written), (0, false), "{args:?}");
    }
    // Nor does `--play=` open anything when the game itself fails.
    assert_eq!(
        start_with(&folder.0, &["--play=a.ron"], false),
        (1, 0, false)
    );
    let headless = |arg: &str| is_headless(&[OsString::from(arg)]);
    assert!(headless("--play") && headless("--play=a.ron"));
    assert!(!headless("--player") && !headless("play"));
}

#[test]
fn without_a_window_the_cause_goes_only_to_stderr() {
    let folder = Folder::new("headless");
    let program = folder
        .0
        .join("game")
        .with_extension(std::env::consts::EXE_EXTENSION);
    fs::copy(env!("CARGO_BIN_EXE_quilha-player"), &program).unwrap();
    // The folder of the process has nothing to do with it.
    let output = Command::new(&program)
        .arg("--play")
        .current_dir(std::env::temp_dir())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains(MANIFEST_FILE), "{error}");
    assert!(!folder.0.join(ERROR_FILE).exists());
}

#[test]
fn a_package_is_played_from_its_data() {
    let folder = Folder::new("plays");
    let data = folder.0.join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(
        data.join("scene.ron"),
        r#"(version: 1, entities: [(id: "box", components: [
            Transform(position: (0.0, 2.0, 0.0)), Body(Dynamic), BoxCollider()])])"#,
    )
    .unwrap();
    let manifest = "(name: \"Jogo\", scene: \"scene.ron\")";
    fs::write(folder.0.join(MANIFEST_FILE), manifest).unwrap();
    let program = folder
        .0
        .join("game")
        .with_extension(std::env::consts::EXE_EXTENSION);
    fs::copy(env!("CARGO_BIN_EXE_quilha-player"), &program).unwrap();

    let play = |args: &[&str]| {
        let output = Command::new(&program)
            .args(args)
            .current_dir(std::env::temp_dir())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let report = play(&["--play"]);
    assert!(report.contains("\"step\": 60"), "{report}");
    assert!(play(&["--play", "--steps", "3"]).contains("\"step\": 3"));
    let script = folder.0.join("script.ron");
    fs::write(&script, "(version: 1, steps: [(count: 7)])").unwrap();
    let script = script.to_str().unwrap();
    assert!(play(&["--play", script]).contains("\"step\": 7"));
    assert!(play(&["--play", script, "--steps", "5"]).contains("\"step\": 5"));

    // A package without one of its models fails before it needs a GPU.
    fs::write(
        data.join("scene.ron"),
        r#"(version: 1, entities: [(id: "boat", components: [Model(path: "gone.glb")])])"#,
    )
    .unwrap();
    let output = Command::new(&program).arg("--play").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("gone.glb"), "{error}");
}
