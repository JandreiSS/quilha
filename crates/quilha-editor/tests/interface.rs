//! What a person does with the mouse and the keyboard, by the names of the
//! controls.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

#[path = "../../quilha-render/tests/common/rays.rs"]
mod rays;

use std::fs;
use std::path::{Path, PathBuf};

use egui::{Event, Key, Modifiers, PointerButton, pos2, vec2};
use quilha_editor::{Axes, Edit, EditorError, Harness, Language, Request};
use quilha_engine::render::{
    Gpu, Lighting, OffscreenTarget, RenderError, Renderer, Upscaler, View,
};
use quilha_engine::scene::{
    Command, ComponentData, ComponentKind, DiskState, Document, FieldValue, MaterialFile, Model,
    schemas,
};

const SIZE: (u32, u32) = (1600, 900);
const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;

/// A project in a folder that is removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("quilha-interface-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("models")).unwrap();
        let boat = root().join("demos/model/assets/boat.glb");
        fs::copy(boat, folder.join("models/boat.glb")).unwrap();
        Self(folder)
    }

    fn open(&self, entities: &str) -> Option<Harness> {
        let text = format!("(version: 1, entities: [{entities}])");
        fs::write(self.0.join("a.ron"), text).unwrap();
        // In the form that the editor writes, without a question about comments.
        let text = Document::open(self.0.join("a.ron")).unwrap().to_ron();
        fs::write(self.0.join("a.ron"), text.unwrap()).unwrap();
        harness(&self.0, Some("a.ron"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Nothing without a GPU, unless the tests have to have one.
fn harness(project: &Path, scene: Option<&str>) -> Option<Harness> {
    match Harness::open(project, scene, SIZE) {
        Ok(harness) => Some(harness),
        Err(EditorError::Render(RenderError::NoAdapter { .. }))
            if std::env::var_os("QUILHA_REQUIRE_GPU").is_none() =>
        {
            eprintln!("skipped: no GPU");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

const TWO: &str = r#"(id: "box", name: "Box", components: [Transform(), Shape(Cube)]),
    (id: "ball", name: "Ball", components: [Transform(position: (3, 0, 0)), Shape(Sphere)]),"#;

fn field(editor: &Harness, entity: &str, kind: ComponentKind, name: &str) -> FieldValue {
    let record = editor.editor().document().entity(entity).unwrap();
    record.component(kind).unwrap().field(name).unwrap()
}

fn position(editor: &Harness, entity: &str) -> [f32; 3] {
    match field(editor, entity, ComponentKind::Transform, "position") {
        FieldValue::Vec3(position) => position,
        other => panic!("{other:?}"),
    }
}

fn parent(editor: &Harness, entity: &str) -> Option<String> {
    let record = editor.editor().document().entity(entity).unwrap();
    record.parent.clone()
}

fn told(editor: &Harness) -> String {
    editor.editor().told().join("\n")
}

/// How many times Ctrl+Z does something.
fn undo_steps(editor: &mut Harness) -> usize {
    let mut steps = 0;
    while editor.editor().document().can_undo() {
        editor.press(Key::Z, CTRL).unwrap();
        steps += 1;
        assert!(steps < 100, "Ctrl+Z does nothing");
    }
    steps
}

/// The view shows the same picture as a window of the engine would.
#[test]
fn the_view_is_what_the_renderer_draws() {
    let scene = "demos/model/scenes/proof-room.ron";
    let Some(mut editor) = harness(&root(), Some(scene)) else {
        return;
    };
    editor.settle().unwrap();
    let seen = editor.scene_image().unwrap().unwrap();
    let view = *editor.bench().marks().get("viewport").unwrap();
    assert_eq!(
        (view.rect.width() as u32, view.rect.height() as u32),
        (seen.width(), seen.height())
    );

    let gpu = Gpu::headless().unwrap();
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    let mut same = quilha_editor::Editor::new(quilha_engine::Project::open(&root()).unwrap());
    same.perform(Edit::Open {
        path: scene.to_owned(),
        discard: false,
    });
    while same.load(&gpu, &mut renderer).unwrap() || same.is_loading() {
        std::thread::yield_now();
    }
    let drawn = same.scene();
    let target = OffscreenTarget::new(&gpu, seen.width(), seen.height()).unwrap();
    let mut frame = None;
    for _ in 0..32 {
        frame = Some(
            target
                .frame(&gpu, &mut renderer, View::Scene(&drawn))
                .unwrap(),
        );
    }
    let frame = frame.unwrap();
    let far = |a: &[u8], b: &[u8]| {
        let pairs = a.iter().zip(b);
        pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap()
    };
    // A moving picture depends on how many frames there were, a little and only at
    // the edges, so here it is the whole that has to be the same.
    let pairs = seen.as_raw().iter().zip(frame.as_raw());
    let sum: u64 = pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    let mean = sum as f64 / seen.as_raw().len() as f64;
    println!("the moving pictures differ by {mean} on average");
    assert!(
        mean < 0.1,
        "the moving pictures differ by {mean} on average"
    );

    // The still one is the same to the last bit.
    let screen = editor.image().unwrap();
    let seen = editor.scene_image().unwrap().unwrap();
    target
        .draw_with(&gpu, |view, size| {
            renderer.render_still(&gpu, view, size, View::Scene(&drawn))
        })
        .unwrap();
    assert!(seen == target.read_image(&gpu).unwrap());

    // And it reaches the screen without a change, away from what is over it.
    let (left, top) = (view.rect.left() as u32, view.rect.top() as u32);
    for y in 60..120 {
        for x in 20..120 {
            let there = screen.get_pixel(left + x, top + y);
            let here = seen.get_pixel(x, y);
            let off = far(&there.0, &here.0);
            assert!(off <= 1, "at {x}, {y}: {there:?} and not {here:?}");
        }
    }
}

#[test]
fn the_image_is_always_the_same() {
    let image = || {
        let mut editor = harness(&root(), Some("demos/model/scenes/proof-room.ron"))?;
        editor.click("hierarchy/floor").unwrap();
        editor.settle().unwrap();
        Some(editor.image().unwrap())
    };
    let first = image();
    assert!(first == image(), "two runs gave two images");
}

/// Every component can be added, seen and changed, with nothing but what its
/// schema tells.
#[test]
fn each_field_of_each_component_has_a_control() {
    let folder = Folder::new("fields");
    fs::create_dir_all(folder.0.join("images")).unwrap();
    let image = quilha_engine::render::RgbaImage::new(8, 8);
    image.save(folder.0.join("images/ball.png")).unwrap();
    for name in ["oak", "other"] {
        let file = folder.0.join(format!("{name}.material.ron"));
        MaterialFile::default().save(&file, None).unwrap();
    }
    let Some(mut editor) = folder.open("") else {
        return;
    };
    for schema in schemas() {
        let kind: ComponentKind = *ComponentKind::ALL
            .iter()
            .find(|kind| kind.name() == schema.name)
            .unwrap();
        // One at a time: some of them can only be once in a scene.
        while !editor.editor().document().entities().is_empty() {
            let id = editor.editor().document().entities()[0].id.clone();
            editor.click(&format!("hierarchy/{id}")).unwrap();
            editor.press(Key::Delete, NONE).unwrap();
            let left = editor.editor().document().entity(&id);
            assert!(left.is_none(), "{id} is still there");
        }
        editor.click("hierarchy/create").unwrap();
        editor.type_into("create/name", "Thing").unwrap();
        if kind == ComponentKind::Attach {
            let model = Model {
                path: "models/boat.glb".to_owned(),
            };
            hold(&mut editor, ComponentData::Model(model));
        }
        if kind == ComponentKind::PlayerView {
            hold(&mut editor, ComponentKind::Walker.default_data());
        }
        for needed in needs(kind) {
            add(&mut editor, *needed);
        }
        if editor
            .editor()
            .document()
            .entity("thing")
            .unwrap()
            .component(kind)
            .is_none()
        {
            add(&mut editor, kind);
        }

        // Frames for the animation to run over.
        if kind == ComponentKind::SpriteAnimation {
            editor.type_into("inspector/Sprite/columns", "4").unwrap();
        }

        let base = format!("inspector/{kind}");
        for variant in &schema.variants {
            editor.click(&format!("{base}/variant")).unwrap();
            let choice = format!("{base}/variant/{}", variant.name);
            editor.click(&choice).unwrap();
            let record = editor.editor().document().entity("thing").unwrap();
            let now = record.component(kind).unwrap().variant();
            assert_eq!(now, Some(variant.name), "{choice}: {}", told(&editor));
        }
        for part in &schema.fields {
            let mark = format!("{base}/{}", part.name);
            let limits = (part.min, part.max);
            let expected = match field(&editor, "thing", kind, part.name) {
                FieldValue::Bool(value) => {
                    editor.click(&mark).unwrap();
                    FieldValue::Bool(!value)
                }
                FieldValue::Number(value) => {
                    let value = if part.whole {
                        value + 1.0
                    } else {
                        another(value, limits)
                    };
                    editor.type_into(&mark, &value.to_string()).unwrap();
                    FieldValue::Number(value)
                }
                FieldValue::Vec3(mut value) => {
                    let axes = if part.color {
                        ["r", "g", "b"]
                    } else {
                        ["x", "y", "z"]
                    };
                    for (axis, name) in axes.into_iter().enumerate() {
                        value[axis] = another(value[axis], limits);
                        let mark = format!("{mark}/{name}");
                        let typed = value[axis].to_string();
                        editor.type_into(&mark, &typed).unwrap();
                    }
                    if part.color {
                        editor.find(&format!("{mark}/swatch")).unwrap();
                    }
                    FieldValue::Vec3(value)
                }
                FieldValue::Text(_) => {
                    let text = match kind {
                        ComponentKind::Sprite => "images/other.png",
                        ComponentKind::Animation if part.name == "file" => "moves/other.clip",
                        ComponentKind::Locomotion | ComponentKind::Gestures => "moves/other.clip",
                        ComponentKind::Attach => "Head",
                        ComponentKind::Surface => "other.material.ron",
                        _ => "models/other.glb",
                    };
                    editor.type_into(&mark, text).unwrap();
                    FieldValue::Text(text.to_owned())
                }
                FieldValue::Map(mut parts) => {
                    editor.settle().unwrap();
                    editor.click(&format!("{mark}/sail")).unwrap();
                    let choice = format!("{mark}/sail/oak.material.ron");
                    editor.click(&choice).unwrap();
                    parts.insert("sail".to_owned(), "oak.material.ron".to_owned());
                    FieldValue::Map(parts)
                }
            };
            let now = field(&editor, "thing", kind, part.name);
            assert_eq!(now, expected, "{mark}: {}", told(&editor));
        }
        editor.click(&format!("{base}/remove")).unwrap();
        let record = editor.editor().document().entity("thing").unwrap();
        let gone = record.component(kind).is_none();
        assert!(gone, "{kind}: {}", told(&editor));
    }
}

/// Puts the thing below another, which has the model it is held to or the character
/// it follows.
fn hold(editor: &mut Harness, holder: ComponentData) {
    let editor = editor.editor_mut();
    editor.perform(Edit::Command(Command::Create {
        id: Some("holder".to_owned()),
        name: "Holder".to_owned(),
        parent: None,
        components: vec![ComponentKind::Transform.default_data(), holder],
    }));
    editor.perform(Edit::Command(Command::Reparent {
        entity: "thing".to_owned(),
        parent: Some("holder".to_owned()),
        keep_place: false,
    }));
    editor.perform(Edit::Select(Some("thing".to_owned())));
}

/// What has to be there before a component can be added.
fn needs(kind: ComponentKind) -> &'static [ComponentKind] {
    match kind {
        // A character comes along with the clips of its movement.
        ComponentKind::Animation | ComponentKind::Locomotion | ComponentKind::Gestures => {
            &[ComponentKind::Model]
        }
        ComponentKind::Body => &[ComponentKind::BoxCollider],
        // Only one that moves needs it, as the variants make it.
        ComponentKind::Body2d => &[ComponentKind::BoxCollider2d],
        ComponentKind::MeshCollider | ComponentKind::Surface => &[ComponentKind::Model],
        _ => &[],
    }
}

fn add(editor: &mut Harness, kind: ComponentKind) {
    editor.click("inspector/add").unwrap();
    editor.click(&format!("inspector/add/{kind}")).unwrap();
    if kind == ComponentKind::Model {
        let model = "inspector/add/model/models/boat.glb";
        editor.click(model).unwrap();
    }
    if kind == ComponentKind::Surface {
        let material = "inspector/add/material/oak.material.ron";
        editor.click(material).unwrap();
    }
    if matches!(kind, ComponentKind::Sprite | ComponentKind::SpriteAnimation) {
        let record = editor.editor().document().entity("thing").unwrap();
        if record.component(ComponentKind::Sprite).is_none() {
            editor.click("inspector/add/image/images/ball.png").unwrap();
        }
    }
    let record = editor.editor().document().entity("thing").unwrap();
    let there = record.component(kind).is_some();
    assert!(there, "{kind}: {}", told(editor));
}

/// Another number that fits, with a decimal that has no exact form in binary.
fn another(value: f32, (low, high): (Option<f32>, Option<f32>)) -> f32 {
    let fits = |v: &f32| low.is_none_or(|low| *v >= low) && high.is_none_or(|high| *v <= high);
    let near = [value * 0.9, 0.1, 0.7, 1.1, 5.3];
    let near = near.into_iter().filter(fits);
    near.into_iter()
        .find(|v| *v != value)
        .expect("a number that fits")
}

#[test]
fn a_number_is_typed_kept_and_dropped() {
    let folder = Folder::new("typing");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    editor.click("hierarchy/box").unwrap();
    let x = "inspector/Transform/position/x";
    editor.type_into(x, "0.1").unwrap();
    assert_eq!(position(&editor, "box"), [0.1, 0.0, 0.0]);

    // Tab keeps it too and goes to the next one, which is ready to be typed over.
    editor.click(x).unwrap();
    editor.press(Key::A, CTRL).unwrap();
    editor.write("0,2").unwrap();
    assert_eq!(position(&editor, "box")[0], 0.1, "not decided yet");
    editor.press(Key::Tab, NONE).unwrap();
    editor.write("-3.3").unwrap();
    editor.press(Key::Enter, NONE).unwrap();
    assert_eq!(position(&editor, "box"), [0.2, -3.3, 0.0]);

    // Esc forgets it, and only it: the selection stays.
    editor.click(x).unwrap();
    editor.press(Key::A, CTRL).unwrap();
    editor.write("9").unwrap();
    assert!(editor.editor().draft().is_some());
    editor.press(Key::Escape, NONE).unwrap();
    assert!(editor.editor().draft().is_none());
    assert_eq!(position(&editor, "box"), [0.2, -3.3, 0.0]);
    assert_eq!(editor.editor().selection(), Some("box"));

    // What does not fit is told next to the field, and changes nothing.
    editor
        .type_into("inspector/Transform/scale/y", "-1")
        .unwrap();
    editor.find("inspector/Transform/scale/error").unwrap();
    let scale = field(&editor, "box", ComponentKind::Transform, "scale");
    assert_eq!(scale, FieldValue::Vec3([1.0; 3]));

    assert_eq!(undo_steps(&mut editor), 3, "one for each value");
    assert_eq!(position(&editor, "box"), [0.0; 3]);
}

#[test]
fn a_number_is_dragged_in_one_step() {
    let folder = Folder::new("dragging");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    editor.click("hierarchy/box").unwrap();
    let from = editor
        .find("inspector/Transform/position/z")
        .unwrap()
        .center();
    editor.drag(from, from + vec2(50.0, 0.0), 10).unwrap();
    let [_, _, z] = position(&editor, "box");
    assert!(z > 0.2 && z < 0.6, "{z}");
    assert!(z.to_string().len() <= 5, "{z} is not what one would write");
    assert_eq!(undo_steps(&mut editor), 1);
}

#[test]
fn keys_do_nothing_else_while_typing() {
    let folder = Folder::new("keys");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    editor.click("hierarchy/box").unwrap();
    let type_keys = |editor: &mut Harness| {
        for (key, letter) in [(Key::X, "x"), (Key::R, "r"), (Key::F, "f")] {
            editor
                .frame(vec![
                    Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: NONE,
                    },
                    Event::Text(letter.to_owned()),
                ])
                .unwrap();
            editor.key(key, NONE, false).unwrap();
        }
        editor.press(Key::Delete, NONE).unwrap();
    };
    let camera = editor.editor().view.camera.position;
    for place in ["inspector/name", "hierarchy/search", "assets/search"] {
        editor.click(place).unwrap();
        type_keys(&mut editor);
        assert_eq!(editor.editor().options.axes, Axes::Object, "{place}");
        assert_eq!(editor.editor().view.camera.position, camera, "{place}");
        assert!(editor.editor().document().entity("box").is_some());
        editor.press(Key::Escape, NONE).unwrap();
    }
    // The searches are over, for the list to be whole again.
    editor.type_into("hierarchy/search", " ").unwrap();

    editor.click("hierarchy/box").unwrap();
    editor.press(Key::X, NONE).unwrap();
    assert_eq!(editor.editor().options.axes, Axes::World);
    editor.press(Key::F, NONE).unwrap();
    assert_ne!(editor.editor().view.camera.position, camera);
    editor.press(Key::D, CTRL).unwrap();
    assert_eq!(editor.editor().document().entities().len(), 3);
    editor.press(Key::Delete, NONE).unwrap();
    assert_eq!(editor.editor().document().entities().len(), 2);
    editor.press(Key::F5, NONE).unwrap();
    let asked = editor.editor_mut().take_requests();
    assert!(matches!(asked[..], [Request::Play { .. }]));
    editor.find("viewport/stop").unwrap();
}

/// W, A, S and D are of the camera while the right button is down.
#[test]
fn the_right_button_flies() {
    let folder = Folder::new("flying");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    let camera = editor.editor().view.camera;
    let center = editor.find("viewport").unwrap().center();
    editor.press(Key::X, NONE).unwrap();
    editor.frame(vec![Event::PointerMoved(center)]).unwrap();
    editor
        .button(center, PointerButton::Secondary, true)
        .unwrap();
    assert!(editor.is_looking());
    editor.key(Key::W, NONE, true).unwrap();
    for _ in 0..30 {
        let moved = Event::MouseMoved(vec2(2.0, 0.0));
        editor.frame(vec![moved]).unwrap();
    }
    editor.key(Key::W, NONE, false).unwrap();
    editor
        .button(center, PointerButton::Secondary, false)
        .unwrap();
    assert!(!editor.is_looking());
    let now = &editor.editor().view.camera;
    assert!(now.position.distance(camera.position) > 0.5);
    assert_ne!(now.yaw, camera.yaw);
    assert_eq!(editor.editor().options.axes, Axes::World);
    let stopped = now.position;
    editor.settle().unwrap();
    assert_eq!(editor.editor().view.camera.position, stopped);
}

#[test]
fn a_handle_moves_the_selection_in_one_step() {
    let folder = Folder::new("handle");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    editor.click("hierarchy/box").unwrap();
    editor.press(Key::F, NONE).unwrap();
    let from = editor.find("viewport/handle/x").unwrap().center();
    let center = editor.find("viewport").unwrap().center();
    editor.drag(from, from + (from - center), 12).unwrap();
    let [x, y, z] = position(&editor, "box");
    assert!(x > 0.1, "{x}");
    assert_eq!([y, z], [0.0, 0.0]);
    assert_eq!(undo_steps(&mut editor), 1);

    // Esc in the middle of it puts the box back.
    let from = editor.find("viewport/handle/y").unwrap().center();
    editor.frame(vec![Event::PointerMoved(from)]).unwrap();
    editor.button(from, PointerButton::Primary, true).unwrap();
    let to = from - vec2(0.0, 80.0);
    editor.slide(from, to, 6).unwrap();
    assert!(editor.editor().draft().is_some());
    editor.press(Key::Escape, NONE).unwrap();
    editor.button(to, PointerButton::Primary, false).unwrap();
    editor.frame(Vec::new()).unwrap();
    assert_eq!(position(&editor, "box"), [0.0; 3]);
    assert!(!editor.editor().document().can_undo());
    assert_eq!(editor.editor().selection(), Some("box"));
}

#[test]
fn a_click_in_the_view_selects() {
    let folder = Folder::new("pick");
    let lamp = r#"(id: "lamp", name: "Lamp", components: [
        Transform(position: (0, 2, 0)), PointLight()]),"#;
    let Some(mut editor) = folder.open(&format!("{TWO}{lamp}")) else {
        return;
    };
    editor.click("toolbar/shortcuts").unwrap();
    editor.press(Key::Escape, NONE).unwrap();
    editor.press(Key::F, NONE).unwrap();
    editor.settle().unwrap();
    editor.click("viewport/marker/lamp").unwrap();
    assert_eq!(editor.editor().selection(), Some("lamp"));
    let view = editor.find("viewport").unwrap();
    let ball = quilha_engine::glam::Vec3::new(3.0, 0.0, 0.0);
    let size = quilha_engine::glam::Vec2::new(view.width(), view.height());
    let at = editor.editor().view.project(ball, size).unwrap();
    let at = view.min + vec2(at.x, at.y);
    editor.click_at(at, PointerButton::Primary, 1).unwrap();
    assert_eq!(editor.editor().selection(), Some("ball"));
    let corner = pos2(view.left() + 30.0, view.top() + 60.0);
    editor.click_at(corner, PointerButton::Primary, 1).unwrap();
    assert_eq!(editor.editor().selection(), None);
}

#[test]
fn an_entity_is_dragged_to_another_parent() {
    let folder = Folder::new("parent");
    let entities = r#"
        (id: "table", name: "Table", components: [Transform(position: (1, 0, 0))]),
        (id: "cup", name: "Cup", components: [Transform(position: (3, 0, 0)), Shape(Cube)]),"#;
    let Some(mut editor) = folder.open(entities) else {
        return;
    };
    editor.drag_to("hierarchy/cup", "hierarchy/table").unwrap();
    assert_eq!(parent(&editor, "cup").as_deref(), Some("table"));
    // It stays where it is.
    assert_eq!(position(&editor, "cup"), [2.0, 0.0, 0.0]);

    // Not into itself.
    editor.drag_to("hierarchy/table", "hierarchy/cup").unwrap();
    assert_eq!(parent(&editor, "table"), None);

    editor.right_click("hierarchy/cup").unwrap();
    editor.click("menu/to-root").unwrap();
    assert_eq!(parent(&editor, "cup"), None);
    assert_eq!(position(&editor, "cup"), [3.0, 0.0, 0.0]);

    // And the numbers stay instead, if that is what is wanted.
    editor.click("hierarchy/keep-place").unwrap();
    editor.drag_to("hierarchy/cup", "hierarchy/table").unwrap();
    assert_eq!(parent(&editor, "cup").as_deref(), Some("table"));
    assert_eq!(position(&editor, "cup"), [3.0, 0.0, 0.0]);
}

#[test]
fn an_entity_is_renamed_in_its_place() {
    let folder = Folder::new("rename");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    let name = |editor: &Harness| {
        let record = editor.editor().document().entity("box");
        record.unwrap().name.clone()
    };
    editor.click("hierarchy/box").unwrap();
    editor.press(Key::F2, NONE).unwrap();
    editor.write("Caixão").unwrap();
    editor.press(Key::Enter, NONE).unwrap();
    assert_eq!(name(&editor), "Caixão");
    editor.double_click("hierarchy/box").unwrap();
    editor.write("Baú").unwrap();
    editor.press(Key::Escape, NONE).unwrap();
    assert_eq!(name(&editor), "Caixão");
    editor.double_click("hierarchy/box").unwrap();
    editor.write("Baú").unwrap();
    editor.press(Key::Enter, NONE).unwrap();
    assert_eq!(name(&editor), "Baú");
    editor.type_into("inspector/name", "Mesa").unwrap();
    assert_eq!(name(&editor), "Mesa");
    assert_eq!(undo_steps(&mut editor), 3);
}

/// All that it takes to make a scene from nothing and write it.
#[test]
fn a_scene_is_made_from_nothing() {
    let folder = Folder::new("scene");
    let Some(mut editor) = harness(&folder.0, None) else {
        return;
    };
    editor.click("toolbar/new").unwrap();
    editor.write("scenes/room").unwrap();
    editor.press(Key::Enter, NONE).unwrap();

    editor.click("hierarchy/create").unwrap();
    editor.type_into("create/name", "Room").unwrap();
    editor.click("hierarchy/create").unwrap();
    editor.click("create/cube").unwrap();
    editor.write("Floor").unwrap();
    editor.click("create/parent").unwrap();
    editor.click("create/parent/room").unwrap();
    editor.click("dialog/ok").unwrap();
    assert_eq!(parent(&editor, "floor").as_deref(), Some("room"));
    assert_eq!(position(&editor, "floor"), [0.0; 3]);
    editor.click("inspector/add").unwrap();
    editor.click("inspector/add/Material").unwrap();
    editor
        .type_into("inspector/Material/color/r", "0.32")
        .unwrap();

    editor.press(Key::D, CTRL).unwrap();
    assert_eq!(editor.editor().selection(), Some("floor-2"));
    editor.click("inspector/parent").unwrap();
    editor.click("inspector/parent/none").unwrap();
    assert_eq!(parent(&editor, "floor-2"), None);
    editor.press(Key::Delete, NONE).unwrap();
    assert!(editor.editor().document().entity("floor-2").is_none());

    editor.click("assets/models/boat.glb/use").unwrap();
    editor.settle().unwrap();
    let boat = editor.editor().document().entity("boat").unwrap();
    let path = boat.component(ComponentKind::Model).unwrap().field("path");
    let expected = FieldValue::Text("../models/boat.glb".to_owned());
    assert_eq!(path, Some(expected));
    assert!(editor.editor().preview().bounds("boat").is_some());

    // From the list to the picture, where it was let go.
    let from = editor.find("assets/models/boat.glb").unwrap().center();
    let view = editor.find("viewport").unwrap();
    let to = view.center() + vec2(120.0, 150.0);
    editor.drag(from, to, 8).unwrap();
    assert!(editor.editor().document().entity("boat-2").is_some());
    assert_ne!(position(&editor, "boat-2"), position(&editor, "boat"));

    editor.press(Key::S, CTRL).unwrap();
    let state = editor.editor().document().disk_state();
    assert_eq!(state, DiskState::Same, "{}", told(&editor));
    editor.click("toolbar/save-as").unwrap();
    editor.type_into("dialog/path", "scenes/other.ron").unwrap();
    let text = |name: &str| fs::read_to_string(folder.0.join("scenes").join(name)).unwrap();
    assert_eq!(text("room.ron"), text("other.ron"));
    assert!(text("room.ron").contains("0.32"));
}

#[test]
fn nothing_is_lost_without_a_question() {
    let folder = Folder::new("question");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    editor.click("hierarchy/box").unwrap();
    editor.press(Key::Delete, NONE).unwrap();
    editor.press(Key::N, CTRL).unwrap();
    editor.write("b").unwrap();
    editor.press(Key::Enter, NONE).unwrap();
    assert!(editor.editor().question().is_some(), "{}", told(&editor));
    // Keys wait for the answer.
    editor.press(Key::Z, CTRL).unwrap();
    assert!(editor.editor().document().entity("box").is_none());
    editor.click("question/no").unwrap();
    assert!(editor.editor().document().entity("ball").is_some());

    // There is a scene there already, which is told before anything is asked.
    editor.press(Key::N, CTRL).unwrap();
    editor.write("a").unwrap();
    editor.frame(Vec::new()).unwrap();
    editor.find("dialog/error").unwrap();
    let refused = editor.click("dialog/ok");
    assert!(matches!(refused, Err(EditorError::Disabled(_))));
    editor.press(Key::A, CTRL).unwrap();
    editor.write("b").unwrap();
    editor.click("dialog/ok").unwrap();
    editor.click("question/save").unwrap();
    assert!(editor.editor().document().entities().is_empty());
    let text = fs::read_to_string(folder.0.join("a.ron")).unwrap();
    assert!(!text.contains("\"box\"") && text.contains("\"ball\""));
}

#[test]
fn a_color_is_picked_above_one() {
    let folder = Folder::new("color");
    let lamp = r#"(id: "lamp", name: "Lamp", components: [
        Transform(), PointLight(color: (8, 4, 2))]),"#;
    let Some(mut editor) = folder.open(lamp) else {
        return;
    };
    let color = |editor: &Harness| match field(editor, "lamp", ComponentKind::PointLight, "color") {
        FieldValue::Vec3(color) => color,
        other => panic!("{other:?}"),
    };
    editor.click("hierarchy/lamp").unwrap();
    editor.click("inspector/PointLight/color/swatch").unwrap();
    editor
        .type_into("inspector/PointLight/color/strength", "16")
        .unwrap();
    let [r, g, b] = color(&editor);
    assert_eq!(r, 16.0);
    assert!((g - 8.0).abs() < 0.02 && (b - 4.0).abs() < 0.02, "{g} {b}");
    let area = editor.find("inspector/PointLight/color/picker").unwrap();
    let blue = area.left_top() + vec2(area.width() * 2.0 / 3.0, area.height() - 1.0);
    editor.drag(area.center(), blue, 5).unwrap();
    let [r, g, b] = color(&editor);
    assert!(b == 16.0 && r < 1.0 && g < 1.0, "{r} {g} {b}");
    editor.press(Key::Escape, NONE).unwrap();
    assert_eq!(undo_steps(&mut editor), 2);
}

