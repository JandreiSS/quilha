//! Pictures made of whole paths of light, where the right answer is known.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

#[path = "common/rays.rs"]
mod rays;

use glam::{Mat4, Vec3};
use quilha_render::{
    Camera, Effects, Gpu, Material, Object, OffscreenTarget, RenderError, Renderer, RgbaImage,
    Scene, Shape, Sky, Sun, View,
};

use rays::can_trace;

const SIZE: u32 = 96;

struct Studio {
    gpu: Gpu,
    renderer: Renderer,
    target: OffscreenTarget,
}

impl Studio {
    fn new() -> Option<Self> {
        let required = std::env::var("QUILHA_REQUIRE_GPU").is_ok_and(|value| value == "1");
        let gpu = match Gpu::headless() {
            Err(RenderError::NoAdapter { .. }) if !required => {
                can_trace(Some("there is no GPU"));
                return None;
            }
            opened => opened.unwrap(),
        };
        if !can_trace(gpu.no_ray_tracing()) {
            return None;
        }
        Some(Self {
            renderer: Renderer::new(&gpu, OffscreenTarget::FORMAT),
            target: OffscreenTarget::new(&gpu, SIZE, SIZE).unwrap(),
            gpu,
        })
    }

    fn reference(&mut self, scene: &Scene, samples: u32) -> RgbaImage {
        let view = View::Scene(scene);
        self.target
            .capture_reference(&self.gpu, &mut self.renderer, view, samples)
            .unwrap()
    }
}

/// Without a sun, under the same light from everywhere.
fn under(light: f32) -> Scene {
    Scene {
        sun: Sun {
            color: Vec3::ZERO,
            ..Default::default()
        },
        sky: Sky {
            zenith: Vec3::splat(light),
            horizon: Vec3::splat(light),
            ground: Vec3::splat(light),
        },
        haze_distance: f32::INFINITY,
        effects: Effects::NONE,
        ..Default::default()
    }
}

fn mean(image: &RgbaImage) -> f64 {
    let sum: u64 = image.pixels().map(|pixel| u64::from(pixel.0[1])).sum();
    sum as f64 / f64::from(SIZE * SIZE)
}

/// How far two pictures are from each other on average.
fn distance(a: &RgbaImage, b: &RgbaImage) -> f64 {
    let values = a.as_raw().iter().zip(b.as_raw());
    let sum: u64 = values.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    sum as f64 / a.as_raw().len() as f64
}

/// What keeps no light for itself cannot be seen under an even light.
#[test]
fn white_things_vanish_in_a_white_sky() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = under(0.5);
    let sky = studio.reference(&scene, 1);
    scene.camera = Camera {
        position: Vec3::Z * 5.0,
        ..Default::default()
    };
    let roughness = [0.05, 0.3, 0.6, 1.0];
    for metallic in [0.0, 1.0] {
        for (index, roughness) in roughness.into_iter().enumerate() {
            let place = Vec3::X * (index as f32 - 1.5) * 1.1;
            scene.objects.push(Object {
                shape: Shape::Sphere,
                transform: Mat4::from_translation(place + Vec3::Y * (metallic - 0.5) * 1.2),
                material: Material {
                    color: Vec3::ONE,
                    roughness,
                    metallic,
                    ..Default::default()
                },
                key: 0,
                sight: Default::default(),
            });
        }
    }
    let picture = studio.reference(&scene, 1024);
    let error = distance(&picture, &sky);
    assert!(error < 0.6, "{error}");
    let (seen, expected) = (mean(&picture), mean(&sky));
    assert!((seen - expected).abs() < 0.4, "{seen} {expected}");
}

/// Inside of a closed box that glows, light adds up as it bounces. Its rough walls
/// reflect 1% to 3% and send back `color` of the rest, so in the end there is
/// `glow / ((1 - 2%) * (1 - color))`.
#[test]
fn light_adds_up_in_a_closed_room() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut room = |color: f32, metallic: f32, glow: f32| {
        // Seen from the inside, a cube shows its back: six slabs do not.
        let mut scene = under(0.0);
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            for side in [-1.0, 1.0] {
                let size = Vec3::splat(4.4) - axis * 4.2;
                scene.objects.push(Object {
                    shape: Shape::Cube,
                    transform: Mat4::from_translation(axis * side * 2.0) * Mat4::from_scale(size),
                    material: Material {
                        color: Vec3::splat(color),
                        roughness: 1.0,
                        metallic,
                        emissive: Vec3::splat(glow),
                        ..Default::default()
                    },
                    key: 0,
                    sight: Default::default(),
                });
            }
        }
        scene.camera.position = Vec3::new(0.3, 0.2, 0.9);
        mean(&studio.reference(&scene, 2048))
    };
    let glow = 0.05;
    for color in [0.0, 0.5, 0.8, 0.9] {
        let picture = room(color, 0.0, glow);
        // Black metal sends nothing back: only the glow is left.
        let [least, most] =
            [0.01, 0.03].map(|part: f32| room(0.0, 1.0, glow / ((1.0 - part) * (1.0 - color))));
        assert!(
            picture > least && picture < most,
            "{color}: {picture} is not from {least} to {most}"
        );
    }
}

#[test]
fn more_paths_only_remove_noise() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = under(1.0);
    scene.sun.color = Vec3::splat(3.0);
    let object = |shape, transform, roughness, metallic| Object {
        shape,
        transform,
        material: Material {
            color: Vec3::new(0.8, 0.5, 0.3),
            roughness,
            metallic,
            ..Default::default()
        },
        key: 0,
        sight: Default::default(),
    };
    scene.objects = vec![
        object(Shape::Plane, Mat4::from_scale(Vec3::splat(20.0)), 0.9, 0.0),
        object(
            Shape::Cube,
            Mat4::from_translation(Vec3::new(0.7, 0.5, 0.0)),
            0.6,
            0.0,
        ),
        object(
            Shape::Sphere,
            Mat4::from_translation(Vec3::new(-0.6, 0.5, 0.0)),
            0.2,
            1.0,
        ),
    ];
    scene.camera = Camera {
        position: Vec3::new(0.0, 1.0, 3.0),
        pitch: -0.15,
        ..Default::default()
    };
    let best = studio.reference(&scene, 4096);
    let errors = [16, 256].map(|samples| distance(&studio.reference(&scene, samples), &best));
    assert!(errors[1] < 0.5 * errors[0], "{errors:?}");
    assert!(errors[1] < 1.0, "{errors:?}");
    // The same every time, whatever was drawn before.
    let again = studio.reference(&scene, 16);
    assert!(studio.reference(&scene, 16) == again);
}
