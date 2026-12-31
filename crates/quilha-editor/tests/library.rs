//! The animations: importing, downloading, seeing and giving them to a character.
//! Nothing here touches the network, and no FBX is read: that is of `quilha`.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::mpsc::channel;
use std::time::Duration;

use common::Folder;
use egui::{Key, Modifiers};
use quilha_editor::{Edit, Editor, Harness, Jobs, Level, PACKS, Request};
use quilha_engine::Project;
use quilha_engine::assets::{load_clips, write_clips};
use quilha_engine::glam::Vec3;
use quilha_engine::scene::{
    Animation, Attach, Command, ComponentData, ComponentKind, Document, Locomotion, Transform,
};

const PACK: &[u8] = include_bytes!("data/packs/quaternius-1.clip");
const FILE: &str = "characters/quaternius-1.clip";
/// Three boxes, one for each bone of the pack.
const PERSON: &[u8] = include_bytes!("data/packs/person.glb");
/// A character with the model below it, and something without any.
const SCENE: &str = r#"
    (id: "hero", name: "Hero", components: [Transform(), Walker()]),
    (id: "body", name: "Body", parent: "hero", components: [Transform(), Model(path: "../models/person.glb")]),
    (id: "hat", name: "Hat", parent: "body", components: [Transform(), Shape(Cube)]),
    (id: "boat", name: "Boat", components: [Transform(position: (-9, 0, 0)), Model(path: "../models/boat.glb")]),
    (id: "lamp", name: "Lamp", components: [Transform(position: (9, 0, 0)), PointLight()]),"#;

/// A project with a scene in a folder, so that paths have to go around.
fn project(name: &str) -> Folder {
    let folder = Folder::new(name, "models");
    fs::write(folder.0.join("models/person.glb"), PERSON).unwrap();
    fs::create_dir_all(folder.0.join("scenes")).unwrap();
    let path = folder.0.join("scenes/a.ron");
    fs::write(&path, format!("(version: 1, entities: [{SCENE}])")).unwrap();
    // In the form that the editor writes, without a question about comments.
    let text = Document::open(&path).unwrap().to_ron().unwrap();
    fs::write(&path, text).unwrap();
    folder
}

fn with_pack(folder: &Folder) {
    fs::create_dir_all(folder.0.join("characters")).unwrap();
    fs::write(folder.0.join(FILE), PACK).unwrap();
}

fn open(folder: &Folder) -> Editor {
    let mut editor = Editor::new(Project::open(&folder.0).unwrap());
    editor.perform(Edit::Open {
        path: "scenes/a.ron".to_owned(),
        discard: false,
    });
    assert_eq!(errors(&editor), 0, "{:?}", editor.notices());
    editor
}

fn errors(editor: &Editor) -> usize {
    let notices = editor.notices().iter();
    notices.filter(|it| it.level == Level::Error).count()
}

fn last(editor: &Editor) -> &str {
    let notice = editor.notices().iter().max_by_key(|notice| notice.id);
    notice.unwrap().text.get(editor.language)
}

/// The files that the window was asked to import, and where to.
fn asked(editor: &mut Editor) -> Vec<(PathBuf, PathBuf)> {
    let requests = editor.take_requests().into_iter();
    requests
        .filter_map(|request| match request {
            Request::Import { file, to } => Some((file, to)),
            _ => None,
        })
        .collect()
}

fn import(editor: &mut Editor, file: &str) {
    editor.perform(Edit::Import {
        file: PathBuf::from(file),
    });
}

fn give(editor: &mut Editor, entity: &str, clip: &str) {
    editor.perform(Edit::PlayClip {
        entity: entity.to_owned(),
        file: FILE.to_owned(),
        clip: clip.to_owned(),
    });
}

fn animation(editor: &Editor) -> Option<Animation> {
    let body = editor.document().entity("body").unwrap();
    match body.component(ComponentKind::Animation)? {
        ComponentData::Animation(animation) => Some(animation.clone()),
        _ => None,
    }
}

