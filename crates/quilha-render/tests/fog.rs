//! Air that glows and hides, in scenes simple enough to know the answer.
//!
//! `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

use glam::{Mat4, Vec3};
use quilha_render::{
    Camera, Effects, Fog, Gpu, Light, LightKind, Material, Object, OffscreenTarget, Projection,
    RenderError, Renderer, RgbaImage, Scene, Shape, Sky, Sun, View,
};

/// Side of the images, in pixels.
const SIZE: u32 = 64;
/// Meters from the camera to the [`wall`].
const DISTANCE: f32 = 8.0;
/// Meters that fit in the picture there.
const VIEW: f32 = 6.0;
const PROJECTIONS: [Projection; 2] = [
    Projection::Perspective,
    Projection::Orthographic {
        height: VIEW,
        far: 100.0,
    },
];

struct Studio {
    gpu: Gpu,
    renderer: Renderer,
}

impl Studio {
    /// Returns `None`, with a message, when this computer has no usable GPU.
    fn new() -> Option<Self> {
        match Gpu::headless() {
            Ok(gpu) => Some(Self {
                renderer: Renderer::new(&gpu, OffscreenTarget::FORMAT),
                gpu,
            }),
            Err(RenderError::NoAdapter { .. })
                if !std::env::var("QUILHA_REQUIRE_GPU").is_ok_and(|value| value == "1") =>
            {
                eprintln!("SKIPPED: no GPU available");
                None
            }
            Err(error) => panic!("{error}"),
        }
    }

    fn still(&mut self, scene: &Scene) -> RgbaImage {
        OffscreenTarget::new(&self.gpu, SIZE, SIZE)
            .unwrap()
            .capture(&self.gpu, &mut self.renderer, View::Scene(scene))
            .unwrap()
    }

    fn frame(&mut self, scene: &Scene) -> RgbaImage {
        OffscreenTarget::new(&self.gpu, SIZE, SIZE)
            .unwrap()
            .frame(&self.gpu, &mut self.renderer, View::Scene(scene))
            .unwrap()
    }
}

/// Looks from the origin, in the dark.
fn scene(projection: Projection, objects: Vec<Object>) -> Scene {
    Scene {
        camera: Camera {
            position: Vec3::ZERO,
            fov_y: 2.0 * (VIEW / 2.0 / DISTANCE).atan(),
            projection,
            ..Default::default()
        },
        sun: Sun {
            color: Vec3::ZERO,
            ..Default::default()
        },
        sky: even(Vec3::ZERO),
        haze_distance: f32::INFINITY,
        objects,
        effects: Effects::NONE,
        ..Default::default()
    }
}

fn even(color: Vec3) -> Sky {
    Sky {
        zenith: color,
        horizon: color,
        ground: color,
    }
}

fn fog(density: f32, color: Vec3) -> Option<Fog> {
    Some(Fog {
        color,
        density,
        anisotropy: 0.0,
    })
}

/// Reflects nothing.
fn block(center: Vec3, size: Vec3, emissive: Vec3) -> Object {
    Object {
        shape: Shape::Cube,
        transform: Mat4::from_translation(center) * Mat4::from_scale(size),
        material: Material {
            color: Vec3::ZERO,
            metallic: 1.0,
            emissive,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Fills the picture.
fn wall(emissive: Vec3) -> Object {
    let center = Vec3::NEG_Z * (DISTANCE + 0.5);
    block(center, Vec3::new(40.0, 40.0, 1.0), emissive)
}

/// Of the pixels around the middle, where the look goes straight to the wall.
#[track_caller]
fn assert_same_middle(actual: &RgbaImage, expected: &RgbaImage) {
    for (x, y) in (28..36).flat_map(|x| (28..36).map(move |y| (x, y))) {
        let (actual, expected) = (actual.get_pixel(x, y), expected.get_pixel(x, y));
        let close = (0..3).all(|i| actual.0[i].abs_diff(expected.0[i]) <= 2);
        assert!(close, "({x}, {y}): {actual:?}, expected {expected:?}");
    }
}

fn brightness(image: &RgbaImage, x: u32, y: u32) -> u32 {
    image.get_pixel(x, y).0[..3]
        .iter()
        .map(|&v| u32::from(v))
        .sum()
}

/// Each meter hides the same part of what is left.
#[test]
fn fog_hides_what_is_far() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let glow = Vec3::new(0.8, 0.4, 0.2);
    for projection in PROJECTIONS {
        for density in [0.05, 0.3] {
            let mut foggy = scene(projection, vec![wall(glow)]);
            foggy.fog = fog(density, Vec3::ZERO);
            let clear = (-density * DISTANCE).exp();
            let expected = scene(projection, vec![wall(glow * clear)]);
            assert_same_middle(&studio.still(&foggy), &studio.still(&expected));
        }
    }
}

/// What the air takes away comes back with the color of the light around.
#[test]
fn fog_takes_the_color_of_the_sky() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let light = Vec3::new(0.3, 0.5, 0.9);
    let color = Vec3::new(1.0, 0.8, 0.5);
    for projection in PROJECTIONS {
        let mut last = 0;
        for density in [0.02, 0.1, 0.5] {
            let mut foggy = scene(projection, vec![wall(Vec3::ZERO)]);
            foggy.sky = even(light);
            foggy.fog = fog(density, color);
            let hidden = 1.0 - (-density * DISTANCE).exp();
            let expected = scene(projection, vec![wall(light * color * hidden)]);
            let image = studio.still(&foggy);
            assert_same_middle(&image, &studio.still(&expected));
            let now = brightness(&image, 32, 32);
            assert!(now > last, "{projection:?} {density}: {now}, before {last}");
            last = now;
        }
    }
}

#[test]
fn fog_without_density_changes_nothing() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut plain = scene(Projection::Perspective, vec![wall(Vec3::splat(0.2))]);
    plain.sky = even(Vec3::ONE);
    plain.effects = Effects::default();
    let expected = studio.still(&plain);
    let mut foggy = plain.clone();
    foggy.fog = fog(0.0, Vec3::ONE);
    // It takes the place of the haze even so.
    foggy.haze_distance = 1.0;
    assert!(studio.still(&foggy) == expected);
}

