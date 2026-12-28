use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;

use super::*;

/// A project in a folder of its own, removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "quilha-desk-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn desk(&self) -> Desk {
        Desk::new(Project::open(&self.0).unwrap())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn value(reply: Result<Reply, String>) -> Value {
    serde_json::from_str(&reply.unwrap().json).unwrap()
}

fn cube(name: &str) -> Value {
    json!({"Create": {"name": name, "components": [{"Shape": "Cube"}]}})
}

const OTHER: &str = "(version: 1, entities: [(id: \"theirs\", components: [])])";

/// Skips only where there is no GPU and nobody asked for one.
fn drawn(reply: Result<Reply, String>) -> Option<Reply> {
    match reply {
        Err(error) if error.contains("GPU") && std::env::var("QUILHA_REQUIRE_GPU").is_err() => {
            eprintln!("SKIPPED: {error}");
            None
        }
        reply => Some(reply.unwrap()),
    }
}

#[test]
fn a_scene_is_made_saved_and_opened() {
    let folder = Folder::new();
    let mut desk = folder.desk();
    for error in [
        desk.inspect(None).unwrap_err(),
        desk.apply(vec![json!("Undo")]).unwrap_err(),
        desk.check().unwrap_err(),
        desk.save_scene(None, true).unwrap_err(),
    ] {
        assert_eq!(error, NO_SCENE);
    }
    let made = value(desk.new_scene("scenes/a.ron", false));
    assert_eq!(made["on_disk"], false);
    assert!(!folder.0.join("scenes").exists(), "nothing is written yet");

    let applied = value(desk.apply(vec![
        cube("Red Box"),
        json!({"SetComponent": {"entity": "red-box", "component": {"Material": {"roughness": 0.1}}}}),
    ]));
    assert_eq!(
        applied["done"][0],
        json!({"command": "Create", "changed": ["red-box"]})
    );
    assert_eq!(applied["modified"], true);
    // The numbers are the ones written.
    let ids = ["red-box".to_owned()];
    let shown = desk.inspect(Some(&ids)).unwrap().json;
    assert!(shown.contains("\"roughness\":0.1,"), "{shown}");
    let error = desk.inspect(Some(&["nope".to_owned()])).unwrap_err();
    assert!(error.contains("nope"), "{error}");

    assert_eq!(value(desk.save_scene(None, false))["written"], true);
    assert_eq!(value(desk.save_scene(None, false))["written"], false);
    let mut other = folder.desk();
    let opened = value(other.open_scene("scenes\\a.ron", false));
    assert_eq!(opened["path"], "scenes/a.ron");
    let tree = value(other.inspect(None));
    assert_eq!(
        tree["entities"][0]["components"],
        json!(["Shape", "Material"])
    );
    let files = value(other.list_files());
    assert_eq!(files["files"][0]["path"], "scenes/a.ron");
    assert_eq!(files["open_scene"], "scenes/a.ron");
}

#[test]
fn unsaved_changes_are_not_dropped_by_leaving() {
    let folder = Folder::new();
    folder.write("b.ron", OTHER);
    let mut desk = folder.desk();
    desk.new_scene("a.ron", false).unwrap();
    desk.apply(vec![cube("Box")]).unwrap();
    for error in [
        desk.open_scene("b.ron", false).unwrap_err(),
        desk.new_scene("c.ron", false).unwrap_err(),
    ] {
        assert!(
            error.contains("a.ron") && error.contains("discard_changes: true"),
            "{error}"
        );
    }
    // A scene that does not open leaves the one there is, even so.
    folder.write("bad.ron", "(version: 1, entities: [oops])");
    desk.open_scene("bad.ron", true).unwrap_err();
    desk.open_scene("missing.ron", true).unwrap_err();
    desk.new_scene("b.ron", true).unwrap_err();
    assert_eq!(value(desk.inspect(None))["entities"][0]["id"], "box");
    desk.open_scene("b.ron", true).unwrap();
    assert_eq!(value(desk.inspect(None))["entities"][0]["id"], "theirs");
}

