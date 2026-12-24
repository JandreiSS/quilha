//! Light worked out ahead of time: how it is shown, with light made up here.
//!
//! `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

use glam::{Mat4, Vec2, Vec3};
use quilha_render::{
    BakedLight, BakedProbe, BakedVolume, Camera, Effects, Gpu, LightHandle, Material, Object,
    OffscreenTarget, Projection, RenderError, Renderer, RgbaImage, Scene, Shape, Sky, Sun, View,
};

/// Side of the images, in pixels.
const SIZE: u32 = 64;
const FAR: u16 = half(100.0);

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

    fn draw(&mut self, scene: &Scene) -> RgbaImage {
        OffscreenTarget::new(&self.gpu, SIZE, SIZE)
            .unwrap()
            .capture(&self.gpu, &mut self.renderer, View::Scene(scene))
            .unwrap()
    }

    fn light(&mut self, light: &BakedLight) -> Option<LightHandle> {
        Some(self.renderer.add_light(&self.gpu, light).unwrap())
    }
}

/// The closest half float to a number of normal size, or zero.
const fn half(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = (bits >> 16 & 0x8000) as u16;
    let magnitude = bits & 0x7FFF_FFFF;
    if magnitude < 0x3880_0000 {
        return sign;
    }
    sign | ((magnitude - 0x3800_0000 + 0x1000) >> 13) as u16
}

fn sky(color: Vec3) -> Sky {
    Sky {
        zenith: color,
        horizon: color,
        ground: color,
    }
}

/// Seen from `+Z`, with 4 meters from top to bottom, under a sky of one color.
fn scene(sky_color: Vec3, objects: Vec<Object>) -> Scene {
    Scene {
        camera: Camera {
            position: Vec3::Z * 5.0,
            projection: Projection::Orthographic {
                height: 4.0,
                far: 100.0,
            },
            ..Default::default()
        },
        sun: Sun {
            color: Vec3::ZERO,
            ..Default::default()
        },
        sky: sky(sky_color),
        objects,
        effects: Effects::NONE,
        ..Default::default()
    }
}

