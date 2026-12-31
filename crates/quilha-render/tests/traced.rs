//! Light that rays find while the scene runs.
//!
//! `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU, and
//! `QUILHA_REQUIRE_RAYS=1` when there is none that traces rays.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

#[path = "common/rays.rs"]
mod rays;

use glam::{Mat4, Vec3};
use quilha_render::{
    Camera, Effects, Gpu, Light, LightKind, LightVolume, Lighting, Material, Object,
    OffscreenTarget, RenderError, Renderer, RgbaImage, Scene, Shape, Sight, Sky, Sun, View,
};

use rays::can_trace;

const SIZE: u32 = 96;
/// Of the room, inside, in meters. It stands on the origin.
const ROOM: Vec3 = Vec3::new(4.0, 3.0, 4.0);
const WALL: f32 = 0.2;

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
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        renderer.set_lighting(Lighting::Traced);
        Some(Self {
            target: OffscreenTarget::new(&gpu, SIZE, SIZE).unwrap(),
            gpu,
            renderer,
        })
    }

    fn still(&mut self, scene: &Scene) -> RgbaImage {
        let view = View::Scene(scene);
        let picture = self.target.capture(&self.gpu, &mut self.renderer, view);
        picture.unwrap()
    }

    fn frame(&mut self, scene: &Scene) -> RgbaImage {
        let view = View::Scene(scene);
        let picture = self.target.frame(&self.gpu, &mut self.renderer, view);
        picture.unwrap()
    }

    /// The last of some frames.
    fn wait(&mut self, frames: u32, scene: &Scene) -> RgbaImage {
        for _ in 1..frames {
            self.frame(scene);
        }
        self.frame(scene)
    }
}

/// Average of all channels.
fn brightness(image: &RgbaImage) -> f32 {
    let sum: u32 = image
        .pixels()
        .flat_map(|pixel| &pixel.0[..3])
        .map(|&value| u32::from(value))
        .sum();
    sum as f32 / (image.width() * image.height() * 3) as f32
}

fn slab(min: Vec3, max: Vec3) -> Object {
    Object {
        shape: Shape::Cube,
        transform: Mat4::from_translation((min + max) * 0.5) * Mat4::from_scale(max - min),
        material: Material {
            color: Vec3::splat(0.7),
            roughness: 1.0,
            ..Default::default()
        },
        key: 0,
        sight: Default::default(),
    }
}

/// A room in bright daylight whose only opening is a door on the right, out of
/// view. `open` is how much of it.
fn room(open: f32) -> Scene {
    let half = Vec3::new(ROOM.x * 0.5, 0.0, ROOM.z * 0.5);
    let (left, right, back, front) = (-half.x, half.x, -half.z, half.z);
    let (top, out) = (ROOM.y, WALL);
    let door = 1.0;
    let slab = |a: [f32; 3], b: [f32; 3]| slab(a.into(), b.into());
    let objects = vec![
        slab(
            [left - out, -out, back - out],
            [right + out, 0.0, front + out],
        ),
        slab(
            [left - out, top, back - out],
            [right + out, top + out, front + out],
        ),
        slab([left - out, 0.0, back - out], [left, top, front + out]),
        slab([left, 0.0, back - out], [right + out, top, back]),
        slab([left, 0.0, front], [right + out, top, front + out]),
        // Around the door.
        slab([right, 0.0, back], [right + out, top, -door]),
        slab([right, 0.0, door], [right + out, top, front]),
        slab([right, 2.0, -door], [right + out, top, door]),
        // It slides up, outside.
        slab(
            [right + out, 2.1 * open, -door - out],
            [right + 2.0 * out, 2.1 * (1.0 + open), door + out],
        ),
    ];
    Scene {
        camera: Camera {
            position: Vec3::new(0.0, 1.5, 1.8),
            ..Default::default()
        },
        sun: Sun {
            direction: Vec3::new(-1.0, -0.6, 0.0),
            color: Vec3::splat(6.0),
            ..Default::default()
        },
        sky: Sky {
            zenith: Vec3::splat(2.0),
            horizon: Vec3::splat(2.0),
            ground: Vec3::splat(1.0),
        },
        objects,
        effects: Effects::NONE,
        volume: Some(LightVolume {
            transform: Mat4::from_translation(Vec3::Y * ROOM.y * 0.5) * Mat4::from_scale(ROOM),
            spacing: 0.5,
        }),
        ..Default::default()
    }
}