#[test]
fn a_file_changed_by_someone_else_is_never_lost() {
    let folder = Folder::new();
    folder.write("a.ron", "(version: 1, entities: [])");
    let mut desk = folder.desk();
    desk.open_scene("a.ron", false).unwrap();

    // Without changes here, theirs are taken, and it is said.
    folder.write("a.ron", OTHER);
    let tree = value(desk.inspect(None));
    assert_eq!(tree["entities"][0]["id"], "theirs");
    let notes = desk.take_notes().join("\n");
    assert!(notes.contains("loaded again"), "{notes}");

    // One that cannot be read changes nothing here, and is not replaced.
    folder.write("a.ron", "half a fi");
    assert_eq!(value(desk.inspect(None))["entities"][0]["id"], "theirs");
    let notes = desk.take_notes().join("\n");
    assert!(notes.contains("cannot be opened"), "{notes}");
    desk.save_scene(None, false).unwrap_err();
    assert_eq!(folder.read("a.ron"), "half a fi");

    // With changes on both sides, both stay until someone chooses.
    folder.write("a.ron", OTHER);
    desk.inspect(None).unwrap();
    desk.apply(vec![cube("Mine")]).unwrap();
    let newer = OTHER.replace("theirs", "newer");
    folder.write("a.ron", &newer);
    desk.take_notes();
    desk.inspect(None).unwrap();
    let notes = desk.take_notes().join("\n");
    assert!(notes.contains("save_scene will refuse"), "{notes}");
    let error = desk.save_scene(None, false).unwrap_err();
    for choice in ["another path", "discard_changes: true", "overwrite: true"] {
        assert!(error.contains(choice), "{choice}: {error}");
    }
    assert_eq!(folder.read("a.ron"), newer);
    desk.save_scene(Some("mine.ron"), false).unwrap();
    assert!(folder.read("mine.ron").contains("\"mine\""));

    // It is another file for this scene now, and one that exists.
    let error = desk.save_scene(Some("a.ron"), false).unwrap_err();
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(folder.read("a.ron"), newer);
    desk.save_scene(Some("a.ron"), true).unwrap();
    assert!(folder.read("a.ron").contains("\"mine\""));

    // Gone: written again, after telling.
    fs::remove_file(folder.0.join("a.ron")).unwrap();
    desk.take_notes();
    assert_eq!(value(desk.save_scene(None, false))["written"], true);
    assert!(desk.take_notes()[0].contains("no longer on disk"));
}

#[test]
fn overwrite_puts_the_open_version_back() {
    let folder = Folder::new();
    folder.write("a.ron", OTHER);
    let mut desk = folder.desk();
    desk.open_scene("a.ron", false).unwrap();
    folder.write("a.ron", "(version: 1, entities: [])");
    assert_eq!(value(desk.save_scene(None, true))["written"], true);
    assert!(folder.read("a.ron").contains("theirs"));
}

