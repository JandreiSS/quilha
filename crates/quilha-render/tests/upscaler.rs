//! Pictures joined by DLSS, and by Quilha where there is none.
//!
//! The ones that need it are only there with `--features dlss`, and are skipped on
//! a GPU without it, unless `QUILHA_REQUIRE_DLSS=1`.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

use glam::{Mat4, Vec3};
use quilha_render::{
    Gpu, Material, Object, OffscreenTarget, RenderError, Renderer, Resolution, RgbaImage, Scene,
    Shape, Upscaler, View,
};

const SIZE: (u32, u32) = (192, 128);

fn gpu() -> Option<Gpu> {
    match Gpu::headless() {
        Ok(gpu) => Some(gpu),
        Err(RenderError::NoAdapter { .. })
            if !std::env::var("QUILHA_REQUIRE_GPU").is_ok_and(|value| value == "1") =>
        {
            eprintln!("SKIPPED: no GPU available");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

/// A wall of small tiles of many colors, `shift` meters to the right. They are few
/// pixels wide, so whatever puts one in the wrong place shows.
fn scene(shift: f32) -> Scene {
    let tile = |(x, y): (i32, i32)| Object {
        shape: Shape::Cube,
        transform: Mat4::from_translation(Vec3::new(x as f32 * 0.4 + shift, y as f32 * 0.4, -7.0))
            * Mat4::from_rotation_z(0.3)
            * Mat4::from_scale(Vec3::splat(0.25)),
        material: Material {
            color: Vec3::new(
                (x & 3) as f32 / 3.0,
                (y & 3) as f32 / 3.0,
                ((x * 5 + y * 3) & 7) as f32 / 7.0,
            ),
            roughness: 1.0,
            ..Default::default()
        },
        key: ((x + 20) * 100 + y + 20) as u64,
        sight: Default::default(),
    };
    let places = (-16..=16).flat_map(|x| (-10..=10).map(move |y| (x, y)));
    Scene {
        objects: places.map(tile).collect(),
        ..Default::default()
    }
}

/// The last of `count` frames of tiles that move `speed` meters in each, up to 0.
fn film(gpu: &Gpu, renderer: &mut Renderer, size: (u32, u32), count: u32, speed: f32) -> RgbaImage {
    let target = OffscreenTarget::new(gpu, size.0, size.1).unwrap();
    let mut last = None;
    for left in (0..count).rev() {
        let scene = scene(-speed * left as f32);
        last = Some(target.frame(gpu, renderer, View::Scene(&scene)).unwrap());
    }
    last.unwrap()
}

/// Whatever this program was built with, a picture comes out.
#[test]
fn without_dlss_quilha_draws_the_same_as_ever() {
    let Some(gpu) = gpu() else { return };
    if gpu.no_dlss().is_none() {
        eprintln!("SKIPPED: this GPU has DLSS");
        return;
    }
    for resolution in [Resolution::Native, Resolution::Performance] {
        let [own, asked] = Upscaler::ALL.map(|upscaler| {
            let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
            renderer.set_resolution(resolution);
            renderer.set_upscaler(upscaler);
            assert_eq!(renderer.upscaler(), upscaler);
            let image = film(&gpu, &mut renderer, SIZE, 6, 0.02);
            assert_eq!(renderer.upscaler_in_use(), Upscaler::Own);
            image
        });
        assert!(own == asked, "{resolution}");
    }
}

#[cfg(feature = "dlss")]
mod dlss {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use super::*;

    /// Only one GPU of a program can use it at a time, so the tests take turns.
    static TURN: Mutex<()> = Mutex::new(());

    /// Whoever drops the turn has already dropped every renderer.
    fn gpu_with_dlss() -> Option<(MutexGuard<'static, ()>, Gpu)> {
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let gpu = gpu()?;
        let Some(reason) = gpu.no_dlss() else {
            return Some((turn, gpu));
        };
        let is_required = std::env::var("QUILHA_REQUIRE_DLSS").is_ok_and(|value| value == "1");
        assert!(!is_required, "{reason}");
        eprintln!("SKIPPED: {reason}");
        None
    }

    fn difference(a: &RgbaImage, b: &RgbaImage) -> f32 {
        let sum: u32 = a
            .iter()
            .zip(b.iter())
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum();
        sum as f32 / (a.width() * a.height() * 3) as f32
    }

    fn still(gpu: &Gpu, size: (u32, u32)) -> RgbaImage {
        let mut renderer = Renderer::new(gpu, OffscreenTarget::FORMAT);
        let target = OffscreenTarget::new(gpu, size.0, size.1).unwrap();
        target
            .capture(gpu, &mut renderer, View::Scene(&scene(0.0)))
            .unwrap()
    }

    /// A jitter or a movement with the wrong sign leaves it blurred or far away.
    #[test]
    fn it_draws_the_whole_picture_at_rest_and_in_movement() {
        let Some((_turn, gpu)) = gpu_with_dlss() else {
            return;
        };
        let whole = still(&gpu, SIZE);
        for resolution in Resolution::ALL {
            let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
            renderer.set_resolution(resolution);
            renderer.set_upscaler(Upscaler::Dlss);
            for speed in [0.0, 0.04] {
                let image = film(&gpu, &mut renderer, SIZE, 40, speed);
                assert_eq!(renderer.upscaler_in_use(), Upscaler::Dlss);
                let far = difference(&image, &whole);
                eprintln!("{resolution} at {speed}: {far}");
                assert!(far < 4.0, "{resolution} at {speed}: {far}");
            }
        }
    }

    #[test]
    fn it_follows_a_new_size_and_goes_and_comes_back() {
        let Some((_turn, gpu)) = gpu_with_dlss() else {
            return;
        };
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        renderer.set_resolution(Resolution::Quality);
        let odd = (161, 203);
        for (upscaler, size) in [
            (Upscaler::Dlss, SIZE),
            (Upscaler::Dlss, odd),
            (Upscaler::Own, odd),
            (Upscaler::Dlss, odd),
        ] {
            renderer.set_upscaler(upscaler);
            let image = film(&gpu, &mut renderer, size, 20, 0.0);
            assert_eq!(renderer.upscaler_in_use(), upscaler);
            let far = difference(&image, &still(&gpu, size));
            assert!(far < 4.0, "{upscaler} at {size:?}: {far}");
        }
        // Too small for the library: Quilha draws it, and DLSS is not given up.
        for (size, upscaler) in [((40, 64), Upscaler::Own), (SIZE, Upscaler::Dlss)] {
            film(&gpu, &mut renderer, size, 2, 0.0);
            assert_eq!(renderer.upscaler_in_use(), upscaler);
        }
    }

    /// The sizes that are drawn are ours, and the library only takes some.
    #[test]
    fn it_takes_any_size_from_the_smallest_on() {
        let Some((_turn, gpu)) = gpu_with_dlss() else {
            return;
        };
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        renderer.set_upscaler(Upscaler::Dlss);
        for resolution in Resolution::ALL {
            renderer.set_resolution(resolution);
            for size in [(64, 32), (65, 33), (131, 97), (1283, 719)] {
                film(&gpu, &mut renderer, size, 2, 0.0);
                let used = renderer.upscaler_in_use();
                assert_eq!(used, Upscaler::Dlss, "{resolution} at {size:?}");
            }
        }
    }

    #[test]
    fn a_second_gpu_goes_without_it_and_the_first_goes_on() {
        let Some((_turn, gpu)) = gpu_with_dlss() else {
            return;
        };
        let other = Gpu::headless().unwrap();
        let [mut first, mut second] = [&gpu, &other].map(|gpu| {
            let mut renderer = Renderer::new(gpu, OffscreenTarget::FORMAT);
            renderer.set_upscaler(Upscaler::Dlss);
            renderer
        });
        for _ in 0..2 {
            film(&gpu, &mut first, SIZE, 2, 0.0);
            film(&other, &mut second, SIZE, 2, 0.0);
            assert_eq!(first.upscaler_in_use(), Upscaler::Dlss);
            assert_eq!(second.upscaler_in_use(), Upscaler::Own);
        }
        // Once the first is done with it, anyone may have it.
        first.set_upscaler(Upscaler::Own);
        let mut third = Renderer::new(&other, OffscreenTarget::FORMAT);
        third.set_upscaler(Upscaler::Dlss);
        film(&other, &mut third, SIZE, 2, 0.0);
        assert_eq!(third.upscaler_in_use(), Upscaler::Dlss);
    }

    /// Whoever compares captures needs them to repeat.
    #[test]
    fn a_still_picture_never_uses_it() {
        let Some((_turn, gpu)) = gpu_with_dlss() else {
            return;
        };
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        renderer.set_upscaler(Upscaler::Dlss);
        film(&gpu, &mut renderer, SIZE, 3, 0.0);
        let target = OffscreenTarget::new(&gpu, SIZE.0, SIZE.1).unwrap();
        let image = target
            .capture(&gpu, &mut renderer, View::Scene(&scene(0.0)))
            .unwrap();
        assert!(image == still(&gpu, SIZE));
    }
}