#[test]
fn a_closed_room_is_black() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let closed = studio.still(&room(0.0));
    let most = closed.pixels().flat_map(|pixel| &pixel.0[..3]).max();
    assert!(most <= Some(&2), "light leaks: {most:?}");
    // The same without a single still picture.
    let most = studio.wait(20, &room(0.0));
    let most = most.pixels().flat_map(|pixel| &pixel.0[..3]).max().copied();
    assert!(most <= Some(2), "light leaks: {most:?}");
}

/// With less light coming from outside.
fn dimmed(scene: &Scene, part: f32) -> Scene {
    let mut scene = scene.clone();
    scene.sun.color *= part;
    let Sky {
        zenith,
        horizon,
        ground,
    } = &mut scene.sky;
    for color in [zenith, horizon, ground] {
        *color *= part;
    }
    scene
}

#[test]
fn light_follows_a_door() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (open, closed) = (room(1.0), room(0.0));
    // The tone curve is not even, so parts of the light are measured by what they
    // look like.
    let [dark, tenth, most, lit] =
        [0.0, 0.1, 0.9, 1.0].map(|part| brightness(&studio.still(&dimmed(&open, part))));
    assert!(lit > dark + 20.0, "{dark} {lit}");
    studio.wait(120, &closed);
    // Half a second.
    let soon = brightness(&studio.wait(30, &open));
    assert!(soon > most && soon < lit + 1.0, "{most} {soon} {lit}");
    let later = brightness(&studio.wait(90, &open));
    assert!((later - lit).abs() < 1.0, "{later} {lit}");
    let soon = brightness(&studio.wait(30, &closed));
    assert!(soon < tenth, "{tenth} {soon}");
    let later = brightness(&studio.wait(90, &closed));
    assert!((later - dark).abs() < 1.0, "{later} {dark}");
}

#[test]
fn a_lamp_out_of_view_lights_what_is_in_view() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = room(0.0);
    let dark = brightness(&studio.still(&scene));
    // Behind the camera, shining on the wall behind it.
    let lamp = Light {
        position: Vec3::new(0.0, 1.5, 1.9),
        color: Vec3::new(8.0, 2.0, 1.0),
        range: 6.0,
        kind: LightKind::Spot {
            direction: Vec3::Z,
            inner_angle: 0.9,
            outer_angle: 1.1,
        },
        shadows: true,
    };
    scene.lights = vec![Light {
        position: Vec3::new(0.0, 1.5, 1.0),
        ..lamp
    }];
    let lit = studio.still(&scene);
    assert!(brightness(&lit) > dark + 10.0, "{}", brightness(&lit));
    let [red, _, blue, _] = lit.get_pixel(SIZE / 2, SIZE / 2).0;
    assert!(red > blue + 10, "{red} {blue}");

    // Many lamps share the rays of a few, and give the same as one.
    scene.lights = vec![
        Light {
            color: scene.lights[0].color / 20.0,
            ..scene.lights[0]
        };
        20
    ];
    let shared = brightness(&studio.still(&scene));
    let difference = (shared - brightness(&lit)).abs();
    assert!(difference < 1.0, "{difference}");
}

