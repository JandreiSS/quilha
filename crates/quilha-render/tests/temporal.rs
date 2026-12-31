//! Sequences of frames, as a window shows them, compared to still pictures.
//!
//! `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

#[path = "common/rays.rs"]
mod rays;

use glam::{Mat4, Vec2, Vec3, Vec4};
use quilha_render::{
    Camera, Effects, Gpu, Lighting, Material, Object, OffscreenTarget, Overlay, OverlayItem, Place,
    Projection, RenderError, Renderer, Resolution, RgbaImage, Scene, Shape, Sky, Sun, View,
};

const SIZE: u32 = 96;
/// Meters that fit in the picture, at the distance of the [`tiles`].
const VIEW: f32 = 6.0;
const DISTANCE: f32 = 8.0;
const ORTHOGRAPHIC: Projection = Projection::Orthographic {
    height: VIEW,
    far: 50.0,
};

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

    fn target(&self, size: (u32, u32)) -> OffscreenTarget {
        OffscreenTarget::new(&self.gpu, size.0, size.1).unwrap()
    }

    fn frame(&mut self, scene: &Scene) -> RgbaImage {
        self.sized_frame(scene, (SIZE, SIZE))
    }

    fn sized_frame(&mut self, scene: &Scene, size: (u32, u32)) -> RgbaImage {
        self.target(size)
            .frame(&self.gpu, &mut self.renderer, View::Scene(scene))
            .unwrap()
    }

    fn still(&mut self, scene: &Scene) -> RgbaImage {
        self.target((SIZE, SIZE))
            .capture(&self.gpu, &mut self.renderer, View::Scene(scene))
            .unwrap()
    }

    /// The last of `count` frames of what `scene` returns for each one.
    fn film(&mut self, count: u32, scene: impl Fn(f32) -> Scene) -> RgbaImage {
        for frame in 0..count - 1 {
            self.frame(&scene(frame as f32));
        }
        self.frame(&scene((count - 1) as f32))
    }
}

/// Average difference per channel.
fn difference(a: &RgbaImage, b: &RgbaImage) -> f32 {
    assert_eq!(a.dimensions(), b.dimensions());
    let sum: u32 = a
        .iter()
        .zip(b.iter())
        .map(|(a, b)| u32::from(a.abs_diff(*b)))
        .sum();
    sum as f32 / (a.width() * a.height() * 3) as f32
}

/// A wall of tiles of many colors, seen from the front by [`scene`]. Each tile
/// has a key.
fn tiles(projection: Projection, shift: Vec3) -> Vec<Object> {
    let depth = match projection {
        Projection::Perspective => -DISTANCE,
        Projection::Orthographic { .. } => -DISTANCE - 1.0,
    };
    let places = (-8..=8).flat_map(|x| (-8..=8).map(move |y| (x, y)));
    places
        .zip(1..)
        .map(|((x, y), key)| Object {
            shape: Shape::Cube,
            transform: Mat4::from_translation(
                Vec3::new(x as f32 * 0.7, y as f32 * 0.7, depth) + shift,
            ) * Mat4::from_rotation_z(0.3)
                * Mat4::from_scale(Vec3::new(0.45, 0.45, 0.1)),
            material: Material {
                color: Vec3::new(
                    (x + 8) as f32 / 16.0,
                    (y + 8) as f32 / 16.0,
                    ((x * 5 + y * 3) & 7) as f32 / 7.0,
                ),
                roughness: 1.0,
                ..Default::default()
            },
            key,
            sight: Default::default(),
        })
        .collect()
}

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
        sky: Sky {
            zenith: Vec3::ONE,
            horizon: Vec3::ONE,
            ground: Vec3::ONE,
        },
        objects,
        haze_distance: f32::INFINITY,
        effects: Effects::NONE,
        ..Default::default()
    }
}

const PROJECTIONS: [Projection; 2] = [Projection::Perspective, ORTHOGRAPHIC];

