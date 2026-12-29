//! Plays the recorded tour with the GPU, without a window, and compares a
//! moment of it to a reference image. Same variables as `demos/basic`:
//! `QUILHA_UPDATE_GOLDEN=1` and `QUILHA_REQUIRE_GPU=1`. `QUILHA_REQUIRE_RAYS=1` fails
//! instead of skipping when the GPU does not trace rays.

#[path = "../../../crates/quilha-render/tests/common/rays.rs"]
mod rays;

use std::path::{Path, PathBuf};

use quilha_engine::render::{Gpu, Lighting, RenderError, RgbaImage};
use quilha_engine::scene::{Document, LightStatus, check_light, check_models};
use quilha_engine::{CaptureLight, CaptureOptions, EngineError, InputScript, capture_after};

const SIZE: (u32, u32) = (480, 270);
/// A crate in the hands, its hint, and the figure waving.
const STEP: usize = 860;
/// Highest accepted average difference per channel (0 to 255).
const MAX_MEAN: f64 = 0.25;
/// A pixel counts as different when any channel moves more than this.
const PIXEL_TOLERANCE: u8 = 24;
/// Highest accepted share of different pixels.
const MAX_DIFFERENT: f64 = 0.001;

fn enabled(variable: &str) -> bool {
    std::env::var(variable).is_ok_and(|value| value == "1")
}

fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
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

/// The moment of the tour, or `None`, with a message, when this computer has no
/// usable GPU.
fn draw(document: &Document, lighting: Lighting) -> Option<RgbaImage> {
    let file = path("scripts/tour.ron");
    let text = std::fs::read_to_string(&file).expect("the tour can be read");
    let script = InputScript::from_ron(&text, &file).expect("the tour is valid");
    let mut game = demo_workshop::open(document).expect("the game starts");
    let options = CaptureOptions {
        size: SIZE,
        light: CaptureLight::Mode(lighting),
        ..Default::default()
    };
    match capture_after(&mut game, script.inputs().take(STEP), options) {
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

fn assert_golden(name: &str, image: &RgbaImage) {
    let golden = path(&format!("tests/golden/{name}.png"));
    if enabled("QUILHA_UPDATE_GOLDEN") {
        image.save(&golden).expect("could not save the reference");
        return;
    }
    let reference = image::open(&golden)
        .unwrap_or_else(|e| {
            panic!(
                "{}: {e}. Create it with QUILHA_UPDATE_GOLDEN=1",
                golden.display()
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
        let actual = golden.with_extension("actual.png");
        image.save(&actual).expect("could not save the new image");
        panic!(
            "{name} changed: mean {mean:.2}, {:.2}% of pixels. Compare {} with the \
             reference; if the change is intended, run again with QUILHA_UPDATE_GOLDEN=1",
            different * 100.0,
            actual.display()
        );
    }
}

#[test]
fn the_tour_shows_the_workshop_with_its_baked_light() {
    let document = Document::open(path("scenes/workshop.ron")).expect("the scene is valid");
    check_models(&document).expect("its models load");
    assert_eq!(
        check_light(&document).expect("the light can be read"),
        LightStatus::Current,
        "run `quilha bake demos/workshop/scenes/workshop.ron`"
    );
    if let Some(image) = draw(&document, Lighting::Baked) {
        assert_golden("workshop", &image);
    }
}

#[test]
fn rays_light_the_tour_the_same_every_time() {
    if !traces_rays() {
        return;
    }
    let document = Document::open(path("scenes/workshop.ron")).expect("the scene is valid");
    let [first, second] =
        [(); 2].map(|()| draw(&document, Lighting::Traced).expect("there is a GPU"));
    assert!(first == second, "it changes from one shot to the next");
    assert_golden("workshop-traced", &first);
}