#[test]
fn nothing_changes_where_nothing_moves() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let scene = Scene {
        effects: Effects::default(),
        ..room(1.0)
    };
    let first = brightness(&studio.frame(&scene));
    let settled = studio.wait(120, &scene);
    // A window does not start dark.
    let last = brightness(&settled);
    assert!(first > 0.8 * last, "{first} {last}");
    for frame in 0..24 {
        let next = studio.frame(&scene);
        // Pixels of the edges move by their own.
        let changed = settled
            .pixels()
            .zip(next.pixels())
            .filter(|(a, b)| a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 2))
            .count();
        assert!(changed < (SIZE * SIZE / 100) as usize, "{frame}: {changed}");
    }
}

#[test]
fn a_still_picture_only_depends_on_the_scene() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let scene = Scene {
        effects: Effects::default(),
        ..room(1.0)
    };
    let plain = studio.still(&room(1.0));
    assert!(studio.still(&room(1.0)) == plain);
    let picture = studio.still(&scene);
    assert!(studio.still(&scene) == picture);
    studio.wait(5, &room(0.0));
    assert!(studio.still(&scene) == picture);
    studio.renderer.discard_frame();
    assert!(studio.still(&scene) == picture);
    // A window comes to the same.
    let window = brightness(&studio.wait(90, &scene));
    let still = brightness(&picture);
    assert!((window - still).abs() < 1.0, "{window} {still}");
}

/// The picture does not have it, so the baked light cannot show it.
#[test]
fn a_mirror_shows_what_is_behind_the_camera() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let object = |shape, transform, material| Object {
        shape,
        transform,
        material,
        key: 0,
        sight: Default::default(),
    };
    let mirror = Material {
        color: Vec3::ONE,
        metallic: 1.0,
        roughness: 0.05,
        ..Default::default()
    };
    let glow = Material {
        color: Vec3::ZERO,
        emissive: Vec3::new(1.0, 0.05, 0.05),
        ..Default::default()
    };
    let wall = Mat4::from_translation(Vec3::Z * -3.0);
    let behind = Mat4::from_translation(Vec3::new(1.5, 0.0, 3.0));
    let scene = Scene {
        camera: Camera {
            position: Vec3::ZERO,
            ..Default::default()
        },
        sky: Sky {
            zenith: Vec3::splat(0.2),
            horizon: Vec3::splat(0.2),
            ground: Vec3::splat(0.2),
        },
        objects: vec![
            object(
                Shape::Cube,
                wall * Mat4::from_scale(Vec3::new(20.0, 20.0, 1.0)),
                mirror,
            ),
            object(Shape::Cube, behind, glow),
        ],
        ..Default::default()
    };
    // As far behind the mirror as it is in front of it.
    let is_red = |picture: &RgbaImage, x: f32| {
        let away = 2.5 + 2.5 + 2.5;
        let half = scene.camera.fov_y * 0.5;
        let place = 0.5 + 0.5 * x / (away * half.tan());
        let [red, green, ..] = picture.get_pixel((place * SIZE as f32) as u32, SIZE / 2).0;
        red > 2 * green
    };
    let still = studio.still(&scene);
    assert!(is_red(&still, 1.5));
    assert!(!is_red(&still, -1.5));
    assert!(is_red(&studio.wait(8, &scene), 1.5));
    studio.renderer.set_lighting(Lighting::Baked);
    assert!(!is_red(&studio.still(&scene), 1.5));
}

/// Outdoors, without a volume: a box on a white floor, next to a red wall in the sun.
fn yard(place: Vec3) -> Scene {
    let object = |transform, color| Object {
        shape: Shape::Cube,
        transform,
        material: Material {
            color,
            roughness: 1.0,
            ..Default::default()
        },
        key: 0,
        sight: Default::default(),
    };
    let floor =
        Mat4::from_translation(Vec3::Y * -0.5) * Mat4::from_scale(Vec3::new(40.0, 1.0, 40.0));
    let wall = Mat4::from_translation(Vec3::new(-2.5, 1.5, 0.0))
        * Mat4::from_scale(Vec3::new(1.0, 3.0, 8.0));
    Scene {
        camera: Camera {
            position: Vec3::new(0.0, 3.0, 4.0),
            pitch: -0.6,
            ..Default::default()
        },
        sun: Sun {
            direction: Vec3::new(-1.0, -0.4, 0.0),
            color: Vec3::splat(3.0),
            ..Default::default()
        },
        objects: vec![
            object(floor, Vec3::splat(0.8)),
            object(wall, Vec3::new(0.9, 0.05, 0.05)),
            Object {
                key: 1,
                ..object(Mat4::from_translation(place), Vec3::splat(0.5))
            },
        ],
        ..Default::default()
    }
}