fn sphere(position: Vec3, metallic: f32, roughness: f32) -> Object {
    Object {
        shape: Shape::Sphere,
        transform: Mat4::from_translation(position),
        material: Material {
            color: Vec3::ONE,
            metallic,
            roughness,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A box in the origin with walls far away from each probe. `color` gives the
/// light of a probe in a direction, if it is not inside a wall.
fn volume(size: Vec3, counts: [u32; 3], color: impl Fn(u32, Vec3) -> Option<Vec3>) -> BakedVolume {
    let probes = counts.iter().product();
    let mut irradiance = Vec::new();
    for probe in 0..probes {
        for texel in 0..64 {
            let direction = square_direction(texel % 8, texel / 8, 8);
            match color(probe, direction) {
                Some(color) => irradiance.extend(color.extend(1.0).to_array().map(half)),
                None => irradiance.extend([0; 4]),
            }
        }
    }
    BakedVolume {
        transform: Mat4::from_scale(size),
        counts,
        irradiance,
        distances: [FAR, half(10_000.0)].repeat(probes as usize * 256),
    }
}

/// Direction of a texel in the square of a probe. Its border repeats what is on
/// the other half of the same side.
fn square_direction(x: u32, y: u32, tile: u32) -> Vec3 {
    let inner = (tile - 2) as i32;
    let (mut x, mut y) = (x as i32 - 1, y as i32 - 1);
    if x < 0 || x >= inner {
        x = x.clamp(0, inner - 1);
        y = inner - 1 - y;
    }
    if y < 0 || y >= inner {
        y = y.clamp(0, inner - 1);
        x = inner - 1 - x;
    }
    let flat = (Vec2::new(x as f32, y as f32) + 0.5) / inner as f32 * 2.0 - 1.0;
    let z = 1.0 - flat.x.abs() - flat.y.abs();
    let folded = if z >= 0.0 {
        flat
    } else {
        (1.0 - Vec2::new(flat.y, flat.x).abs()) * flat.signum()
    };
    folded.extend(z).normalize()
}

/// A picture taken at `position`, whose colors depend on the direction.
fn probe(transform: Mat4, position: Vec3, color: impl Fn(Vec3) -> Vec3) -> BakedProbe {
    let mut texels = Vec::new();
    for mip in 0..BakedLight::PROBE_MIPS {
        let side = BakedLight::PROBE_SIZE >> mip;
        for face in 0..6 {
            for texel in 0..side * side {
                let place = |index| (index as f32 + 0.5) / side as f32 * 2.0 - 1.0;
                let direction = cube_direction(face, place(texel % side), place(texel / side));
                texels.extend(color(direction).extend(1.0).to_array().map(half));
            }
        }
    }
    BakedProbe {
        transform,
        position,
        texels,
    }
}

/// `s` goes to the right of a face and `t` down, both from -1 to 1.
fn cube_direction(face: u32, s: f32, t: f32) -> Vec3 {
    match face {
        0 => Vec3::new(1.0, -t, -s),
        1 => Vec3::new(-1.0, -t, s),
        2 => Vec3::new(s, 1.0, t),
        3 => Vec3::new(s, -1.0, -t),
        4 => Vec3::new(s, -t, 1.0),
        _ => Vec3::new(-s, -t, -1.0),
    }
}

/// Each side in a color of its own: X red and cyan, Y green and magenta, Z blue
/// and yellow. The dark part of each is not black.
fn side_color(direction: Vec3) -> Vec3 {
    let size = direction.abs();
    let axis = if size.x >= size.y && size.x >= size.z {
        0
    } else if size.y >= size.z {
        1
    } else {
        2
    };
    let mut color = Vec3::splat(0.02);
    color[axis] = 1.0;
    if direction[axis] < 0.0 {
        color = 1.02 - color;
    }
    color
}

/// The pixel where a point of the plane Z = 0 appears.
fn pixel(image: &RgbaImage, x: f32, y: f32) -> [u8; 3] {
    let place = |value: f32| ((value / 4.0 + 0.5) * SIZE as f32) as u32;
    let [r, g, b, _] = image.get_pixel(place(x), place(-y)).0;
    [r, g, b]
}

#[track_caller]
fn assert_same(actual: &RgbaImage, expected: &RgbaImage) {
    for (x, y, pixel) in actual.enumerate_pixels() {
        let expected = expected.get_pixel(x, y);
        let close = (0..3).all(|i| pixel.0[i].abs_diff(expected.0[i]) <= 2);
        assert!(close, "({x}, {y}): {pixel:?}, expected {expected:?}");
    }
}

/// Which channels are bright.
fn bright(color: [u8; 3]) -> [bool; 3] {
    let most = color.into_iter().max().unwrap();
    color.map(|value| value > most / 2)
}

/// The sky has the last word only outside of the volume.
#[test]
fn a_volume_takes_the_place_of_the_sky_inside_of_it() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (green, red) = (Vec3::new(0.1, 0.5, 0.2), Vec3::new(0.8, 0.1, 0.1));
    let even = volume(Vec3::new(4.0, 2.0, 2.0), [3, 2, 1], |_, _| Some(green));
    let light = studio.light(&BakedLight {
        volume: Some(even),
        probes: Vec::new(),
    });
    let mut objects = vec![
        sphere(Vec3::new(-1.0, 0.3, 0.0), 0.0, 1.0),
        sphere(Vec3::new(1.0, 0.3, 0.0), 1.0, 0.1),
    ];
    // The background is always the sky, so it must be covered.
    let mut wall = sphere(Vec3::ZERO, 1.0, 0.0);
    wall.shape = Shape::Cube;
    wall.transform =
        Mat4::from_translation(Vec3::NEG_Z * 40.0) * Mat4::from_scale(Vec3::splat(20.0));
    wall.material.color = Vec3::ZERO;
    objects.push(wall);
    let mut lit = scene(red, objects.clone());
    lit.light = light;
    let inside = studio.draw(&lit);
    assert_same(&inside, &studio.draw(&scene(green, objects.clone())));

    for object in &mut objects[..2] {
        object.transform = Mat4::from_translation(Vec3::NEG_Y * 2.4) * object.transform;
    }
    let mut lit = scene(red, objects.clone());
    lit.light = light;
    let outside = studio.draw(&lit);
    assert_same(&outside, &studio.draw(&scene(red, objects)));

    // The handle of another renderer counts as no light.
    let mut other = Studio::new().unwrap();
    assert_same(&other.draw(&lit), &outside);
}

#[test]
fn probes_light_each_side_from_its_direction() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut big = sphere(Vec3::ZERO, 0.0, 1.0);
    big.transform = Mat4::from_scale(Vec3::splat(3.0));
    let mut lit = scene(Vec3::ZERO, vec![big]);
    // The light grows along each axis in turn.
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        let growing = volume(Vec3::splat(4.0), [2, 2, 2], |_, direction| {
            Some(Vec3::splat(0.5 + 0.5 * direction.dot(axis)))
        });
        lit.light = studio.light(&BakedLight {
            volume: Some(growing),
            probes: Vec::new(),
        });
        let image = studio.draw(&lit);
        // From the darkest to the brightest.
        let mut places = [(-1.3, 0.0), (0.0, -1.3), (0.0, 0.0), (0.0, 1.3), (1.3, 0.0)].map(
            |(x, y): (f32, f32)| {
                let normal = Vec3::new(x, y, (1.5 * 1.5 - x * x - y * y).sqrt()) / 1.5;
                (normal.dot(axis), pixel(&image, x, y)[0])
            },
        );
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        for pair in places.windows(2) {
            let [(low, dark), (high, light)] = [pair[0], pair[1]];
            if high - low > 0.1 {
                assert!(light > dark + 15, "{axis}: {places:?}");
            } else {
                assert!(light.abs_diff(dark) <= 6, "{axis}: {places:?}");
            }
        }
    }
}

