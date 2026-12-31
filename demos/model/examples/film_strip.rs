//! Plays a scene file from its own camera and puts pictures of it side by side,
//! for looking at how a character moves without opening a window:
//!
//! `cargo run --release -p demo-model --example film_strip -- scene.ron 12 5 320x360 6 out/walk.png`
//!
//! That is 12 pictures, 5 steps of 1/60 s apart, in 6 columns.

use std::error::Error;
use std::path::Path;

use quilha_engine::render::{Gpu, OffscreenTarget, Renderer, RgbaImage};
use quilha_engine::scene::{Document, SceneApp};
use quilha_engine::{App, Input};

/// A step of the game.
const DT: f32 = 1.0 / 60.0;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [scene, count, steps, size, columns, out] = arguments.as_slice() else {
        return Err(
            "usage: film_strip SCENE.ron PICTURES STEPS WIDTHxHEIGHT COLUMNS OUT.png".into(),
        );
    };
    let (count, steps, columns): (u32, u32, u32) =
        (count.parse()?, steps.parse()?, columns.parse()?);
    let (width, height) = size
        .split_once('x')
        .ok_or("the size must be like 320x360")?;
    let (width, height): (u32, u32) = (width.parse()?, height.parse()?);
    if count == 0 || columns == 0 {
        return Err("ask for at least 1 picture and 1 column".into());
    }

    let mut app = SceneApp::from_document("Film strip", &Document::open(Path::new(scene))?);
    let gpu = Gpu::headless()?;
    let target = OffscreenTarget::new(&gpu, width, height)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    app.load(&gpu, &mut renderer)?;
    let mut strip = RgbaImage::new(width * columns, height * count.div_ceil(columns));
    for picture in 0..count {
        for _ in 0..if picture == 0 { 0 } else { steps } {
            app.update(&Input::default(), DT);
        }
        let image = target.capture(&gpu, &mut renderer, app.view())?;
        let (left, top) = (picture % columns * width, picture / columns * height);
        for (x, y, pixel) in image.enumerate_pixels() {
            strip.put_pixel(left + x, top + y, *pixel);
        }
    }
    if let Some(folder) = Path::new(out).parent() {
        std::fs::create_dir_all(folder)?;
    }
    strip.save(out)?;
    Ok(())
}