#[test]
fn frames_that_stand_still_become_the_still_picture() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for projection in PROJECTIONS {
        let scene = scene(projection, tiles(projection, Vec3::ZERO));
        let still = studio.still(&scene);
        let first = difference(&studio.frame(&scene), &still);
        let last = difference(&studio.film(40, |_| scene.clone()), &still);
        assert!(first > 1.0, "the first frame has no smooth edges: {first}");
        assert!(last < 0.4, "{projection:?}: {last}");
    }
}

/// Each frame has another noise, which must not show.
#[test]
fn occlusion_stands_still() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for projection in PROJECTIONS {
        let mut scene = scene(projection, tiles(projection, Vec3::ZERO));
        // Right behind the tiles, for them to darken.
        let depth = scene.objects[0].transform.w_axis.z - 0.65;
        scene.objects.push(Object {
            shape: Shape::Cube,
            transform: Mat4::from_translation(Vec3::Z * depth)
                * Mat4::from_scale(Vec3::new(50.0, 50.0, 1.0)),
            ..Default::default()
        });
        let without = studio.still(&scene);
        scene.effects.ambient_occlusion = true;
        let still = studio.still(&scene);
        let effect = difference(&without, &still);
        assert!(effect > 1.0, "{projection:?}: {effect}");
        let before = studio.film(40, |_| scene.clone());
        let after = studio.frame(&scene);
        let change = difference(&before, &after);
        assert!(change < 0.3, "{projection:?}: {change}");
        let error = difference(&after, &still);
        assert!(error < 0.6, "{projection:?}: {error}");
    }
}

/// Up and right by itself, so that a sign changed in one axis shows. A wrong
/// motion reads the history of another tile.
#[test]
fn what_moves_brings_its_history_along() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let pixel = VIEW / SIZE as f32;
    for projection in PROJECTIONS {
        for along in [Vec3::X, Vec3::Y] {
            // Not a whole number of pixels.
            let step = along * pixel * 2.3;
            let things = |frame: f32| scene(projection, tiles(projection, step * frame));
            let camera = |frame: f32| {
                let mut scene = scene(projection, tiles(projection, Vec3::ZERO));
                scene.camera.position = -step * frame;
                scene
            };
            // The same without keys, which hides that they moved.
            let unknown = |frame: f32| {
                let mut scene = things(frame);
                scene.objects.iter_mut().for_each(|object| object.key = 0);
                scene
            };
            let still = studio.still(&things(19.0));
            let error = |film: &RgbaImage| difference(film, &still);
            let moved = error(&studio.film(20, things));
            studio.still(&things(0.0));
            let seen = error(&studio.film(20, camera));
            studio.still(&things(0.0));
            let lost = error(&studio.film(20, unknown));
            assert!(
                moved < 2.5 && seen < 2.5 && lost > 3.0 * moved,
                "{projection:?}, {along}: {moved}, {seen}, {lost}"
            );
        }
    }
}

#[test]
fn turning_brings_the_history_of_the_sky_along() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    // Only the disc of the sun, which would leave a trail.
    let turned = |frame: f32| {
        let mut scene = scene(Projection::Perspective, Vec::new());
        scene.sky = Sky {
            zenith: Vec3::ZERO,
            horizon: Vec3::ZERO,
            ground: Vec3::ZERO,
        };
        scene.sun = Sun {
            direction: Vec3::Z,
            color: Vec3::ONE,
            ..Default::default()
        };
        scene.camera.yaw = (frame - 10.0) * 0.02;
        scene.camera.pitch = (frame - 10.0) * 0.01;
        scene
    };
    let film = studio.film(20, turned);
    let error = difference(&film, &studio.still(&turned(19.0)));
    assert!(error < 0.3, "{error}");
}

