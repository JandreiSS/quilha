//! Draws the model demo without a window: checks that hold on any GPU, then a
//! comparison to reference images. Same variables as `demos/basic`:
//! `QUILHA_UPDATE_GOLDEN=1` and `QUILHA_REQUIRE_GPU=1`. `QUILHA_REQUIRE_RAYS=1` fails
//! instead of skipping when the GPU does not trace rays.

#[path = "../../../crates/quilha-render/tests/common/rays.rs"]
mod rays;

use std::path::Path;

use demo_model::ModelDemo;
use quilha_engine::render::{Gpu, Lighting, OffscreenTarget, Renderer, View};
use quilha_engine::render::{RenderError, RgbaImage};
use quilha_engine::scene::{Document, LightStatus, Model, SceneApp, check_light, check_models};
use quilha_engine::{App, CaptureLight, CaptureOptions, EngineError, Input, capture};

const SIZE: (u32, u32) = (480, 270);
/// Highest accepted average difference per channel (0 to 255).
const MAX_MEAN: f64 = 0.25;
/// A pixel counts as different when any channel moves more than this.
const PIXEL_TOLERANCE: u8 = 24;
/// Highest accepted share of different pixels.
const MAX_DIFFERENT: f64 = 0.001;

fn enabled(variable: &str) -> bool {
    std::env::var(variable).is_ok_and(|value| value == "1")
}

/// Returns `None`, with a message, when this computer has no usable GPU.
fn draw(app: &mut dyn App) -> Option<RgbaImage> {
    draw_with(app, Lighting::Baked)
}

fn draw_with(app: &mut dyn App, lighting: Lighting) -> Option<RgbaImage> {
    match capture(
        app,
        CaptureOptions {
            size: SIZE,
            frames: 1,
            light: CaptureLight::Mode(lighting),
            ..Default::default()
        },
    ) {
        Ok(image) => Some(image),
        Err(EngineError::Render(RenderError::NoAdapter { .. }))
            if !enabled("QUILHA_REQUIRE_GPU") =>
        {
            eprintln!("SKIPPED: no GPU available");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

/// Says why when this computer cannot trace rays.
fn traces_rays() -> bool {
    match Gpu::headless() {
        Ok(gpu) => rays::can_trace(gpu.no_ray_tracing()),
        Err(RenderError::NoAdapter { .. }) if !enabled("QUILHA_REQUIRE_GPU") => {
            rays::can_trace(Some("there is no GPU"))
        }
        Err(error) => panic!("{error}"),
    }
}

fn assert_golden(name: &str, image: &RgbaImage) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.png"));
    if enabled("QUILHA_UPDATE_GOLDEN") {
        image.save(&path).expect("could not save the reference");
        return;
    }
    let reference = image::open(&path)
        .unwrap_or_else(|e| {
            panic!(
                "{}: {e}. Create it with QUILHA_UPDATE_GOLDEN=1",
                path.display()
            )
        })
        .into_rgba8();
    assert_eq!(image.dimensions(), reference.dimensions());
    let (mut total, mut different) = (0_u64, 0_u32);
    for (a, b) in image.pixels().zip(reference.pixels()) {
        let channels = [0, 1, 2, 3].map(|i| a.0[i].abs_diff(b.0[i]));
        total += channels.iter().map(|&d| u64::from(d)).sum::<u64>();
        different += u32::from(channels.iter().any(|&d| d > PIXEL_TOLERANCE));
    }
    let pixels = f64::from(SIZE.0 * SIZE.1);
    let (mean, different) = (total as f64 / (pixels * 4.0), f64::from(different) / pixels);
    if mean > MAX_MEAN || different > MAX_DIFFERENT {
        let actual = path.with_extension("actual.png");
        image.save(&actual).expect("could not save the new image");
        panic!(
            "{name} changed: mean {mean:.2}, {:.2}% of pixels. Compare {} with the reference; \
             if the change is intended, run again with QUILHA_UPDATE_GOLDEN=1",
            different * 100.0,
            actual.display()
        );
    }
}

fn boat() -> ModelDemo {
    ModelDemo::boat().expect("the built-in model loads")
}

/// Color at a position given in a 1280x720 picture.
fn pixel(image: &RgbaImage, x: u32, y: u32) -> [i32; 3] {
    let [r, g, b, _] = image.get_pixel(x * SIZE.0 / 1280, y * SIZE.1 / 720).0;
    [r, g, b].map(i32::from)
}

/// Each part of the boat depends on another piece of the path from the file to
/// the screen. Holds on any GPU, unlike the reference image.
#[test]
fn every_part_of_the_boat_arrives_on_screen() {
    let Some(image) = draw(&mut boat()) else {
        return;
    };
    let [r, g, b] = pixel(&image, 672, 114);
    assert!(
        r > 180 && g > 150 && b < g - 40,
        "lantern glows: {r} {g} {b}"
    );
    // Half of the hull is a mirrored node, seen here from outside.
    let [r, g, b] = pixel(&image, 720, 524);
    assert!(r > g + 40 && g > b + 25, "wooden hull: {r} {g} {b}");
    let [r, g, b] = pixel(&image, 650, 250);
    assert!(r > 170 && r.abs_diff(b) < 40, "white sail: {r} {g} {b}");
    let [r, g, b] = pixel(&image, 590, 362);
    assert!(b > r + 60 && b > g + 40, "blue stripe: {r} {g} {b}");

    // The floor is gray and the ropes are brown.
    let net: Vec<_> = (690..720)
        .flat_map(|x| (310..410).map(move |y| (x, y)))
        .map(|(x, y)| pixel(&image, x, y))
        .collect();
    let holes = net.iter().filter(|[r, _, b]| r.abs_diff(*b) < 15).count();
    let ropes = net.iter().filter(|[r, _, b]| r - b > 20).count();
    assert!(
        holes > net.len() / 10 && ropes > net.len() / 10,
        "net with holes: {holes} holes and {ropes} ropes in {}",
        net.len()
    );
    assert_golden("model", &image);
}

/// Models and materials come from the folder of the scene, and follow their parents.
#[test]
fn scene_files_place_models() {
    for name in ["harbor", "reference", "materials"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.ron"));
        let document = Document::open(&path).expect("the scene is valid");
        check_models(&document).expect("its models load");
        let Some(image) = draw(&mut SceneApp::from_document(name, &document)) else {
            return;
        };
        assert_golden(name, &image);
    }
}

/// A closed room, lit by the light in `scenes/room.light`.
#[test]
fn the_room_shows_its_baked_light() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenes/room.ron");
    let document = Document::open(&path).expect("the scene is valid");
    let status = check_light(&document).expect("the light can be read");
    assert_eq!(
        status,
        LightStatus::Current,
        "run `quilha bake demos/model/scenes/room.ron`"
    );
    let Some(image) = draw(&mut SceneApp::from_document("room", &document)) else {
        return;
    };
    assert_golden("room", &image);
}

/// A room with probes and an open place without them. No file has their light.
#[test]
fn rays_light_scenes_the_same_every_time() {
    if !traces_rays() {
        return;
    }
    for name in ["room", "reference"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("scenes/{name}.ron"));
        let document = Document::open(&path).expect("the scene is valid");
        let [first, second] = [(); 2].map(|()| {
            let mut app = SceneApp::from_document(name, &document);
            draw_with(&mut app, Lighting::Traced).expect("there is a GPU")
        });
        assert!(first == second, "{name} changes from one shot to the next");
        assert_golden(&format!("{name}-traced"), &first);
    }
}

