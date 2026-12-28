//! Draws a scene file with each lighting and with whole paths of light, and tells
//! how far each one is from the paths:
//!
//! `cargo run --release -p demo-model --example compare_light -- scene.ron 1024 1280x720 out/compare`
//!
//! Saves the pictures and, for each lighting, `NAME-difference.png`: gray is
//! equal, and what is brighter than the reference is brighter there, 4 times as
//! much. A last argument is the picture of a reference made before, which takes
//! most of the time.
//!
//! The numbers are of the values that a screen shows, from 0 to 255, for the whole
//! picture and without the sky.

use std::error::Error;
use std::path::Path;

use quilha_engine::App;
use quilha_engine::glam::Vec3;
use quilha_engine::render::{
    Effects, Gpu, Lighting, OffscreenTarget, Renderer, RgbaImage, Scene, Sky, View,
};
use quilha_engine::scene::{Document, SceneApp};

const AMPLIFIED: f32 = 4.0;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [scene, samples, size, folder, made_before @ ..] = arguments.as_slice() else {
        return Err(
            "usage: compare_light SCENE.ron SAMPLES WIDTHxHEIGHT FOLDER [REFERENCE.png]".into(),
        );
    };
    let samples: u32 = samples.parse()?;
    let (width, height) = size
        .split_once('x')
        .ok_or("the size must be like 1280x720")?;
    let folder = Path::new(folder);
    std::fs::create_dir_all(folder)?;

    let mut app = SceneApp::from_document("Compare", &Document::open(Path::new(scene))?);
    let gpu = Gpu::headless()?;
    let target = OffscreenTarget::new(&gpu, width.parse()?, height.parse()?)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    app.load(&gpu, &mut renderer)?;
    let View::Scene(scene) = app.view() else {
        return Err("only scenes can be compared".into());
    };

    let reference = match made_before.first() {
        Some(path) => open_as_rgba(path)?,
        None => target.capture_reference(&gpu, &mut renderer, app.view(), samples)?,
    };
    if reference.dimensions() != (width.parse()?, height.parse()?) {
        return Err("the reference has another size".into());
    }
    reference.save(folder.join("reference.png"))?;
    let only_sky = target.capture(&gpu, &mut renderer, View::Scene(&only_sky(scene)))?;

    println!(
        "{:<8} {:<8} RMSE    MAE  signed error (R G B)",
        "light", "part"
    );
    for lighting in Lighting::ALL {
        renderer.set_lighting(lighting);
        let picture = target.capture(&gpu, &mut renderer, app.view())?;
        let name = lighting.name();
        picture.save(folder.join(format!("{name}.png")))?;
        difference(&picture, &reference).save(folder.join(format!("{name}-difference.png")))?;
        for (part, has_sky) in [("all", true), ("no sky", false)] {
            let is_in = |x, y| has_sky || only_sky.get_pixel(x, y).0[..3] == [0; 3];
            let errors = Errors::new(&picture, &reference, is_in);
            let [r, g, b] = errors.signed;
            println!(
                "{name:<8} {part:<8} {:4.2}  {:5.2}  {r:+.2} {g:+.2} {b:+.2}",
                errors.root_mean_square, errors.mean
            );
        }
    }
    Ok(())
}

fn open_as_rgba(path: &str) -> Result<RgbaImage, Box<dyn Error>> {
    Ok(image::open(path)?.to_rgba8())
}

/// The same view, where everything but the sky is black.
fn only_sky(scene: &Scene) -> Scene {
    let bright = Vec3::splat(1000.0);
    Scene {
        sky: Sky {
            zenith: bright,
            horizon: Vec3::ZERO,
            ground: bright,
        },
        // Hides all that has a distance behind the horizon.
        fog: None,
        haze_distance: 1e-3,
        effects: Effects::NONE,
        ..scene.clone()
    }
}

struct Errors {
    root_mean_square: f64,
    mean: f64,
    /// Positive if the picture is brighter than the reference.
    signed: [f64; 3],
}

impl Errors {
    fn new(picture: &RgbaImage, reference: &RgbaImage, is_in: impl Fn(u32, u32) -> bool) -> Self {
        let (mut squares, mut sum, mut signed, mut count) = (0.0, 0.0, [0.0; 3], 0.0);
        for ((x, y, a), b) in picture.enumerate_pixels().zip(reference.pixels()) {
            if !is_in(x, y) {
                continue;
            }
            count += 1.0;
            for (channel, signed) in signed.iter_mut().enumerate() {
                let error = f64::from(a.0[channel]) - f64::from(b.0[channel]);
                squares += error * error;
                sum += error.abs();
                *signed += error;
            }
        }
        let count = f64::max(count, 1.0);
        Self {
            root_mean_square: (squares / count / 3.0).sqrt(),
            mean: sum / count / 3.0,
            signed: signed.map(|sum| sum / count),
        }
    }
}

fn difference(picture: &RgbaImage, reference: &RgbaImage) -> RgbaImage {
    RgbaImage::from_fn(picture.width(), picture.height(), |x, y| {
        let (a, b) = (picture.get_pixel(x, y), reference.get_pixel(x, y));
        let mut pixel = *a;
        for channel in 0..3 {
            let error = f32::from(a.0[channel]) - f32::from(b.0[channel]);
            pixel.0[channel] = (128.0 + AMPLIFIED * error).clamp(0.0, 255.0) as u8;
        }
        pixel
    })
}
