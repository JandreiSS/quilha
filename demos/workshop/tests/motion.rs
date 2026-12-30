//! What rays light in the first moments of the tour, when the camera turns, compared
//! to the same place standing still. `QUILHA_REQUIRE_RAYS=1` fails instead of skipping
//! when the GPU does not trace rays.

#[path = "../../../crates/quilha-render/tests/common/rays.rs"]
mod rays;

use std::path::{Path, PathBuf};

use quilha_engine::render::{
    Gpu, Lighting, OffscreenTarget, RenderError, Renderer, Resolution, RgbaImage,
};
use quilha_engine::scene::Document;
use quilha_engine::{App, InputScript};

const DT: f32 = 1.0 / 60.0;
const SIZE: (u32, u32) = (1280, 720);
/// The camera looks at bricks that came into view a moment before.
const STEP: usize = 60;
/// Only the last frames are drawn.
const DRAWN: usize = 31;
/// The bricks, at the right of the picture: the corner and the size.
const BRICKS: ((u32, u32), (u32, u32)) = ((900, 60), (276, 204));
/// Side of the squares whose light is compared, in pixels.
const SQUARE: u32 = 12;

fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}

/// The GPU, or `None`, with a message, when this computer cannot trace rays.
fn gpu() -> Option<Gpu> {
    match Gpu::headless() {
        Ok(gpu) => rays::can_trace(gpu.no_ray_tracing()).then_some(gpu),
        Err(RenderError::NoAdapter { .. })
            if !std::env::var("QUILHA_REQUIRE_GPU").is_ok_and(|value| value == "1") =>
        {
            rays::can_trace(Some("there is no GPU"));
            None
        }
        Err(error) => panic!("{error}"),
    }
}

/// How much the light of the squares of the bricks changes from one picture to the
/// other. It is the standard deviation: a change of all of them is not a stain.
fn stains(a: &RgbaImage, b: &RgbaImage) -> f64 {
    let ((left, top), (width, height)) = BRICKS;
    let light = |image: &RgbaImage, column: u32, row: u32| {
        let pixels = (0..SQUARE * SQUARE).map(|index| {
            let (x, y) = (index % SQUARE, index / SQUARE);
            image.get_pixel(left + column * SQUARE + x, top + row * SQUARE + y)
        });
        let sum: u32 = pixels
            .flat_map(|pixel| pixel.0.into_iter().take(3))
            .map(u32::from)
            .sum();
        f64::from(sum) / f64::from(3 * SQUARE * SQUARE)
    };
    let changes: Vec<_> = (0..height / SQUARE)
        .flat_map(|row| (0..width / SQUARE).map(move |column| (column, row)))
        .map(|(column, row)| light(a, column, row) - light(b, column, row))
        .collect();
    let count = changes.len() as f64;
    let mean = changes.iter().sum::<f64>() / count;
    let squares: f64 = changes.iter().map(|change| (change - mean).powi(2)).sum();
    (squares / count).sqrt()
}

#[test]
fn bricks_that_come_into_view_have_no_stains() {
    let Some(gpu) = gpu() else {
        return;
    };
    let file = path("scripts/tour.ron");
    let text = std::fs::read_to_string(&file).expect("the tour can be read");
    let script = InputScript::from_ron(&text, &file).expect("the tour is valid");
    let document = Document::open(path("scenes/workshop.ron")).expect("the scene is valid");
    let target = OffscreenTarget::new(&gpu, SIZE.0, SIZE.1).expect("the GPU has the memory");
    for resolution in [Resolution::Native, Resolution::Performance] {
        let mut game = demo_workshop::open(&document).expect("the game starts");
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        renderer.set_lighting(Lighting::Traced);
        renderer.set_resolution(resolution);
        game.load(&gpu, &mut renderer).expect("the models load");
        let mut last = None;
        for (step, input) in script.inputs().take(STEP).enumerate() {
            game.update(&input, DT);
            if step + DRAWN >= STEP {
                let image = target.frame(&gpu, &mut renderer, game.view());
                last = Some(image.expect("the frame is drawn"));
            }
        }
        renderer.set_resolution(Resolution::Native);
        let still = target.capture(&gpu, &mut renderer, game.view());
        let stains = stains(
            &last.expect("there are frames"),
            &still.expect("the picture is drawn"),
        );
        println!("{resolution}: {stains}");
        assert!(stains < 2.2, "{resolution}: {stains}");
    }
}
