//! Measures the CPU time of a scene of thousands of sprites, from the entities to
//! the commands of the GPU, without a window:
//!
//! `cargo run --release -p quilha-engine --example sprite_scene`

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::time::{Duration, Instant};

use quilha_core::FIXED_DT;
use quilha_engine::render::{Gpu, OffscreenTarget, Renderer, RgbaImage};
use quilha_engine::scene::{Document, SceneApp};
use quilha_engine::{App, Input};

const SPRITES: usize = 5_000;
const IMAGES: usize = 4;
const SIZE: (u32, u32) = (2560, 1440);
/// Meters seen from bottom to top.
const HEIGHT: f32 = 22.5;
const WARM_UP: usize = 30;
const FRAMES: usize = 300;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::temp_dir().join(format!("quilha-sprites-{}", std::process::id()));
    fs::create_dir_all(&folder)?;
    let result = measure(&folder);
    fs::remove_dir_all(&folder)?;
    result
}

fn measure(folder: &std::path::Path) -> Result<(), Box<dyn Error>> {
    for index in 0..IMAGES {
        let image = RgbaImage::from_fn(256, 64, |x, _| {
            let mut color = [90, 90, 90, 255];
            color[index % 3] = 100 + (x / 64) as u8 * 40;
            color.into()
        });
        image.save(folder.join(format!("{index}.png")))?;
    }
    let file = folder.join("sprites.ron");
    fs::write(&file, scene()?)?;
    let mut app = SceneApp::from_document("Sprites", &Document::open(&file)?);

    let gpu = Gpu::headless()?;
    let info = gpu.info();
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    let target = OffscreenTarget::new(&gpu, SIZE.0, SIZE.1)?;
    app.load(&gpu, &mut renderer)?;

    let (mut extraction, mut drawing, mut both) = (Vec::new(), Vec::new(), Vec::new());
    for frame in 0..WARM_UP + FRAMES {
        let start = Instant::now();
        app.update(&Input::default(), FIXED_DT);
        let update = start.elapsed();
        let draw = target.profile(&gpu, &mut renderer, app.view())?.cpu;
        if frame >= WARM_UP {
            extraction.push(update);
            drawing.push(draw);
            both.push(update + draw);
        }
    }
    println!("{} ({}), {SPRITES} sprites", info.name, info.backend);
    println!("cpu ms      median     p95");
    for (name, times) in [("scene", extraction), ("draw", drawing), ("both", both)] {
        let [median, p95] = summary(times);
        println!("{name:8} {median:>9.3} {p95:>7.3}");
    }
    Ok(())
}

/// The median and what 95% of the frames stay below, in milliseconds.
fn summary(mut times: Vec<Duration>) -> [f64; 2] {
    times.sort();
    [50, 95].map(|percent| times[(times.len() - 1) * percent / 100].as_secs_f64() * 1e3)
}

/// All of them animated and in view, each image in a layer of its own.
fn scene() -> Result<String, std::fmt::Error> {
    let mut text = format!(
        "(version: 1, entities: [(id: \"camera\", components: [Transform(), \
         Camera2d(height: {HEIGHT})]),"
    );
    let wide = HEIGHT * SIZE.0 as f32 / SIZE.1 as f32;
    for index in 0..SPRITES {
        let x = ((index as f32 * 0.618_034).fract() - 0.5) * wide;
        let y = (index as f32 / SPRITES as f32 - 0.5) * HEIGHT;
        let image = index % IMAGES;
        write!(
            text,
            "(id: \"s{index}\", components: [Transform(position: ({x}, {y}, 0.0)), \
             Sprite(image: \"{image}.png\", columns: 4, width: 0.5, height: 0.5, \
             layer: {image}), SpriteAnimation(count: 4)]),"
        )?;
    }
    text.push_str("])");
    Ok(text)
}