#[test]
fn models_can_be_removed_and_swapped_while_running() {
    let gpu = match Gpu::headless() {
        Ok(gpu) => gpu,
        Err(RenderError::NoAdapter { .. }) if !enabled("QUILHA_REQUIRE_GPU") => {
            eprintln!("SKIPPED: no GPU available");
            return;
        }
        Err(error) => panic!("{error}"),
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenes/harbor.ron");
    let document = Document::open(&path).unwrap();
    let mut app = SceneApp::from_document("Harbor", &document);
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    app.load(&gpu, &mut renderer).unwrap();
    let count = |app: &SceneApp| match app.view() {
        View::Scene(scene) => scene.meshes.len(),
        View::Triangle => panic!("a scene app shows a scene"),
    };
    let both = count(&app);
    assert!(both > 0 && both % 2 == 0, "{both}");

    let boat = app.entity("small-boat").unwrap();
    let set = |app: &mut SceneApp, path: Option<&str>| {
        let mut world = app.world_mut().entity_mut(boat);
        match path {
            Some(path) => world.insert(Model { path: path.into() }),
            None => world.remove::<Model>(),
        };
        app.update(&Input::default(), 0.016);
        count(app)
    };
    assert_eq!(set(&mut app, None), both / 2);
    assert_eq!(set(&mut app, Some("../assets/boat.glb")), both);
    assert_eq!(set(&mut app, Some("late.glb")), both / 2);
}

#[test]
fn a_missing_model_is_reported_by_entity_and_file() {
    let text = r#"(version: 1, entities: [
        (id: "ship", components: [Model(path: "missing.glb")]),
    ])"#;
    let document = Document::from_ron(text, Path::new("test.ron")).unwrap();
    let error = check_models(&document).unwrap_err().to_string();
    assert!(
        error.contains("ship") && error.contains("missing.glb"),
        "{error}"
    );
}

#[test]
fn orthographic_view_has_no_horizon() {
    let (Some(perspective), Some(orthographic)) =
        (draw(&mut boat()), draw(&mut boat().orthographic()))
    else {
        return;
    };
    let blueness = |image| {
        let [r, _, b] = pixel(image, 100, 5);
        b - r
    };
    assert!(blueness(&perspective) > 30, "sky above the horizon");
    assert!(blueness(&orthographic) < 15, "floor everywhere");
    assert_golden("model-ortho", &orthographic);
}