#[test]
fn light_bounces_outdoors_without_a_volume() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let scene = yard(Vec3::new(1.0, 0.5, 0.0));
    // How much redder than green the floor by the wall is.
    let red = |picture: &RgbaImage| {
        let [red, green, ..] = picture.get_pixel(SIZE * 3 / 10, SIZE * 6 / 10).0;
        i32::from(red) - i32::from(green)
    };
    let traced = red(&studio.still(&scene));
    studio.renderer.set_lighting(Lighting::Baked);
    let baked = red(&studio.still(&scene));
    assert!(traced > baked + 8, "{baked} {traced}");
}

/// A lamp that shines up has nothing to give to what is under it.
#[test]
fn no_light_comes_from_the_back_of_things() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let object = |shape, transform, material| Object {
        shape,
        transform,
        material,
        ..Default::default()
    };
    let matte = Material {
        color: Vec3::splat(0.8),
        roughness: 1.0,
        ..Default::default()
    };
    let glow = Material {
        emissive: Vec3::splat(50.0),
        ..matte
    };
    let wide = Mat4::from_scale(Vec3::splat(12.0));
    let wall = Mat4::from_translation(Vec3::new(0.0, 1.5, -2.0))
        * Mat4::from_scale(Vec3::new(12.0, 3.0, 0.5));
    let scene = Scene {
        camera: Camera {
            position: Vec3::new(0.0, 1.5, 4.0),
            pitch: -0.3,
            ..Default::default()
        },
        sun: Sun {
            color: Vec3::ZERO,
            ..Default::default()
        },
        sky: Sky {
            zenith: Vec3::ZERO,
            horizon: Vec3::ZERO,
            ground: Vec3::ZERO,
        },
        objects: vec![
            object(Shape::Plane, wide, matte),
            object(Shape::Cube, wall, matte),
            object(
                Shape::Plane,
                Mat4::from_translation(Vec3::Y * 3.5) * wide,
                glow,
            ),
        ],
        ..Default::default()
    };
    let most = |image: RgbaImage| {
        let channels = image.pixels().flat_map(|pixel| &pixel.0[..3]);
        channels.copied().max().unwrap()
    };
    let view = View::Scene(&scene);
    let Studio {
        gpu,
        renderer,
        target,
    } = &mut studio;
    let reference = most(target.capture_reference(gpu, renderer, view, 64).unwrap());
    let traced = most(studio.still(&scene));
    assert!(reference <= 2 && traced <= 2, "{reference} {traced}");
}

#[test]
fn what_moves_leaves_no_trail() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let place = |frame: u32| Vec3::new(1.5, 0.5, -2.0 + 0.05 * frame as f32);
    studio.wait(60, &yard(place(0)));
    for frame in 1..=40 {
        studio.frame(&yard(place(frame)));
    }
    let moved = studio.frame(&yard(place(40)));
    let expected = studio.still(&yard(place(40)));
    let far = moved
        .pixels()
        .zip(expected.pixels())
        .filter(|(a, b)| a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 12));
    // Edges are not smooth yet.
    let count = far.count();
    assert!(count < (SIZE * SIZE / 50) as usize, "{count}");
}