/// The sun shines down through a gap between two roofs.
fn beam(projection: Projection) -> Scene {
    let mut scene = scene(projection, vec![wall(Vec3::ZERO)]);
    for side in [-1.0, 1.0] {
        let center = Vec3::new(side * 11.0, 5.0, -DISTANCE / 2.0);
        scene
            .objects
            .push(block(center, Vec3::new(20.0, 0.5, 30.0), Vec3::ZERO));
    }
    scene.sun = Sun {
        direction: Vec3::NEG_Y,
        color: Vec3::splat(20.0),
        shadow_distance: 40.0,
    };
    scene.fog = fog(0.1, Vec3::ONE);
    scene
}

#[test]
fn air_glows_only_where_the_sun_arrives() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    // Without perspective, the gap fills the 2 meters in the middle.
    let image = studio.still(&beam(PROJECTIONS[1]));
    for y in [8, 32, 56] {
        for x in [26, 32, 38] {
            let lit = brightness(&image, x, y);
            assert!(lit > 150, "({x}, {y}): {lit}");
        }
        for x in [4, 14, 50, 60] {
            let dark = brightness(&image, x, y);
            assert!(dark < 6, "({x}, {y}): {dark}");
        }
    }
}

/// And a lamp lights the air around it, but not behind what stands before it.
#[test]
fn air_glows_around_lamps() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut lit = scene(PROJECTIONS[1], vec![wall(Vec3::ZERO)]);
    lit.lights = vec![Light {
        position: Vec3::NEG_Z * 5.0,
        color: Vec3::splat(3.0),
        range: 6.0,
        kind: LightKind::Point,
        shadows: true,
    }];
    lit.fog = fog(0.1, Vec3::ONE);
    let image = studio.still(&lit);
    let [near, middle, far] = [32, 42, 60].map(|x| brightness(&image, x, 32));
    assert!(
        near > middle && middle > far && far > 6,
        "{near} {middle} {far}"
    );

    // From top to bottom, just right of the lamp.
    let shade = block(
        Vec3::new(0.6, 0.0, -5.0),
        Vec3::new(0.1, 30.0, 30.0),
        Vec3::ZERO,
    );
    lit.objects.push(shade);
    let image = studio.still(&lit);
    let [left, right] = [16, 48].map(|x| brightness(&image, x, 32));
    assert!(left > 30 && right < 6, "{left} {right}");
}

/// Average difference per channel.
fn difference(a: &RgbaImage, b: &RgbaImage) -> f32 {
    let sum: u32 = a
        .iter()
        .zip(b.iter())
        .map(|(a, b)| u32::from(a.abs_diff(*b)))
        .sum();
    sum as f32 / (SIZE * SIZE * 3) as f32
}

/// In a window, and always the same in still pictures.
#[test]
fn fog_stands_still() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    // Without perspective, a side of the beam that every look follows exactly
    // would jump by the 2 pixels that each one of the fog covers.
    for (projection, yaw) in PROJECTIONS.into_iter().zip([0.0, 0.2]) {
        let mut scene = beam(projection);
        scene.camera.yaw = yaw;
        let still = studio.still(&scene);
        for _ in 0..40 {
            studio.frame(&scene);
        }
        let mut last = studio.frame(&scene);
        for _ in 0..16 {
            let frame = studio.frame(&scene);
            let change = difference(&last, &frame);
            assert!(change < 0.8, "{projection:?}: {change}");
            let error = difference(&frame, &still);
            assert!(error < 1.5, "{projection:?}: {error}");
            last = frame;
        }
        assert!(studio.still(&scene) == still);
    }
}
