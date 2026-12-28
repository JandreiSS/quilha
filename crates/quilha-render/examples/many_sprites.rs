//! Measures pictures with thousands of sprites, without a window:
//!
//! `cargo run --release -p quilha-render --example many_sprites`

use std::error::Error;
use std::time::Duration;

use glam::{Mat4, Vec3};
use quilha_render::{
    Camera, Gpu, OffscreenTarget, Projection, Renderer, RgbaImage, Scene, Sprite, SpriteImageId,
    SpriteSheet, View,
};

const SIZE: (u32, u32) = (2560, 1440);
const IMAGES: usize = 4;
/// Pixels on each side of a sprite.
const SIDE: f32 = 64.0;
const WARM_UP: usize = 30;
const FRAMES: usize = 200;

/// How the images are spread.
#[derive(Clone, Copy)]
enum Mix {
    /// Each image in a layer of its own.
    Layers,
    /// All in one layer, where each sprite has another image than the last.
    Alternated,
}

fn main() -> Result<(), Box<dyn Error>> {
    let gpu = Gpu::headless()?;
    let info = gpu.info();
    println!("{} ({}), {}x{}", info.name, info.backend, SIZE.0, SIZE.1);
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    let images = (0..IMAGES)
        .map(|index| {
            let sheet = SpriteSheet {
                columns: 4,
                rows: 1,
                pixel: index % 2 == 1,
            };
            renderer.add_sprite_image(&gpu, &disc(index), sheet)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let target = OffscreenTarget::new(&gpu, SIZE.0, SIZE.1)?;

    println!("sprites  images      draws  cpu ms: median    p95  gpu ms: median    p95");
    for (count, mix) in [
        (5_000, Mix::Layers),
        (5_000, Mix::Alternated),
        (20_000, Mix::Layers),
    ] {
        let scene = scene(&images, count, mix);
        let (mut cpu, mut gpu_times) = (Vec::new(), Vec::new());
        for frame in 0..WARM_UP + FRAMES {
            let timings = target.profile(&gpu, &mut renderer, View::Scene(&scene))?;
            if frame >= WARM_UP {
                cpu.push(timings.cpu);
                gpu_times.extend(timings.gpu);
            }
        }
        let (name, draws) = match mix {
            Mix::Layers => ("in layers", IMAGES),
            Mix::Alternated => ("alternated", count),
        };
        let [cpu, gpu_times] = [cpu, gpu_times].map(summary);
        println!("{count:7}  {name:10} {draws:6}  {cpu:>21}  {gpu_times:>21}");
    }
    Ok(())
}

/// The median and what 95% of the frames stay below.
fn summary(mut times: Vec<Duration>) -> String {
    times.sort();
    let at = |part: f32| {
        let time = times.get((times.len() as f32 * part) as usize);
        time.map_or("-".to_owned(), |time| {
            format!("{:.3}", time.as_secs_f64() * 1e3)
        })
    };
    format!("{}  {}", at(0.5), at(0.95))
}

/// Four frames with a soft disc, each larger than the last.
fn disc(index: usize) -> RgbaImage {
    RgbaImage::from_fn(512, 128, |x, y| {
        let radius = 30.0 + 10.0 * (x / 128) as f32;
        let from_center = ((x % 128) as f32 - 63.5).hypot(y as f32 - 63.5);
        let alpha = ((radius - from_center) / 8.0).clamp(0.0, 1.0);
        let mut color = [90, 90, 90, (alpha * 255.0) as u8];
        color[index % 3] = 230;
        color.into()
    })
}

/// All of them in view, in a pattern that covers the picture evenly.
fn scene(images: &[SpriteImageId], count: usize, mix: Mix) -> Scene {
    let (width, height) = (SIZE.0 as f32, SIZE.1 as f32);
    let sprite = |index: usize| {
        let place = Vec3::new(
            ((index as f32 * 0.618_034).fract() - 0.5) * width,
            ((index as f32 / count as f32) - 0.5) * height,
            0.0,
        );
        let image = index % images.len();
        Sprite {
            image: images[image],
            transform: Mat4::from_translation(place)
                * Mat4::from_rotation_z(index as f32)
                * Mat4::from_scale(Vec3::splat(SIDE)),
            frame: index as u32 / 4 % 4,
            flip_x: index.is_multiple_of(3),
            color: Vec3::ONE,
            opacity: 1.0,
            glow: index.is_multiple_of(7),
            layer: match mix {
                Mix::Layers => image as f32,
                Mix::Alternated => 0.0,
            },
            order: 0.0,
        }
    };
    Scene {
        camera: Camera {
            position: Vec3::Z * 5.0,
            projection: Projection::Orthographic { height, far: 10.0 },
            ..Default::default()
        },
        sprites: (0..count).map(sprite).collect(),
        backdrop: Some(Vec3::new(0.05, 0.08, 0.12)),
        ..Default::default()
    }
}