/// A frame that does not continue the last one is the same as in a renderer
/// that never drew anything.
#[test]
fn cuts_leave_nothing_of_the_last_frames() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let before = scene(
        Projection::Perspective,
        tiles(Projection::Perspective, Vec3::ZERO),
    );
    let mut after = before.clone();
    after.objects.truncate(100);
    after.camera.position.x = 0.5;
    let mut other_shot = after.clone();
    other_shot.camera.shot = 1;
    let mut other_projection = after.clone();
    other_projection.camera.projection = ORTHOGRAPHIC;
    for (name, scene, size) in [
        ("shot", &other_shot, (SIZE, SIZE)),
        ("projection", &other_projection, (SIZE, SIZE)),
        ("size", &after, (SIZE, SIZE / 2)),
    ] {
        studio.renderer = Renderer::new(&studio.gpu, OffscreenTarget::FORMAT);
        let expected: Vec<_> = (0..2).map(|_| studio.sized_frame(scene, size)).collect();
        studio.still(&before);
        studio.film(5, |_| before.clone());
        for (frame, expected) in expected.iter().enumerate() {
            assert!(
                studio.sized_frame(scene, size) == *expected,
                "{name}, {frame}"
            );
        }
    }
    // Without a cut, the last frames still show.
    let expected = studio.still(&after);
    studio.film(5, |_| before.clone());
    assert!(studio.frame(&after) != expected);
}

/// The history has the exposure of its time, which the next frame undoes.
#[test]
fn a_change_of_exposure_is_immediate() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let exposed = |exposure| {
        let mut scene = scene(ORTHOGRAPHIC, tiles(ORTHOGRAPHIC, Vec3::ZERO));
        scene.camera.exposure = exposure;
        scene
    };
    studio.film(20, |_| exposed(0.0));
    let frame = studio.frame(&exposed(-2.0));
    let error = difference(&frame, &studio.still(&exposed(-2.0)));
    assert!(error < 1.0, "{error}");
}

/// The [`tiles`] on a smooth wall behind them and on another at their side.
fn mirrored(projection: Projection, roughness: f32) -> Scene {
    let mut scene = scene(projection, tiles(projection, Vec3::ZERO));
    scene.effects.reflections = true;
    let depth = scene.objects[0].transform.w_axis.z;
    let shine = Material {
        color: Vec3::splat(0.9),
        metallic: 1.0,
        roughness,
        ..Default::default()
    };
    for (size, center) in [
        (Vec3::new(50.0, 50.0, 1.0), Vec3::Z * (depth - 1.0)),
        (Vec3::new(1.0, 50.0, 6.0), Vec3::new(-2.0, 0.0, depth + 2.0)),
    ] {
        scene.objects.push(Object {
            shape: Shape::Cube,
            transform: Mat4::from_translation(center)
                * Mat4::from_rotation_y(-0.3)
                * Mat4::from_scale(size),
            material: shine,
            ..Default::default()
        });
    }
    scene
}

#[test]
fn reflections_stand_still() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for projection in PROJECTIONS {
        for roughness in [0.0, 0.4] {
            let scene = mirrored(projection, roughness);
            let mut plain = scene.clone();
            plain.effects.reflections = false;
            let without = studio.still(&plain);
            let still = studio.still(&scene);
            let effect = difference(&without, &still);
            assert!(effect > 1.0, "{projection:?} {roughness}: {effect}");
            let before = studio.film(40, |_| scene.clone());
            let after = studio.frame(&scene);
            let change = difference(&before, &after);
            assert!(change < 0.5, "{projection:?} {roughness}: {change}");
            let error = difference(&after, &still);
            assert!(error < 2.0, "{projection:?} {roughness}: {error}");
        }
    }
}

