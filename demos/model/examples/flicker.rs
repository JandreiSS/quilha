//! Tells how much each lighting changes from frame to frame in a window where
//! nothing moves:
//!
//! `cargo run --release -p demo-model --example flicker -- scene.ron 1280x720 out/flicker`
//!
//! After a while, measures how far each pixel goes from its average in 64 frames,
//! in the values that a screen shows, from 0 to 255. `slow` is the same after
//! averaging squares of 16 x 16 pixels, which is what makes stains seem to boil.
//! Saves the last frame and, for each lighting, `NAME-flicker.png`: the standard
//! deviation, 64 times as bright. Two more arguments are the resolution and
//! the upscaler, `own` or `dlss`.

use std::error::Error;
use std::path::Path;

use quilha_engine::App;
use quilha_engine::render::{Gpu, Lighting, OffscreenTarget, Renderer, RgbaImage};
use quilha_engine::scene::{Document, SceneApp};

const SETTLE: u32 = 240;
const MEASURED: u32 = 64;
const SQUARE: u32 = 16;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [scene, size, folder, rest @ ..] = arguments.as_slice() else {
        return Err("usage: flicker SCENE.ron WIDTHxHEIGHT FOLDER [RESOLUTION [UPSCALER]]".into());
    };
    let (width, height) = size
        .split_once('x')
        .ok_or("the size must be like 1280x720")?;
    let folder = Path::new(folder);
    std::fs::create_dir_all(folder)?;

    let mut app = SceneApp::from_document("Flicker", &Document::open(Path::new(scene))?);
    let gpu = Gpu::headless()?;
    let target = OffscreenTarget::new(&gpu, width.parse()?, height.parse()?)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    if let Some(resolution) = rest.first() {
        renderer.set_resolution(resolution.parse()?);
    }
    if let Some(upscaler) = rest.get(1) {
        renderer.set_upscaler(upscaler.parse()?);
    }
    app.load(&gpu, &mut renderer)?;

    println!("light    mean    99%     most    slow mean  slow most");
    for lighting in Lighting::ALL {
        renderer.set_lighting(lighting);
        for _ in 0..SETTLE {
            target.frame(&gpu, &mut renderer, app.view())?;
        }
        let mut frames = Vec::new();
        for _ in 0..MEASURED {
            frames.push(target.frame(&gpu, &mut renderer, app.view())?);
        }
        let name = lighting.name();
        let own = deviations(&frames, 1);
        let last = frames.last().ok_or("nothing was drawn")?;
        last.save(folder.join(format!("{name}.png")))?;
        RgbaImage::from_fn(last.width(), last.height(), |x, y| {
            let value = (own[(y * last.width() + x) as usize] * 64.0).min(255.0) as u8;
            [value, value, value, 255].into()
        })
        .save(folder.join(format!("{name}-flicker.png")))?;
        let [mean, high, most] = summary(own);
        let [slow, _, slow_most] = summary(deviations(&frames, SQUARE));
        println!("{name:<8} {mean:.3}  {high:6.3}  {most:6.2}  {slow:9.4}  {slow_most:9.3}");
    }
    Ok(())
}

/// Of the brightness of each square of pixels, row by row.
fn deviations(frames: &[RgbaImage], side: u32) -> Vec<f64> {
    let (width, height) = frames[0].dimensions();
    let (columns, rows) = (width / side, height / side);
    let mut sums = vec![[0.0; 2]; (columns * rows) as usize];
    for frame in frames {
        for (index, sums) in (0..).zip(&mut sums) {
            let (left, top) = (index % columns * side, index / columns * side);
            let mut value = 0;
            for y in top..top + side {
                for x in left..left + side {
                    let [r, g, b, _] = frame.get_pixel(x, y).0;
                    value += u32::from(r) + u32::from(g) + u32::from(b);
                }
            }
            let value = f64::from(value) / f64::from(3 * side * side);
            sums[0] += value;
            sums[1] += value * value;
        }
    }
    let count = frames.len() as f64;
    sums.iter()
        .map(|[sum, squares]| (squares / count - (sum / count).powi(2)).max(0.0).sqrt())
        .collect()
}

/// The mean, what 99% are below and the most.
fn summary(mut values: Vec<f64>) -> [f64; 3] {
    let count = values.len().max(1);
    let mean = values.iter().sum::<f64>() / count as f64;
    values.sort_by(f64::total_cmp);
    let at = |place: usize| values.get(place).copied().unwrap_or_default();
    [mean, at(count * 99 / 100), at(count - 1)]
}