#[test]
fn files_are_imported_one_at_a_time() {
    let folder = project("library-queue");
    let mut editor = open(&folder);
    import(&mut editor, "notes.txt");
    assert_eq!((errors(&editor), asked(&mut editor).len()), (1, 0));

    for file in ["C:/a/Hero.FBX", "C:/a/dance.glb", "C:/a/Hero.FBX"] {
        import(&mut editor, file);
    }
    let to = folder.0.join("characters");
    let first = asked(&mut editor);
    assert_eq!(first, [(PathBuf::from("C:/a/Hero.FBX"), to.clone())]);
    assert_eq!(editor.importing(), Some(Path::new("C:/a/Hero.FBX")));
    let changes = editor.library_changes();
    editor.import_ended(Ok(()));
    assert!(last(&editor).starts_with("Hero.FBX foi importado"));
    assert!(editor.library_changes() > changes);
    let second = asked(&mut editor);
    assert_eq!(second, [(PathBuf::from("C:/a/dance.glb"), to)]);
    editor.import_ended(Ok(()));
    assert!(editor.importing().is_none() && asked(&mut editor).is_empty());
}

/// Nothing would ask for the others.
#[test]
fn all_of_the_line_is_told_when_nothing_can_import() {
    let folder = project("library-line");
    let mut editor = open(&folder);
    let mut jobs =
        Jobs::new(|| {}).with_importer(|| Err(std::io::Error::from(std::io::ErrorKind::NotFound)));
    import(&mut editor, "C:/a/hero.fbx");
    import(&mut editor, "C:/a/dance.fbx");
    jobs.serve(&mut editor);
    assert!(editor.importing().is_none() && editor.take_requests().is_empty());
    assert!(last(&editor).contains("não foi encontrado"));
}

/// Runs the import of a file with a program, to its end.
fn run_with(folder: &Folder, importer: fn() -> std::io::Result<process::Command>) -> Editor {
    let mut editor = open(folder);
    let (sender, woken) = channel();
    let jobs = Jobs::new(move || {
        let _ = sender.send(());
    });
    let mut jobs = jobs.with_importer(importer);
    import(&mut editor, "C:/a/-hero.fbx");
    assert!(!jobs.serve(&mut editor));
    woken.recv_timeout(Duration::from_secs(120)).unwrap();
    jobs.collect(&mut editor);
    assert!(editor.importing().is_none());
    editor
}

#[test]
fn an_import_that_fails_is_told() {
    let folder = project("library-fails");
    let editor = run_with(&folder, || Ok(process::Command::new("quilha-is-not-here")));
    assert!(last(&editor).contains("não foi encontrado"));
    // The editor has no such arguments, and refuses them in the same way.
    let editor = run_with(&folder, || {
        Ok(process::Command::new(env!("CARGO_BIN_EXE_quilha-editor")))
    });
    let told = last(&editor);
    assert!(told.starts_with("O arquivo não foi importado"), "{told}");
    assert!(told.contains("Detalhe: ") && !told.contains("error: "));
}

#[test]
fn a_pack_is_asked_for_once_and_only_if_it_is_not_there() {
    let folder = project("library-pack");
    let mut editor = open(&folder);
    let id = PACKS[0].id;
    for _ in 0..2 {
        editor.perform(Edit::FetchPack(id));
    }
    let requests = editor.take_requests();
    let [Request::FetchPack { pack, to }] = &requests[..] else {
        panic!("{} requests", requests.len());
    };
    assert_eq!((pack.id, to), (id, &folder.0.join(FILE)));
    assert_eq!(editor.fetching_pack(), Some(id));
    editor.pack_fetched(Ok(()));
    assert_eq!((editor.fetching_pack(), errors(&editor)), (None, 0));

    with_pack(&folder);
    editor.perform(Edit::FetchPack(id));
    assert!(editor.take_requests().is_empty());
}

