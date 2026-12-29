//! Plays the recorded walk with the GPU, without a window, and compares a moment
//! of it to a reference image. Same variables as `demos/basic`:
//! `QUILHA_UPDATE_GOLDEN=1` and `QUILHA_REQUIRE_GPU=1`.

use std::path::{Path, PathBuf};

use quilha_engine::render::{RenderError, RgbaImage};
use quilha_engine::scene::Document;
use quilha_engine::{CaptureOptions, EngineError, InputScript, capture_after};

const SIZE: (u32, u32) = (480, 270);
/// The walker at the first lantern, just lit, and the light crate ahead.
const STEP: usize = 150;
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

/// The moment of the walk, or `None`, with a message, when this computer has no
/// usable GPU.
fn draw() -> Option<RgbaImage> {
    let file = path("scripts/walk.ron");
    let text = std::fs::read_to_string(&file).expect("the walk can be read");
    let script = InputScript::from_ron(&text, &file).expect("the walk is valid");
    let document = Document::open(path("scenes/grove.ron")).expect("the scene is valid");
    let mut game = demo_grove::open(&document).expect("the game starts");
    let inputs = script.inputs().take(STEP);
    let options = CaptureOptions {
        size: SIZE,
        ..Default::default()
    };
    match capture_after(&mut game, inputs, options) {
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

#[test]
fn the_walk_shows_the_grove() {
    let Some(image) = draw() else {
        return;
    };
    let golden = path("tests/golden/grove.png");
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
            "grove changed: mean {mean:.2}, {:.2}% of pixels. Compare {} with the \
             reference; if the change is intended, run again with QUILHA_UPDATE_GOLDEN=1",
            different * 100.0,
            actual.display()
        );
    }
}