/// A still editor draws nothing, and one whose panels are being resized does not
/// make a new texture for each pixel.
#[test]
fn the_picture_is_only_drawn_when_it_changes() {
    let folder = Folder::new("still");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    editor.settle().unwrap();
    let drawn = editor.bench().pictures();
    for _ in 0..20 {
        editor.frame(Vec::new()).unwrap();
    }
    assert_eq!(editor.bench().pictures(), drawn);
    // A selection is a line over the picture.
    editor.click("hierarchy/box").unwrap();
    assert_eq!(editor.bench().pictures(), drawn);

    let view = editor.find("viewport").unwrap();
    let before = editor.scene_image().unwrap().unwrap().width();
    let edge = pos2(view.right() + 1.0, view.center().y);
    editor.frame(vec![Event::PointerMoved(edge)]).unwrap();
    editor.button(edge, PointerButton::Primary, true).unwrap();
    let to = edge - vec2(100.0, 0.0);
    editor.slide(edge, to, 40).unwrap();
    let narrower = editor.find("viewport").unwrap();
    assert!(narrower.width() < view.width() - 80.0, "the panel moved");
    let during = editor.scene_image().unwrap().unwrap().width();
    assert_eq!(during, before);
    editor.button(to, PointerButton::Primary, false).unwrap();
    editor.settle().unwrap();
    let after = editor.scene_image().unwrap().unwrap().width();
    assert_eq!(after, narrower.width() as u32);
}