#[test]
fn a_clip_goes_to_the_model_around_what_was_pointed_at() {
    let folder = project("library-give");
    with_pack(&folder);
    let mut editor = open(&folder);
    // Above, below and at the model.
    for (entity, clip) in [("hero", "Nod"), ("hat", "Walk_Loop"), ("body", "Nod")] {
        give(&mut editor, entity, clip);
        let animation = animation(&editor).unwrap();
        assert_eq!(animation.file, format!("../{FILE}"));
        assert_eq!((&*animation.clip, animation.speed), (clip, 1.0));
        assert_eq!(editor.selection(), Some("body"));
    }
    assert_eq!(errors(&editor), 0, "{:?}", editor.notices());
    for nobody in ["lamp", ""] {
        let before = errors(&editor);
        give(&mut editor, nobody, "Nod");
        assert!(last(&editor).starts_with("Uma animação precisa"));
        // Told again, it is only moved to the end.
        assert!(errors(&editor) >= before && errors(&editor) <= 1);
    }
}

#[test]
fn a_clip_goes_to_the_movement_that_its_name_tells() {
    let folder = project("library-moves");
    with_pack(&folder);
    let mut editor = open(&folder);
    editor.perform(Edit::Add {
        entity: "body".to_owned(),
        components: vec![ComponentData::Locomotion(Locomotion::default())],
    });
    give(&mut editor, "hero", "Walk_Loop");
    let moves = |editor: &Editor| {
        let body = editor.document().entity("body").unwrap();
        match body.component(ComponentKind::Locomotion) {
            Some(ComponentData::Locomotion(moves)) => moves.clone(),
            other => panic!("{other:?}"),
        }
    };
    let expected = Locomotion {
        walk: format!("../{FILE}#Walk_Loop"),
        ..Default::default()
    };
    assert_eq!(moves(&editor), expected);
    assert_eq!(errors(&editor), 0, "{:?}", editor.notices());
    give(&mut editor, "hero", "Nod");
    assert_eq!(moves(&editor), expected);
    assert!(last(&editor).contains("não diz"));
    assert!(animation(&editor).is_none());

    // A strike goes to the mouse, and what is there already stays.
    give(&mut editor, "hero", "Sword_Attack");
    give(&mut editor, "hero", "Sword_Block");
    let body = editor.document().entity("body").unwrap();
    let Some(ComponentData::Gestures(gestures)) = body.component(ComponentKind::Gestures) else {
        panic!("{:?}", editor.notices());
    };
    assert_eq!(gestures.attack, format!("../{FILE}#Sword_Attack"));
    assert_eq!(gestures.guard, format!("../{FILE}#Sword_Block"));
    assert_eq!(moves(&editor), expected);
}

fn window(folder: &Folder) -> Option<Harness> {
    common::harness(&folder.0, Some("scenes/a.ron"), (1600, 900))
}

/// At rest the field shows only the name of the clip, which is not what it holds.
#[test]
fn a_movement_is_typed_over_and_never_cut_short() {
    let folder = project("library-field");
    with_pack(&folder);
    let Some(mut editor) = window(&folder) else {
        return;
    };
    let whole = format!("../{FILE}#Walk_Loop");
    editor.editor_mut().perform(Edit::Add {
        entity: "body".to_owned(),
        components: vec![ComponentData::Locomotion(Locomotion {
            walk: whole.clone(),
            ..Default::default()
        })],
    });
    editor.settle().unwrap();
    let walk = |editor: &Harness| {
        let body = editor.editor().document().entity("body").unwrap();
        match body.component(ComponentKind::Locomotion) {
            Some(ComponentData::Locomotion(moves)) => moves.walk.clone(),
            other => panic!("{other:?}"),
        }
    };
    editor.click("hierarchy/body").unwrap();
    // Only to look.
    editor.click("inspector/Locomotion/walk").unwrap();
    editor.settle().unwrap();
    editor.press(Key::Enter, Modifiers::NONE).unwrap();
    assert_eq!(walk(&editor), whole);
    editor.click("inspector/Locomotion/walk").unwrap();
    editor.settle().unwrap();
    editor.press(Key::A, Modifiers::COMMAND).unwrap();
    let other = format!("../{FILE}#Nod");
    editor.write(&other).unwrap();
    editor.press(Key::Enter, Modifiers::NONE).unwrap();
    assert_eq!(walk(&editor), other);
}