/// They come from the last picture, which must not depend on what came before.
#[test]
fn still_pictures_with_reflections_are_always_the_same() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let scene = mirrored(Projection::Perspective, 0.3);
    let expected = studio.still(&scene);
    assert!(studio.still(&scene) == expected);
    let mut other = scene.clone();
    other.camera.position.x = 1.0;
    studio.film(3, |_| other.clone());
    assert!(studio.still(&scene) == expected);
    studio.renderer = Renderer::new(&studio.gpu, OffscreenTarget::FORMAT);
    assert!(studio.still(&scene) == expected);
}

#[test]
fn reflections_follow_a_change_of_exposure() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let exposed = |exposure| {
        let mut scene = mirrored(Projection::Perspective, 0.0);
        scene.camera.exposure = exposure;
        scene
    };
    studio.film(20, |_| exposed(0.0));
    let frame = studio.frame(&exposed(-2.0));
    let error = difference(&frame, &studio.still(&exposed(-2.0)));
    assert!(error < 1.0, "{error}");
}

const FEWER: [Resolution; 3] = [
    Resolution::Quality,
    Resolution::Balanced,
    Resolution::Performance,
];

/// The final picture has details that no drawn one has.
#[test]
fn frames_with_fewer_pixels_become_the_whole_picture() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for projection in PROJECTIONS {
        let scene = scene(projection, tiles(projection, Vec3::ZERO));
        studio.renderer.set_resolution(Resolution::Native);
        let whole = studio.still(&scene);
        for resolution in FEWER {
            studio.renderer.set_resolution(resolution);
            let first = difference(&studio.frame(&scene), &whole);
            let last = difference(&studio.film(80, |_| scene.clone()), &whole);
            let still = difference(&studio.still(&scene), &whole);
            println!("{projection:?} {resolution}: {first} {last} {still}");
            assert!(last < 0.6 * first, "{resolution}: {first}, {last}");
            assert!(last < 1.8 && still < 1.5, "{resolution}: {last}, {still}");
        }
    }
}

#[test]
fn what_moves_brings_its_history_along_with_fewer_pixels() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let pixel = VIEW / SIZE as f32;
    for resolution in FEWER {
        for along in [Vec3::X, Vec3::Y] {
            let step = along * pixel * 2.3;
            let things = |frame: f32| scene(ORTHOGRAPHIC, tiles(ORTHOGRAPHIC, step * frame));
            let unknown = |frame: f32| {
                let mut scene = things(frame);
                scene.objects.iter_mut().for_each(|object| object.key = 0);
                scene
            };
            studio.renderer.set_resolution(Resolution::Native);
            let whole = studio.still(&things(29.0));
            studio.renderer.set_resolution(resolution);
            let moved = difference(&studio.film(30, things), &whole);
            studio.still(&things(0.0));
            let lost = difference(&studio.film(30, unknown), &whole);
            println!("{resolution} {along}: {moved} {lost}");
            assert!(moved < 5.0 && lost > 1.5 * moved, "{moved}, {lost}");
        }
    }
}