/// Thin things and what just came into view have reflections of their own, and not
/// those of what is around or was there before.
#[test]
fn thin_metal_has_no_dots_in_a_moving_picture() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let scene = |frame: u32| {
        let mut scene = Scene {
            effects: Effects::default(),
            ..room(1.0)
        };
        for index in 0..12 {
            let x = -1.65 + 0.3 * index as f32;
            scene.objects.push(Object {
                shape: Shape::Cube,
                transform: Mat4::from_translation(Vec3::new(x, 1.5, -1.0))
                    * Mat4::from_rotation_z(0.15)
                    * Mat4::from_scale(Vec3::new(0.05, 4.0, 0.05)),
                material: Material {
                    color: Vec3::new(0.9, 0.5, 0.3),
                    metallic: 1.0,
                    roughness: 0.5,
                    ..Default::default()
                },
                key: 100 + index,
                sight: Default::default(),
            });
        }
        scene.camera.yaw = 0.02 * frame as f32 - 0.4;
        scene
    };
    studio.wait(30, &scene(0));
    for frame in 1..20 {
        studio.frame(&scene(frame));
    }
    let moved = studio.frame(&scene(20));
    let still = studio.still(&scene(20));
    let mut changes: Vec<_> = moved
        .pixels()
        .zip(still.pixels())
        .map(|(a, b)| (0..3).map(|index| a.0[index].abs_diff(b.0[index])).max())
        .collect();
    changes.sort_unstable();
    let most = changes[changes.len() * 99 / 100].unwrap();
    println!("dots: {most}");
    assert!(most < 25, "{most}");
}

/// The history of the picture stays when the lighting changes, but not its light.
#[test]
fn the_old_light_goes_away_soon() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let scene = yard(Vec3::new(1.0, 0.5, 0.0));
    let difference = |a: &RgbaImage, b: &RgbaImage| {
        let sum: u32 = a
            .iter()
            .zip(b.iter())
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .sum();
        sum as f32 / (SIZE * SIZE * 3) as f32
    };
    // Rays also take some pictures to find their light.
    for (old, new, limit) in [
        (Lighting::Baked, Lighting::Traced, 1.0),
        (Lighting::Traced, Lighting::Baked, 0.13),
    ] {
        studio.renderer.set_lighting(new);
        let settled = studio.wait(80, &scene);
        studio.renderer.set_lighting(old);
        let before = difference(&studio.wait(80, &scene), &settled);
        studio.renderer.set_lighting(new);
        let after = difference(&studio.wait(16, &scene), &settled);
        println!("{old} to {new}: {before} {after}");
        assert!(before > 2.0, "both lights are alike: {before}");
        assert!(after < limit, "{old} to {new}: {before} {after}");
    }
}

/// The camera and the rest see two halves of the same thing: together, they are
/// as one that all see, in both lights. Alone, each lacks its part.
#[test]
fn who_sees_a_thing_is_chosen() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let with = |sights: &[Sight]| {
        let mut scene = Scene {
            camera: Camera {
                position: Vec3::new(0.0, 1.5, 4.0),
                pitch: -0.3,
                ..Default::default()
            },
            objects: vec![slab(Vec3::new(-9.0, -0.2, -9.0), Vec3::new(9.0, 0.0, 9.0))],
            ..Default::default()
        };
        scene.objects.extend(sights.iter().map(|&sight| Object {
            sight,
            ..slab(Vec3::new(-0.4, 0.0, -0.4), Vec3::new(0.4, 0.8, 0.4))
        }));
        scene
    };
    for lighting in [Lighting::Traced, Lighting::Baked] {
        studio.renderer.set_lighting(lighting);
        let nothing = studio.still(&with(&[]));
        let whole = studio.still(&with(&[Sight::All]));
        assert!(studio.still(&with(&[Sight::Camera, Sight::Others])) == whole);
        for half in [Sight::Camera, Sight::Others] {
            let picture = studio.still(&with(&[half]));
            assert!(
                picture != nothing && picture != whole,
                "{lighting:?} {half:?}"
            );
        }
    }
}