#[test]
fn comments_are_kept_unless_there_is_something_to_save() {
    let folder = Folder::new();
    let text = format!("// Mine.\n{OTHER}");
    folder.write("a.ron", &text);
    let mut desk = folder.desk();
    desk.open_scene("a.ron", false).unwrap();
    assert!(desk.take_notes()[0].contains("comments"));
    assert_eq!(value(desk.save_scene(None, false))["written"], false);
    assert_eq!(folder.read("a.ron"), text);

    for (text, expected) in [
        ("(a: \"http://x\")", false),
        (r#"(a: "\"//", b: 1)"#, false),
        (r#"(a: "\\" /* b */)"#, true),
        ("(a: 1) // b", true),
        ("\"open", false),
        ("\"\\", false),
    ] {
        assert_eq!(has_comments(text), expected, "{text}");
    }
}

#[test]
fn a_list_is_all_or_nothing_and_every_wrong_command_is_told() {
    let folder = Folder::new();
    let mut desk = folder.desk();
    desk.new_scene("a.ron", false).unwrap();
    let error = desk
        .apply(vec![
            cube("Good"),
            json!({"Load": {"path": "b.ron"}}),
            json!({"Save": {}}),
            json!({"Delte": {"entity": "a"}}),
            json!({"SetComponent": {"entity": "a", "component": {"Material": {"colour": [1, 1, 1]}}}}),
            json!({"Undo": {}, "Redo": {}}),
            json!(3),
        ])
        .unwrap_err();
    let lines: Vec<_> = error.lines().collect();
    assert_eq!(lines.len(), 7, "{error}");
    assert!(lines[0].starts_with("commands[1]") && lines[0].contains("open_scene"));
    assert!(lines[1].starts_with("commands[2]") && lines[1].contains("save_scene"));
    assert!(lines[2].starts_with("commands[3] (Delte)") && lines[2].contains("`Delete`"));
    assert!(lines[3].contains("colour") && lines[3].contains("`color`"));
    assert!(lines[4].starts_with("commands[5]") && lines[5].starts_with("commands[6]"));
    // Also when it is not an object.
    assert!(desk.apply(vec![json!("Save")]).is_err());

    let error = desk
        .apply(vec![cube("Good"), json!({"Delete": {"entity": "god"}})])
        .unwrap_err();
    assert!(
        error.starts_with("commands[1] (Delete)") && error.contains("Did you mean \"good\"?"),
        "{error}"
    );
    assert_eq!(value(desk.inspect(None))["entities"], json!([]));
    assert!(!folder.0.join("a.ron").exists());
}

#[test]
fn lists_and_scenes_have_a_limit() {
    let folder = Folder::new();
    let mut desk = folder.desk();
    desk.new_scene("a.ron", false).unwrap();
    assert!(desk.apply(Vec::new()).is_err());
    let error = desk.apply(vec![json!("Undo"); 1001]).unwrap_err();
    assert!(error.contains("1001") && error.contains("1000"), "{error}");

    let records: Vec<String> = (0..MAX_ENTITIES)
        .map(|i| format!("(id: \"e{i}\"),"))
        .collect();
    let text = format!("(version: 1, entities: [{}])", records.concat());
    folder.write("big.ron", text);
    desk.open_scene("big.ron", false).unwrap();
    let copy = json!({"Duplicate": {"entity": "e7"}});
    let error = desk.apply(vec![copy.clone()]).unwrap_err();
    assert!(error.contains("more than 10000 entities"), "{error}");
    let applied = value(desk.apply(vec![json!({"Delete": {"entity": "e1"}}), copy]));
    assert_eq!(applied["entities"], MAX_ENTITIES);
}

#[test]
fn long_texts_are_refused_and_the_answer_has_a_limit() {
    let folder = Folder::new();
    let mut desk = folder.desk();
    desk.new_scene("a.ron", false).unwrap();
    let error = desk.apply(vec![cube(&"x".repeat(200_000))]).unwrap_err();
    assert!(error.contains("the name has 200000 characters"), "{error}");
    assert!(error.len() < 500, "{}", error.len());

    let mut commands = vec![cube("Top")];
    commands.extend(
        (0..500).map(|i| json!({"Create": {"id": format!("e{i}"), "name": "E", "parent": "top"}})),
    );
    desk.apply(commands).unwrap();
    assert_eq!(desk.take_notes(), Vec::<String>::new());
    let mut commands = vec![json!({"Duplicate": {"entity": "top"}})];
    commands.extend((0..40).map(|i| json!(if i % 2 == 0 { "Undo" } else { "Redo" })));
    let applied = value(desk.apply(commands));
    let done = applied["done"].as_array().unwrap();
    let listed = |done: &Value| done["changed"].as_array().unwrap().len();
    assert_eq!(done.len(), 41);
    assert_eq!(listed(&done[0]), 501);
    assert_eq!(done.iter().map(listed).sum::<usize>(), MAX_CHANGED);
    assert_eq!(applied["entities"], 1002);
    assert!(desk.take_notes()[0].contains("the first 10000 ids"));
}

#[test]
fn pictures_measures_and_games_have_limits() {
    let folder = Folder::new();
    folder.write("walk.ron", "(version: 1, steps: [(count: 9)])");
    folder.write("big.ron", vec![b' '; MAX_SCRIPT + 1]);
    let mut desk = folder.desk();
    desk.new_scene("a.ron", false).unwrap();
    for (width, height) in [(1921, 1080), (1920, 1081), (0, 100), (100, 0)] {
        let error = desk
            .screenshot(Some(width), Some(height), None)
            .unwrap_err();
        assert!(error.contains("1920") && error.contains("1080"), "{error}");
        desk.profile(Some(width), Some(height), None).unwrap_err();
    }
    for frames in [0, 601] {
        let error = desk.profile(None, None, Some(frames)).unwrap_err();
        assert!(error.contains("1 to 600"), "{error}");
    }
    let mut refused = |options: PlayOptions, expected: &str| {
        let error = desk.play(options).unwrap_err();
        assert!(error.contains(expected), "{expected}: {error}");
    };
    let text = |text: &str| PlayOptions {
        script: Some(text.to_owned()),
        ..Default::default()
    };
    let steps = |steps| PlayOptions {
        steps: Some(steps),
        ..Default::default()
    };
    refused(steps(0), "1 to 18000");
    refused(steps(18_001), "1 to 18000");
    refused(text("(version: 1, steps: [(count: 18001)])"), "18001 steps");
    refused(text("(version: 1, steps: [(hold: [Fly])])"), "script:1");
    // Just below the size limit, and as long as a script can be: going through
    // its steps would take hours.
    let endless = format!(
        "(version: 1, steps: [(count: 1048576, hold: [{}Fast])])",
        "Fast,".repeat(200_000)
    );
    refused(text(&endless), "1048576 steps");
    refused(text(&" ".repeat(MAX_SCRIPT + 1)), "1024 KiB");
    let file = |name: &str| PlayOptions {
        script_file: Some(name.to_owned()),
        ..Default::default()
    };
    refused(file("big.ron"), "1024 KiB");
    refused(file("../walk.ron"), "\"..\"");
    let both = PlayOptions {
        script: Some(String::new()),
        ..file("walk.ron")
    };
    refused(both, "not both");
    assert_eq!(value(desk.play(file("walk.ron")))["step"], 9);
    let longer = PlayOptions {
        steps: Some(12),
        ..file("walk.ron")
    };
    assert_eq!(value(desk.play(longer))["step"], 12);
}

#[test]
fn paths_stay_in_the_project() {
    let folder = Folder::new();
    folder.write("inside/a.ron", OTHER);
    let outside = folder.0.join("outside.ron");
    fs::write(&outside, OTHER).unwrap();
    let mut desk = Desk::new(Project::open(&folder.0.join("inside")).unwrap());
    let absolute = outside.to_string_lossy().into_owned();
    for path in ["../outside.ron", &absolute, "", ".git/a.ron", "con.ron"] {
        desk.open_scene(path, false).unwrap_err();
        desk.new_scene(path, false).unwrap_err();
    }
    desk.open_scene("a.ron", false).unwrap();
    desk.apply(vec![cube("Box")]).unwrap();
    for path in ["../outside.ron", &absolute, "a.light", "a"] {
        desk.save_scene(Some(path), true).unwrap_err();
    }
    assert_eq!(fs::read_to_string(&outside).unwrap(), OTHER);

    // A model from outside is told by check, and nothing else reads it.
    folder.write("secret.glb", "secret");
    desk.apply(vec![json!({"SetComponent": {"entity": "box",
        "component": {"Model": {"path": "../secret.glb"}}}})])
        .unwrap();
    let checked = value(desk.check());
    assert_eq!(checked["ok"], false);
    let problems = checked["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    let expected = "out of the project";
    assert!(problems[0].as_str().unwrap().contains(expected));
    for error in [
        desk.screenshot(None, None, None).unwrap_err(),
        desk.profile(None, None, None).unwrap_err(),
        desk.play(PlayOptions::default()).unwrap_err(),
        desk.bake().unwrap_err(),
    ] {
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn check_tells_every_problem_with_its_entity() {
    let folder = Folder::new();
    folder.write("broken.glb", "not a model");
    let mut desk = folder.desk();
    desk.new_scene("a.ron", false).unwrap();
    let model = |name: &str, path: &str| json!({"Create": {"name": name, "components": [{"Model": {"path": path}}]}});
    desk.apply(vec![
        model("One", "missing.glb"),
        model("Two", "broken.glb"),
    ])
    .unwrap();
    // While one may lead anywhere, the others are not read, and it is said.
    let checked = value(desk.check());
    let problems = checked["problems"].to_string();
    assert!(problems.contains("two") && !problems.contains("one"));
    assert!(desk.take_notes()[0].contains("call check again"));
    desk.apply(vec![
        json!({"Delete": {"entity": "two"}}),
        model("Three", "missing.glb"),
    ])
    .unwrap();
    let checked = value(desk.check());
    assert_eq!(checked["ok"], false);
    assert_eq!(checked["problems"].as_array().unwrap().len(), 2);
    let problems = checked["problems"].to_string();
    assert!(problems.contains("one") && problems.contains("three"));
}

#[test]
fn a_panic_keeps_the_scene_and_the_desk() {
    let folder = Folder::new();
    let mut desk = folder.desk();
    desk.new_scene("a.ron", false).unwrap();
    desk.apply(vec![cube("Box")]).unwrap();
    let error = desk
        .guarded(|desk| {
            desk.apply(vec![cube("Half done")]).unwrap();
            let _writing = desk.writing.lock().unwrap();
            panic!("on purpose");
        })
        .unwrap_err();
    assert!(error.contains("as it was before the call"), "{error}");
    let tree = value(desk.guarded(|desk| desk.inspect(None)));
    assert_eq!(tree["entities"].as_array().unwrap().len(), 1);
    assert_eq!(tree["modified"], true);
    // The lock was poisoned, and saving still works.
    desk.guarded(|desk| desk.save_scene(None, false)).unwrap();
    assert!(folder.read("a.ron").contains("\"box\""));
}

#[test]
fn only_a_light_file_is_replaced_by_bake() {
    let folder = Folder::new();
    let mut desk = folder.desk();
    desk.new_scene("a.ron", false).unwrap();
    let volume = json!({"Create": {"name": "Room", "components": [
        {"Transform": {"position": [0, 1, 0], "scale": [2, 2, 2]}},
        {"LightVolume": {"spacing": 2}},
    ]}});
    desk.apply(vec![volume]).unwrap();
    let error = desk.bake().unwrap_err();
    assert!(error.contains("save_scene first"), "{error}");
    desk.save_scene(None, false).unwrap();
    for text in ["my notes", "", "QLH"] {
        folder.write("a.light", text);
        let error = desk.bake().unwrap_err();
        assert!(error.contains("not a light file"), "{error}");
        assert_eq!(folder.read("a.light"), text);
    }

    // An old or broken one is.
    folder.write("a.light", "QLHLIGHTbroken");
    if drawn(desk.bake()).is_none() {
        return;
    }
    desk.take_notes();
    assert_eq!(
        value(desk.check()),
        json!({"ok": true, "entities": 1, "problems": []})
    );
    assert_eq!(desk.take_notes(), Vec::<String>::new());
    let lamp = json!({"SetComponent": {"entity": "room", "component": {"PointLight": {}}}});
    desk.apply(vec![lamp]).unwrap();
    desk.check().unwrap();
    assert!(desk.take_notes()[0].contains("Call save_scene and then bake"));
}

#[test]
fn a_picture_is_the_one_of_shot_and_can_be_taken_from_elsewhere() {
    let folder = Folder::new();
    let mut desk = folder.desk();
    desk.new_scene("a.ron", false).unwrap();
    desk.apply(vec![
        json!({"Create": {"name": "Box", "components": [
            {"Transform": {"position": [0, 1, 0]}}, {"Shape": "Cube"}]}}),
        json!({"Create": {"name": "Rig", "components": [
            {"Transform": {"position": [0, 1, 0], "rotation": [0, 90, 0]}}]}}),
        json!({"Create": {"name": "Eye", "parent": "rig", "components": [
            {"Transform": {"position": [0, 0, 4]}}, {"Camera": {"fov_y": 40, "exposure": 1}}]}}),
    ])
    .unwrap();
    let size = (Some(160), Some(90));
    let Some(own) = drawn(desk.screenshot(size.0, size.1, None)) else {
        return;
    };
    let own = image::load_from_memory(&own.image.unwrap())
        .unwrap()
        .to_rgba8();
    let document = &desk.open.as_ref().unwrap().document;
    let options = CaptureOptions {
        size: (160, 90),
        ..Default::default()
    };
    let shot = quilha_engine::capture(&mut SceneApp::from_document("", document), options);
    assert!(own == shot.unwrap(), "differs from `quilha shot`");

    let mut from = |position, target| {
        let view = View {
            position,
            target: Some(target),
            height: None,
        };
        let reply = desk.screenshot(size.0, size.1, Some(view)).unwrap();
        image::load_from_memory(&reply.image.unwrap())
            .unwrap()
            .to_rgba8()
    };
    // The same place, seen by its numbers in the world: +X, as the rig is turned.
    let same = from([4.0, 1.0, 0.0], [0.0, 1.0, 0.0]);
    let far = same
        .iter()
        .zip(own.iter())
        .filter(|(a, b)| a.abs_diff(**b) > 8);
    assert!(far.count() < 160 * 90 / 50);
    let above = from([0.0, 6.0, 0.0], [0.0, 1.0, 0.0]);
    assert!(above != same);
    assert_eq!(desk.open.as_ref().unwrap().document.entities().len(), 3);
    let view = View {
        position: [1.0; 3],
        target: Some([1.0; 3]),
        height: None,
    };
    let error = desk.screenshot(None, None, Some(view)).unwrap_err();
    assert!(error.contains("same point"), "{error}");
}

#[test]
fn a_view_looks_where_it_is_told() {
    let document = Document::new();
    for (target, expected) in [
        ([0.0, 0.0, -1.0], [0.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 90.0]),
        ([1.0, 0.0, 0.0], [0.0, -90.0]),
        ([0.0, 1.0, -1.0], [45.0, 0.0]),
        ([0.0, -5.0, 0.0], [-90.0, 0.0]),
    ] {
        let position = [0.0; 3];
        let view = View {
            position,
            target: Some(target),
            height: None,
        };
        let seen = seen_from(&document, view).unwrap();
        let data = seen.entities()[0].component(ComponentKind::Transform);
        let Some(ComponentData::Transform(place)) = data else {
            panic!("no place");
        };
        for (found, expected) in place.rotation.iter().zip(expected) {
            assert!((found - expected).abs() < 1e-3, "{target:?}: {place:?}");
        }
    }
}

#[test]
fn advice_for_the_terminal_becomes_advice_for_tools() {
    let folder = Folder::new();
    let mut desk = folder.desk();
    desk.new_scene("a.ron", false).unwrap();
    let error = desk
        .apply(vec![json!({"Delete": {"entity": "nothing-like-it"}})])
        .unwrap_err();
    assert!(
        error.contains("the inspect tool") && !error.contains("quilha "),
        "{error}"
    );
}