/// A ball of metal in the dark, small enough to turn a lot inside a pixel. It shows
/// the sun and a strip that glows on the floor, whose sides go away from the camera.
fn ball() -> Scene {
    let ball = Object {
        shape: Shape::Sphere,
        transform: Mat4::from_translation(Vec3::Z * -5.0) * Mat4::from_scale(Vec3::splat(1.6)),
        material: Material {
            color: Vec3::splat(0.9),
            metallic: 1.0,
            roughness: 0.1,
            ..Default::default()
        },
        ..Default::default()
    };
    let strip = Object {
        shape: Shape::Cube,
        transform: Mat4::from_translation(Vec3::new(0.0, -1.1, -5.0))
            * Mat4::from_scale(Vec3::new(0.8, 0.1, 6.0)),
        material: Material {
            color: Vec3::ZERO,
            emissive: Vec3::splat(2.0),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut scene = scene(Projection::Perspective, vec![ball, strip]);
    scene.sky = Sky {
        zenith: Vec3::ZERO,
        horizon: Vec3::ZERO,
        ground: Vec3::ZERO,
    };
    scene.sun = Sun {
        direction: Vec3::new(0.0, -1.0, -1.0),
        color: Vec3::splat(0.5),
        ..Default::default()
    };
    scene.effects.reflections = true;
    scene
}

/// How much brighter every other column is than the ones beside it, or every other
/// row, on average over blocks of 8 x 8 pixels.
fn stripes(image: &RgbaImage) -> [f32; 2] {
    let gray = |x: u32, y: u32| {
        let pixel = image.get_pixel(x, y).0;
        (f32::from(pixel[0]) + f32::from(pixel[1]) + f32::from(pixel[2])) / 3.0
    };
    let blocks = 4..SIZE / 8 - 4;
    let places = || {
        blocks
            .clone()
            .flat_map(|x| blocks.clone().map(move |y| (x, y)))
    };
    [(1, 0), (0, 1)].map(|(right, down)| {
        let total: f32 = places()
            .map(|(column, row)| {
                let pixels = (0..64).map(|index| (column * 8 + index % 8, row * 8 + index / 8));
                let sum: f32 = pixels
                    .map(|(x, y)| {
                        let beside = gray(x - right, y - down) + gray(x + right, y + down);
                        let sign = if (x * right + y * down) % 2 == 0 {
                            1.0
                        } else {
                            -1.0
                        };
                        sign * (gray(x, y) - beside * 0.5)
                    })
                    .sum();
                (sum / 64.0).abs()
            })
            .sum();
        total / places().count() as f32
    })
}

/// A curve is as smooth as with every pixel, and the blur of what it shows leaves no
/// stripes.
#[test]
fn a_ball_of_metal_shines_the_same_with_fewer_pixels() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let scene = ball();
    // The half above only has what the ball shows of the sun.
    let sun = |image: &RgbaImage| {
        let above = image.pixels().take((SIZE * SIZE / 2) as usize);
        above.map(|pixel| f32::from(pixel.0[0])).sum::<f32>()
    };
    let mut lightings = vec![Lighting::Baked];
    if rays::can_trace(studio.gpu.no_ray_tracing()) {
        lightings.push(Lighting::Traced);
    }
    for lighting in lightings {
        // Rays leave a little noise.
        let limit = match lighting {
            Lighting::Baked => 0.8,
            Lighting::Traced => 1.6,
        };
        studio.renderer.set_lighting(lighting);
        studio.renderer.set_resolution(Resolution::Native);
        let whole = studio.still(&scene);
        for resolution in FEWER {
            studio.renderer.set_resolution(resolution);
            let still = studio.still(&scene);
            let glow = sun(&still) / sun(&whole);
            let [columns, rows] = stripes(&still);
            println!("{lighting} {resolution}: {glow} {columns} {rows}");
            assert!(
                (0.9..1.1).contains(&glow),
                "{lighting} {resolution}: {glow}"
            );
            let most = columns.max(rows);
            assert!(most < limit, "{lighting} {resolution}: {columns}, {rows}");
        }
    }
}

/// The side of something dark in front of a bright sky, almost level.
fn slope() -> Scene {
    let slab = Object {
        shape: Shape::Cube,
        transform: Mat4::from_rotation_z(0.13)
            * Mat4::from_translation(Vec3::new(0.0, -10.0, -DISTANCE))
            * Mat4::from_scale(Vec3::new(40.0, 20.0, 0.1)),
        material: Material {
            color: Vec3::splat(0.05),
            roughness: 1.0,
            ..Default::default()
        },
        ..Default::default()
    };
    scene(ORTHOGRAPHIC, vec![slab])
}

/// No other picture tells where an edge is between the pixels.
#[test]
fn the_first_frame_with_fewer_pixels_has_no_steps_along_an_edge() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let scene = slope();
    let whole = studio.still(&scene);
    for resolution in FEWER {
        studio.renderer.set_resolution(resolution);
        let first = difference(&studio.frame(&scene), &whole);
        println!("{resolution}: {first}");
        assert!(first < 0.35, "{resolution}: {first}");
    }
}