/// Neither those inside a wall nor those behind one.
#[test]
fn probes_that_do_not_see_a_point_do_not_light_it() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let objects = vec![sphere(Vec3::X * 0.2, 0.0, 1.0)];
    let mut picture = |volume| {
        let mut lit = scene(Vec3::ZERO, objects.clone());
        lit.light = studio.light(&BakedLight {
            volume: Some(volume),
            probes: Vec::new(),
        });
        studio.draw(&lit)
    };
    let size = Vec3::new(4.0, 2.0, 2.0);
    let gray = Vec3::splat(0.4);
    let even = picture(volume(size, [2, 1, 1], |_, _| Some(gray)));
    let buried = volume(size, [2, 1, 1], |probe, _| (probe == 1).then_some(gray));
    assert_same(&picture(buried), &even);

    let mut hidden = volume(size, [2, 1, 1], |probe, _| {
        Some(if probe == 1 { gray } else { Vec3::X * 9.0 })
    });
    // The first one is in a closet.
    let nearby = [half(0.1), half(0.0101)].repeat(256);
    hidden.distances[..512].copy_from_slice(&nearby);
    assert_same(&picture(hidden), &even);
}

#[test]
fn metal_reflects_the_picture_of_its_box() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let light = studio.light(&BakedLight {
        volume: None,
        probes: vec![probe(
            Mat4::from_scale(Vec3::splat(4.0)),
            Vec3::ZERO,
            side_color,
        )],
    });
    let mut big = sphere(Vec3::ZERO, 1.0, 0.0);
    big.transform = Mat4::from_scale(Vec3::splat(3.0));
    let mut lit = scene(Vec3::ZERO, vec![big]);
    lit.light = light;
    let image = studio.draw(&lit);
    // A turn of 45 degrees reflects to the side.
    let side = 1.5 * 0.5_f32.sqrt();
    for ((x, y), expected) in [
        ((0.0, 0.0), [false, false, true]),
        ((side, 0.0), [true, false, false]),
        ((-side, 0.0), [false, true, true]),
        ((0.0, side), [false, true, false]),
        ((0.0, -side), [true, false, true]),
        ((1.47, 0.0), [true, true, false]),
    ] {
        let found = pixel(&image, x, y);
        assert_eq!(bright(found), expected, "({x}, {y}): {found:?}");
    }
}

/// A flat mirror shows what is in front of each of its points, wherever the
/// picture was taken.
#[test]
fn reflections_are_where_the_walls_of_the_box_are() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let size = Vec3::new(4.0, 4.0, 6.0);
    // In the front wall, X > 0.5 is red and the rest is blue.
    let position = Vec3::new(-0.8, 0.6, 1.0);
    let front = |direction: Vec3| {
        let is_red = position.x + direction.x / direction.z * (3.0 - position.z) > 0.5;
        if direction.z > 0.0 && is_red {
            Vec3::X
        } else {
            Vec3::Z
        }
    };
    // The box is turned as a whole, and what it shows turns with it.
    for turn in [Mat4::IDENTITY, Mat4::from_rotation_z(0.3)] {
        let transform = turn * Mat4::from_scale(size);
        let light = studio.light(&BakedLight {
            volume: None,
            probes: vec![probe(transform, position, front)],
        });
        let mut mirror = sphere(Vec3::ZERO, 1.0, 0.0);
        mirror.shape = Shape::Cube;
        mirror.transform = Mat4::from_translation(Vec3::NEG_Z * 1.5);
        mirror.transform *= Mat4::from_scale(Vec3::new(3.0, 3.0, 1.0));
        let mut lit = scene(Vec3::ZERO, vec![mirror]);
        lit.light = light;
        let image = studio.draw(&lit);
        for (x, y) in [(0.3, 0.0), (-1.2, 1.2), (0.3, -1.2)] {
            assert_eq!(
                bright(pixel(&image, x, y)),
                [false, false, true],
                "{x}, {y}"
            );
        }
        for (x, y) in [(0.7, 0.0), (1.2, 1.2), (0.7, -1.2)] {
            assert_eq!(
                bright(pixel(&image, x, y)),
                [true, false, false],
                "{x}, {y}"
            );
        }
    }
}

#[test]
fn broken_light_is_refused() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut broken = volume(Vec3::ONE, [1, 1, 1], |_, _| Some(Vec3::ONE));
    broken.irradiance.pop();
    let light = BakedLight {
        volume: Some(broken),
        probes: Vec::new(),
    };
    let result = studio.renderer.add_light(&studio.gpu, &light);
    assert!(matches!(result, Err(RenderError::InvalidLight(_))));
}