#[test]
fn a_missing_control_is_told_with_the_close_ones() {
    let folder = Folder::new("missing");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    let error = editor.click("toolbar/sav").unwrap_err().to_string();
    assert!(error.contains("toolbar/save-as"), "{error}");
}

/// The list of files follows the folder by itself.
#[test]
fn a_new_file_appears_in_the_list() {
    let folder = Folder::new("list");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    let mark = "assets/models/other.glb";
    let boat = folder.0.join("models/boat.glb");
    fs::copy(boat, folder.0.join("models/other.glb")).unwrap();
    assert!(editor.bench().marks().get(mark).is_none());
    // Longer than the time between two looks.
    for _ in 0..360 {
        editor.frame(Vec::new()).unwrap();
    }
    editor.settle().unwrap();
    editor.find(mark).unwrap();
}

#[test]
fn the_light_is_chosen_in_the_view_menu_and_the_editor_stops_again() {
    let folder = Folder::new("light");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    let can_trace = rays::can_trace(editor.gpu().no_ray_tracing());
    for language in Language::ALL {
        editor.editor_mut().language = language;
        editor.settle().unwrap();
        let pictures = |editor: &Harness| editor.bench().pictures();

        // As on this computer.
        let mut drawn = pictures(&editor);
        if can_trace {
            for (lighting, frames) in [(Lighting::Traced, 64), (Lighting::Baked, 32)] {
                editor.click("menubar/view/lighting").unwrap();
                editor.settle().unwrap();
                assert_eq!(editor.editor().options.lighting, lighting);
                assert_eq!(pictures(&editor) - drawn, frames, "{lighting}");
                drawn = pictures(&editor);
            }
        }

        // As on one without rays, where it is out of reach even if chosen.
        editor.editor_mut().set_no_ray_tracing(Some("no rays here"));
        let error = editor.click("menubar/view/lighting").unwrap_err();
        assert!(matches!(error, EditorError::Disabled(_)), "{error}");
        editor.press(Key::Escape, NONE).unwrap();
        editor.editor_mut().options.lighting = Lighting::Traced;
        editor.settle().unwrap();
        assert_eq!(pictures(&editor) - drawn, 32);
        assert!(!editor.bench().is_busy());
        editor.editor_mut().options.lighting = Lighting::Baked;
        editor.settle().unwrap();
        let reason = editor.gpu().no_ray_tracing().map(str::to_owned);
        editor.editor_mut().set_no_ray_tracing(reason.as_deref());
    }
}

#[test]
fn dlss_is_chosen_in_the_view_menu_and_is_out_of_reach_without_it() {
    let folder = Folder::new("dlss");
    let Some(mut editor) = folder.open(TWO) else {
        return;
    };
    // Drawing with it is for the tests of the renderer.
    editor.editor_mut().set_no_dlss(Some("no DLSS here"));
    editor.settle().unwrap();
    editor.click("menubar/view/resolution").unwrap();
    let error = editor.click("menubar/view/resolution/dlss").unwrap_err();
    assert!(matches!(error, EditorError::Disabled(_)), "{error}");
    assert_eq!(editor.editor().options.upscaler, Upscaler::Own);

    // The picture is of the renderer, which knows what to do without it.
    for upscaler in [Upscaler::Dlss, Upscaler::Own] {
        editor.press(Key::Escape, NONE).unwrap();
        editor.press(Key::Escape, NONE).unwrap();
        editor.editor_mut().set_no_dlss(None);
        editor.click("menubar/view/resolution").unwrap();
        editor.click("menubar/view/resolution/dlss").unwrap();
        assert_eq!(editor.editor().options.upscaler, upscaler);
    }
}