/// Everything is where it was, so what is known of the edges is still good.
#[test]
fn a_change_of_lighting_keeps_the_edges() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    if !rays::can_trace(studio.gpu.no_ray_tracing()) {
        return;
    }
    let scene = scene(ORTHOGRAPHIC, tiles(ORTHOGRAPHIC, Vec3::ZERO));
    for resolution in [Resolution::Native, Resolution::Performance] {
        studio.renderer = Renderer::new(&studio.gpu, OffscreenTarget::FORMAT);
        studio.renderer.set_resolution(resolution);
        for lighting in [Lighting::Traced, Lighting::Baked] {
            studio.renderer.set_lighting(lighting);
            let whole = studio.still(&scene);
            let cut = difference(&studio.frame(&scene), &whole);
            studio.renderer.set_lighting(match lighting {
                Lighting::Baked => Lighting::Traced,
                Lighting::Traced => Lighting::Baked,
            });
            studio.film(40, |_| scene.clone());
            studio.renderer.set_lighting(lighting);
            let first = difference(&studio.frame(&scene), &whole);
            let later = difference(&studio.film(30, |_| scene.clone()), &whole);
            println!("{resolution} {lighting}: {cut} {first} {later}");
            assert!(first < 0.7 * cut, "{resolution} {lighting}: {cut} {first}");
            assert!(later < 0.7 * cut, "{resolution} {lighting}: {cut} {later}");
        }
    }
}

/// Nothing of how a picture was drawn before may show in one with another
/// resolution, nor in a still one.
#[test]
fn a_change_of_resolution_is_a_cut() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let moment = |frame| {
        scene(
            Projection::Perspective,
            tiles(Projection::Perspective, Vec3::X * 0.1 * frame),
        )
    };
    for (from, to) in [
        (Resolution::Native, Resolution::Performance),
        (Resolution::Performance, Resolution::Native),
        (Resolution::Quality, Resolution::Balanced),
    ] {
        studio.renderer = Renderer::new(&studio.gpu, OffscreenTarget::FORMAT);
        studio.renderer.set_resolution(to);
        let still = studio.still(&moment(0.0));
        let expected = studio.film(2, moment);
        studio.renderer.set_resolution(from);
        studio.film(5, moment);
        studio.renderer.set_resolution(to);
        assert!(studio.film(2, moment) == expected, "{from} to {to}");
        assert!(studio.still(&moment(0.0)) == still, "{from} to {to}");
    }
}

#[test]
fn what_goes_over_the_picture_has_every_pixel() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = scene(Projection::Perspective, Vec::new());
    scene.overlay = Overlay {
        items: vec![OverlayItem::Text {
            place: Place {
                anchor: Vec2::splat(0.5),
                offset: Vec2::ZERO,
            },
            size: 300.0,
            color: Vec4::new(1.0, 0.0, 0.0, 1.0),
            text: "Ag".to_owned(),
        }],
    };
    let whole = studio.still(&scene);
    for resolution in FEWER {
        studio.renderer.set_resolution(resolution);
        for image in [studio.still(&scene), studio.film(3, |_| scene.clone())] {
            let most = image.iter().zip(whole.iter()).map(|(a, b)| a.abs_diff(*b));
            let most = most.max().unwrap();
            // What is behind it is not the same to the last bit.
            assert!(most <= 2, "{resolution}: {most}");
        }
    }
}

#[test]
fn the_smallest_pictures_can_have_fewer_pixels() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = mirrored(Projection::Perspective, 0.2);
    scene.effects = Effects::default();
    for resolution in FEWER {
        studio.renderer.set_resolution(resolution);
        for size in [(1, 1), (2, 1), (3, 5), (17, 2)] {
            for _ in 0..3 {
                studio.sized_frame(&scene, size);
            }
        }
    }
}