#[test]
fn a_clip_is_seen_and_dragged_to_a_character() {
    let folder = project("library-drag");
    with_pack(&folder);
    let Some(mut editor) = window(&folder) else {
        return;
    };
    editor.click("bottom/library").unwrap();
    editor.settle().unwrap();
    // It is there already.
    assert!(editor.click("library/pack/quaternius-1").is_err());
    editor.find("library/pack/quaternius-2").unwrap();
    editor
        .drag_to("library/clip/Nod", "hierarchy/hero")
        .unwrap();
    assert_eq!(animation(editor.editor()).unwrap().clip, "Nod");
    let hero = editor.editor().document().entity("hero").unwrap();
    assert!(hero.parent.is_none(), "nothing else was moved");

    // The body is selected now.
    editor.double_click("library/clip/Walk_Loop").unwrap();
    assert_eq!(animation(editor.editor()).unwrap().clip, "Walk_Loop");
    // What has no bones to move is told so.
    editor
        .drag_to("library/clip/Nod", "hierarchy/boat")
        .unwrap();
    assert!(last(editor.editor()).starts_with("Uma animação precisa"));
    let boat = editor.editor().document().entity("boat").unwrap();
    assert!(boat.component(ComponentKind::Animation).is_none());
    editor.type_into("library/search", "walk").unwrap();
    assert!(editor.find("library/clip/Nod").is_err());
    editor.find("library/clip/Walk_Loop").unwrap();
}

#[test]
fn files_are_dropped_on_the_window_or_typed() {
    let folder = project("library-drop");
    let Some(mut editor) = window(&folder) else {
        return;
    };
    editor.drop_file(Path::new("C:/a/hero.fbx")).unwrap();
    editor.find("library/import").unwrap_err();
    editor
        .type_into("library/path", "\"C:/a/my dance.glb\"")
        .unwrap();
    let to = folder.0.join("characters");
    assert_eq!(
        asked(editor.editor_mut()),
        [(PathBuf::from("C:/a/hero.fbx"), to.clone())]
    );
    editor.editor_mut().import_ended(Ok(()));
    assert_eq!(
        asked(editor.editor_mut()),
        [(PathBuf::from("C:/a/my dance.glb"), to)]
    );
}

/// A window that never rests would keep the GPU working.
#[test]
fn the_window_rests_after_the_tab_is_closed_while_a_file_is_read() {
    let folder = project("library-rest");
    with_pack(&folder);
    let Some(mut editor) = window(&folder) else {
        return;
    };
    editor.click("bottom/library").unwrap();
    editor.click("bottom/notices").unwrap();
    editor.settle().unwrap();
    for _ in 0..600 {
        if editor.rest() == Duration::MAX {
            return;
        }
        editor.frame(Vec::new()).unwrap();
    }
    panic!("{:?}", editor.rest());
}

/// Holds the lamp by the head of the body, which bends in `Nod`, and returns where
/// it is.
fn held(editor: &mut Harness) -> Vec3 {
    editor.settle().unwrap();
    give(editor.editor_mut(), "body", "Nod");
    for command in [
        Command::Reparent {
            entity: "lamp".to_owned(),
            parent: Some("body".to_owned()),
            keep_place: false,
        },
        Command::SetComponent {
            entity: "lamp".to_owned(),
            component: ComponentData::Attach(Attach {
                bone: "Head".to_owned(),
            }),
        },
        Command::SetComponent {
            entity: "lamp".to_owned(),
            component: ComponentData::Transform(Transform {
                position: [0.3, 0.2, 0.1],
                ..Default::default()
            }),
        },
    ] {
        editor.editor_mut().perform(Edit::Command(command));
    }
    editor.settle().unwrap();
    assert_eq!(errors(editor.editor()), 0);
    let place = place(editor);
    // The head is at 1.7.
    assert!(place.distance(Vec3::new(0.3, 1.9, 0.1)) < 1e-3, "{place}");
    place
}

fn place(editor: &Harness) -> Vec3 {
    let matrix = editor.editor().preview().matrix("lamp").unwrap();
    matrix.w_axis.truncate()
}

