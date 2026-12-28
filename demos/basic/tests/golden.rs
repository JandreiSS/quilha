//! Draws the demos without a window and compares them to reference images.
//!
//! - `QUILHA_UPDATE_GOLDEN=1` rewrites the references.
//! - `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU.

use std::path::{Path, PathBuf};

use demo_basic::{BasicDemo, TriangleDemo};
use quilha_engine::glam::{Mat4, Vec3};
use quilha_engine::render::{Material, Object, RenderError, RgbaImage, Scene, Shape, View};
use quilha_engine::{App, CaptureOptions, EngineError, Input, capture};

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
fn draw(app: &mut dyn App, frames: u32) -> Option<RgbaImage> {
    let options = CaptureOptions {
        size: SIZE,
        frames,
        ..Default::default()
    };
    match capture(app, options) {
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

/// Mean channel difference and share of clearly different pixels.
fn difference(a: &RgbaImage, b: &RgbaImage) -> (f64, f64) {
    assert_eq!(a.dimensions(), b.dimensions());
    let (mut total, mut different) = (0_u64, 0_u32);
    for (a, b) in a.pixels().zip(b.pixels()) {
        let channels = [0, 1, 2, 3].map(|i| a.0[i].abs_diff(b.0[i]));
        total += channels.iter().map(|&d| u64::from(d)).sum::<u64>();
        different += u32::from(channels.iter().any(|&d| d > PIXEL_TOLERANCE));
    }
    let pixels = f64::from(a.width() * a.height());
    (total as f64 / (pixels * 4.0), f64::from(different) / pixels)
}

fn matches(image: &RgbaImage, reference: &RgbaImage) -> bool {
    let (mean, different) = difference(image, reference);
    mean <= MAX_MEAN && different <= MAX_DIFFERENT
}

fn golden_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.png"))
}

fn assert_golden(name: &str, image: &RgbaImage) {
    let path = golden_path(name);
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
    if !matches(image, &reference) {
        let actual = path.with_extension("actual.png");
        image.save(&actual).expect("could not save the new image");
        let (mean, different) = difference(image, &reference);
        panic!(
            "{name} changed: mean {mean:.2}, {:.2}% of pixels. Compare {} with the reference; \
             if the change is intended, run again with QUILHA_UPDATE_GOLDEN=1",
            different * 100.0,
            actual.display()
        );
    }
}

#[test]
fn triangle_has_the_right_shape_and_colors() {
    let Some(image) = draw(&mut TriangleDemo, 1) else {
        return;
    };
    let pixel = |x: f32, y: f32| {
        image
            .get_pixel((x * SIZE.0 as f32) as u32, (y * SIZE.1 as f32) as u32)
            .0
    };
    // Independent from the GPU vendor, unlike the reference images.
    let [top, left, right] = [pixel(0.5, 0.2), pixel(0.18, 0.78), pixel(0.82, 0.78)];
    assert!(top[0] > top[1] && top[0] > top[2], "{top:?}");
    assert!(left[1] > left[0] && left[1] > left[2], "{left:?}");
    assert!(right[2] > right[0] && right[2] > right[1], "{right:?}");
    for corner in [pixel(0.01, 0.01), pixel(0.99, 0.01), pixel(0.01, 0.99)] {
        assert!(corner[..3].iter().all(|&c| c < 50), "{corner:?}");
    }
    assert_golden("triangle", &image);
}

#[test]
fn demo_matches_its_reference() {
    if let Some(image) = draw(&mut BasicDemo::default(), 60) {
        assert_golden("demo", &image);
    }
}

#[test]
fn comparison_notices_a_small_movement() {
    let (Some(before), Some(after)) = (
        draw(&mut BasicDemo::default(), 60),
        draw(&mut BasicDemo::default(), 75),
    ) else {
        return;
    };
    assert!(
        !matches(&before, &after),
        "{:?}",
        difference(&before, &after)
    );
}

/// A scene made for a test, outside the demo.
struct Fixture(Scene);

impl App for Fixture {
    fn title(&self) -> &str {
        "fixture"
    }

    fn update(&mut self, _input: &Input, _dt: f32) {}

    fn view(&self) -> View<'_> {
        View::Scene(&self.0)
    }
}

fn brightness(image: &RgbaImage, x: u32, y: u32) -> u32 {
    image.get_pixel(x, y).0[..3]
        .iter()
        .map(|&c| u32::from(c))
        .sum()
}

/// The demo never looks at the sun, so it cannot notice a mirrored sky.
#[test]
fn sun_appears_where_its_light_comes_from() {
    // Far away too: the direction must not lose precision with the position.
    for position in [Vec3::ZERO, Vec3::new(20_000.0, 50.0, -20_000.0)] {
        let mut scene = Scene::default();
        scene.sun.direction = Vec3::new(0.7, -0.3, 0.5);
        scene.camera.position = position;
        let toward_sun = scene.sun.direction.normalize() * -100.0;
        scene.camera = scene.camera.look_at(position + toward_sun);
        let Some(image) = draw(&mut Fixture(scene), 1) else {
            return;
        };
        let max = (0..SIZE.0)
            .flat_map(|x| (0..SIZE.1).map(move |y| (x, y)))
            .map(|(x, y)| brightness(&image, x, y))
            .max()
            .unwrap();
        let brightest: Vec<_> = (0..SIZE.0)
            .flat_map(|x| (0..SIZE.1).map(move |y| (x, y)))
            .filter(|&(x, y)| brightness(&image, x, y) + 6 >= max)
            .collect();
        let count = brightest.len() as f64;
        let center = brightest.iter().fold((0.0, 0.0), |sum, &(x, y)| {
            (sum.0 + f64::from(x) / count, sum.1 + f64::from(y) / count)
        });
        assert!(count < 2000.0, "no distinct sun: {count} pixels");
        assert!(
            (center.0 - f64::from(SIZE.0) / 2.0).abs() < 2.0
                && (center.1 - f64::from(SIZE.1) / 2.0).abs() < 2.0,
            "{position}: sun at {center:?}"
        );
    }
}

/// Seen from above, a flattened sphere is nearly flat, so light from above
/// must be nearly even. Transforming normals like positions breaks this.
#[test]
fn normals_follow_non_uniform_scale() {
    let mut scene = Scene::default();
    scene.sun.direction = Vec3::NEG_Y;
    scene.camera.position = Vec3::new(0.0, 3.0, 0.0);
    scene.camera = scene.camera.look_at(Vec3::ZERO);
    scene.objects.push(Object {
        shape: Shape::Sphere,
        transform: Mat4::from_scale(Vec3::new(1.0, 0.1, 1.0)),
        material: Material {
            roughness: 1.0,
            ..Default::default()
        },
        ..Default::default()
    });
    let Some(image) = draw(&mut Fixture(scene), 1) else {
        return;
    };
    let (x, y) = (SIZE.0 / 2, SIZE.1 / 2);
    let [center, side] = [brightness(&image, x, y), brightness(&image, x + 27, y)];
    assert!(center.abs_diff(side) < 20, "center {center}, side {side}");
}