#[test]
fn what_a_bone_holds_stays_in_place_when_it_is_let_go_of() {
    let folder = project("library-held");
    with_pack(&folder);
    let Some(mut editor) = window(&folder) else {
        return;
    };
    let before = held(&mut editor);
    let lamp = |editor: &Harness| editor.editor().document().entity("lamp").unwrap().clone();
    let now = lamp(&editor);
    let reparent = |parent: Option<&str>| {
        Edit::Command(Command::Reparent {
            entity: "lamp".to_owned(),
            parent: parent.map(str::to_owned),
            keep_place: true,
        })
    };
    for parent in [None, Some("hat"), Some("hero"), Some("boat")] {
        editor.editor_mut().perform(reparent(parent));
        editor.settle().unwrap();
        let there = lamp(&editor);
        assert_eq!(there.parent.as_deref(), parent);
        assert!(there.component(ComponentKind::Attach).is_none());
        assert!(place(&editor).distance(before) < 1e-3, "{parent:?}");
        // One step, all of it.
        editor.editor_mut().perform(Edit::Command(Command::Undo));
        assert_eq!(lamp(&editor), now);
    }
    // What is below something held goes along with the bone too.
    editor
        .editor_mut()
        .perform(Edit::Command(Command::Reparent {
            entity: "hat".to_owned(),
            parent: Some("lamp".to_owned()),
            keep_place: true,
        }));
    editor.settle().unwrap();
    let hat = editor.editor().preview().matrix("hat").unwrap();
    assert!(hat.w_axis.truncate().length() < 1e-3, "{hat}");
}

#[test]
fn the_character_that_is_selected_plays_the_clip() {
    let folder = project("library-actor");
    with_pack(&folder);
    let Some(mut editor) = window(&folder) else {
        return;
    };
    editor.click("bottom/library").unwrap();
    editor.click("library/clip/Walk_Loop").unwrap();
    editor.settle().unwrap();
    let mut pictures = |name: &str| {
        editor.dress().unwrap();
        editor.settle().unwrap();
        let image = editor.image().unwrap();
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
        fs::create_dir_all(&out).unwrap();
        image.save(out.join(name)).unwrap();
        let tile = editor.find("library/clip/Walk_Loop").unwrap();
        // Cloth is orange, and nothing else in the tile is.
        let orange = |x: u32, y: u32| {
            let [red, green, blue, _] = image.get_pixel(x, y).0;
            red > 120 && red > green + 40 && green > blue
        };
        let (left, top) = (tile.min.x as u32, tile.min.y as u32);
        let (right, bottom) = (tile.max.x as u32, tile.max.y as u32 - 26);
        let pixels = (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y)));
        let found = pixels.filter(|&(x, y)| orange(x, y)).count();
        editor.click("hierarchy/body").unwrap();
        found
    };
    assert_eq!(pictures("library-lines.png"), 0, "nobody is selected");
    let found = pictures("library-actor.png");
    assert!(found > 200, "{found}");
    // Another clip of the same character, and back.
    for clip in ["library/clip/Nod", "library/clip/Walk_Loop"] {
        editor.click(clip).unwrap();
        editor.settle().unwrap();
    }
    editor.click("hierarchy/lamp").unwrap();
    editor.click("hierarchy/body").unwrap();
    editor.settle().unwrap();
}

/// Clips are found by their names, so only the first of these ever plays.
#[test]
fn clips_of_the_same_name_do_not_take_turns() {
    let folder = project("library-twins");
    with_pack(&folder);
    let mut set = load_clips(&folder.0.join(FILE)).unwrap();
    let mut twin = set.clips[0].clone();
    // The length is that of the keys.
    let times = twin.channels.iter_mut().flat_map(|it| &mut it.times);
    times.for_each(|time| *time *= 0.5);
    set.clips.push(twin);
    fs::write(folder.0.join(FILE), write_clips(&set).unwrap()).unwrap();
    let Some(mut editor) = window(&folder) else {
        return;
    };
    editor.click("bottom/library").unwrap();
    editor.click("hierarchy/body").unwrap();
    editor.dress().unwrap();
    let mark = format!("library/clip/{}", set.clips[0].name);
    editor.click(&mark).unwrap();
    editor.settle().unwrap();
}
