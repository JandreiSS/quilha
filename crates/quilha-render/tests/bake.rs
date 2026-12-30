//! Light worked out ahead of time: how it is shown, with light made up here, and
//! how it is found, in rooms simple enough to know the answer.
//!
//! `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

use glam::{Mat4, Vec2, Vec3};
use quilha_render::{
    BakeSettings, BakedLight, BakedProbe, BakedVolume, Camera, Effects, Fog, Gpu, Light,
    LightHandle, LightKind, LightVolume, Material, Object, OffscreenTarget, Projection,
    ReflectionProbe, RenderError, Renderer, RgbaImage, Scene, Shape, Sky, Sun, View,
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

    fn bake(&mut self, scene: &Scene, volume: LightVolume) -> BakedVolume {
        let settings = BakeSettings {
            volume: Some(volume),
            probes: Vec::new(),
        };
        let light = self.renderer.bake(&self.gpu, scene, &settings).unwrap();
        light.validate().unwrap();
        light.volume.unwrap()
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

/// Opposite of [`half`].
fn whole(half: u16) -> f32 {
    let magnitude = f32::from_bits(u32::from(half & 0x7FFF) << 13);
    let value = magnitude * 2.0_f32.powi(112);
    if half & 0x8000 == 0 { value } else { -value }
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
/// light of a probe in a direction.
fn volume(size: Vec3, counts: [u32; 3], color: impl Fn(u32, Vec3) -> Vec3) -> BakedVolume {
    let probes = counts.iter().product();
    let mut irradiance = Vec::new();
    for probe in 0..probes {
        for texel in 0..64 {
            let direction = square_direction(texel % 8, texel / 8, 8);
            let color = color(probe, direction);
            irradiance.extend(color.extend(1.0).to_array().map(half));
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
    let even = volume(Vec3::new(4.0, 2.0, 2.0), [3, 2, 1], |_, _| green);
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

/// The air inside of the volume has its light, not that of the sky.
#[test]
fn a_volume_lights_the_fog_inside_of_it() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (green, red) = (Vec3::new(0.1, 0.5, 0.2), Vec3::new(0.8, 0.1, 0.1));
    let even = volume(Vec3::splat(20.0), [2, 2, 2], |_, _| green);
    let light = studio.light(&BakedLight {
        volume: Some(even),
        probes: Vec::new(),
    });
    let wall = block(Vec3::NEG_Z * 5.0, Vec3::new(10.0, 10.0, 1.0), Vec3::ZERO);
    let foggy = |sky_color| {
        let mut scene = scene(sky_color, vec![wall]);
        scene.fog = Some(Fog {
            color: Vec3::ONE,
            density: 0.1,
            anisotropy: 0.0,
        });
        scene
    };
    let mut lit = foggy(red);
    lit.light = light;
    assert_same(&studio.draw(&lit), &studio.draw(&foggy(green)));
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
            Vec3::splat(0.5 + 0.5 * direction.dot(axis))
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
    let even = picture(volume(size, [2, 1, 1], |_, _| gray));
    let mut hidden = volume(size, [2, 1, 1], |probe, _| {
        if probe == 1 { gray } else { Vec3::X * 9.0 }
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
    let mut broken = volume(Vec3::ONE, [1, 1, 1], |_, _| Vec3::ONE);
    broken.irradiance.pop();
    let light = BakedLight {
        volume: Some(broken),
        probes: Vec::new(),
    };
    let result = studio.renderer.add_light(&studio.gpu, &light);
    assert!(matches!(result, Err(RenderError::InvalidLight(_))));
}

/// The light volume that fills a [`room`] of this size.
fn inside(size: Vec3, spacing: f32) -> LightVolume {
    LightVolume {
        transform: Mat4::from_scale(size),
        spacing,
    }
}

/// Six thick walls around a box in the origin: `-X`, `+X`, `-Y`, `+Y`, `-Z` and
/// `+Z`.
fn room(size: Vec3) -> Vec<Object> {
    let mut walls = Vec::new();
    for axis in 0..3 {
        for side in [-1.0, 1.0] {
            // Each one goes past the corners.
            let mut scale = size + 1.0;
            scale[axis] = 0.5;
            let mut center = Vec3::ZERO;
            center[axis] = side * (size[axis] * 0.5 + 0.25);
            walls.push(block(center, scale, Vec3::splat(0.5)));
        }
    }
    walls
}

fn block(center: Vec3, size: Vec3, color: Vec3) -> Object {
    Object {
        shape: Shape::Cube,
        transform: Mat4::from_translation(center) * Mat4::from_scale(size),
        material: Material {
            color,
            roughness: 1.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Under a strong sky and a strong sun, which nothing outside is dark for.
fn outdoors(objects: Vec<Object>) -> Scene {
    let mut scene = scene(Vec3::splat(10.0), objects);
    scene.sun = Sun {
        direction: Vec3::new(0.8, -0.5, -0.3),
        color: Vec3::splat(30.0),
        shadow_distance: 0.0,
    };
    scene
}

/// Whether a probe is outside of things.
fn is_free(volume: &BakedVolume, probe: usize) -> bool {
    let square = &volume.irradiance[probe * 256..][..256];
    let marks: Vec<_> = square.iter().skip(3).step_by(4).copied().collect();
    assert!(marks.iter().all(|&mark| mark == marks[0]), "{marks:?}");
    assert!([0, half(1.0)].contains(&marks[0]), "{marks:?}");
    marks[0] != 0
}

/// Light that a probe finds on average.
fn found(volume: &BakedVolume, probe: usize) -> Vec3 {
    let square = &volume.irradiance[probe * 256..][..256];
    let mut sum = Vec3::ZERO;
    for texel in square.as_chunks::<4>().0 {
        let [r, g, b, _] = texel.map(whole);
        sum += Vec3::new(r, g, b);
    }
    sum / 64.0
}

#[test]
fn no_light_gets_into_a_closed_room() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let size = Vec3::new(3.0, 2.0, 2.0);
    let volume = studio.bake(&outdoors(room(size)), inside(size, 0.75));
    assert_eq!(volume.counts, [4, 3, 3]);
    for probe in 0..36 {
        assert!(is_free(&volume, probe));
        let light = found(&volume, probe);
        assert!(light.max_element() < 1e-3, "{probe}: {light}");
    }
}

/// Each bounce keeps the same part of the light, so it adds up to a known sum,
/// also around a probe inside of something.
#[test]
fn light_bounces_until_it_fades() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let size = Vec3::new(2.0, 1.5, 1.0);
    let mut walls = room(size);
    walls.push(block(
        Vec3::new(0.75, 0.0, 0.25),
        Vec3::splat(0.3),
        Vec3::splat(0.5),
    ));
    for wall in &mut walls {
        wall.material.emissive = Vec3::new(1.0, 0.5, 0.0);
    }
    let volume = studio.bake(&scene(Vec3::ZERO, walls), inside(size, 0.5));
    let expected = Vec3::new(2.0, 1.0, 0.0);
    let probes = volume.counts.iter().product::<u32>() as usize;
    let hidden = (0..probes).filter(|&probe| !is_free(&volume, probe));
    assert_eq!(hidden.count(), 1);
    for probe in 0..probes {
        let light = found(&volume, probe);
        let error = (light - expected).abs().max_element();
        assert!(error < 0.2, "{probe}: {light}");
    }
    // Everything is within reach, and no farther than the size of the room.
    let far = volume.distances.as_chunks::<2>().0;
    let far = far.iter().map(|&[mean, _]| whole(mean));
    assert!(far.into_iter().all(|mean| (0.1..2.0).contains(&mean)));
}

#[test]
fn probes_inside_things_are_marked() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let size = Vec3::new(3.0, 1.0, 1.0);
    let mut objects = room(size);
    objects.push(block(Vec3::X, Vec3::splat(0.6), Vec3::ONE));
    // A mirrored block is as solid as any other.
    let mut mirrored = block(Vec3::NEG_X, Vec3::splat(0.6), Vec3::ONE);
    mirrored.transform *= Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
    objects.push(mirrored);
    let volume = studio.bake(&outdoors(objects), inside(size, 1.0));
    let free = [0, 1, 2].map(|probe| is_free(&volume, probe));
    assert_eq!(free, [false, true, false]);
}

/// The sky and the sun come in through a window, and what is in front of it
/// lights the rest.
#[test]
fn light_from_a_window_takes_the_color_of_what_it_finds() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let size = Vec3::new(3.0, 2.0, 2.0);
    let mut picture = |color| {
        let mut objects = room(size);
        // The upper half of the wall of -X.
        objects[0] = block(
            Vec3::new(-1.75, -0.75, 0.0),
            Vec3::new(0.5, 1.5, 3.0),
            Vec3::splat(0.5),
        );
        objects[1].material.color = color;
        studio.bake(&outdoors(objects), inside(size, 0.5))
    };
    let red = picture(Vec3::new(0.8, 0.1, 0.1));
    assert!(red == picture(Vec3::new(0.8, 0.1, 0.1)), "always the same");
    let gray = picture(Vec3::splat(0.5));
    let [across, up, _] = red.counts.map(|count| count as usize);
    for y in 0..up {
        let last = y * across + across - 1;
        let [red, gray] = [&red, &gray].map(|volume| found(volume, last));
        assert!(gray.min_element() > 0.05, "{y}: {gray}");
        assert!(red.x > red.y * 1.3, "{y}: {red}");
        assert!((gray.x - gray.y).abs() < 0.01 * gray.x, "{y}: {gray}");
    }
}

/// The colors of a mip of a baked picture, face by face.
fn mip_colors(probe: &BakedProbe, mip: u32) -> Vec<Vec3> {
    let texels = |mip: u32| (BakedLight::PROBE_SIZE >> mip).pow(2) as usize * 6;
    let start = (0..mip).map(texels).sum::<usize>();
    let numbers = probe.texels.as_chunks::<4>().0;
    let colors = numbers[start..start + texels(mip)].iter();
    colors
        .map(|texel| Vec3::from_slice(&texel.map(whole)[..3]))
        .collect()
}

/// Each wall shines in the color of its side, and nothing else does.
#[test]
fn baked_reflections_show_the_walls_around() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let size = Vec3::splat(4.0);
    let mut walls = room(size);
    for (wall, side) in walls.iter_mut().zip([
        Vec3::NEG_X,
        Vec3::X,
        Vec3::NEG_Y,
        Vec3::Y,
        Vec3::NEG_Z,
        Vec3::Z,
    ]) {
        wall.material.color = Vec3::ZERO;
        wall.material.emissive = side_color(side);
    }
    let settings = BakeSettings {
        volume: None,
        probes: vec![ReflectionProbe {
            transform: Mat4::from_scale(size),
            position: Vec3::new(0.4, -0.3, 0.2),
        }],
    };
    let light = studio
        .renderer
        .bake(&studio.gpu, &scene(Vec3::ZERO, walls), &settings)
        .unwrap();
    light.validate().unwrap();

    let mut big = sphere(Vec3::ZERO, 1.0, 0.0);
    big.transform = Mat4::from_scale(Vec3::splat(3.0));
    // Without the walls, which are in front of the camera.
    let mut lit = scene(Vec3::ZERO, vec![big]);
    lit.light = studio.light(&light);
    let image = studio.draw(&lit);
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

    // The middle of +Z takes the color of the other sides as it gets rougher.
    let middle = |mip| {
        let side = (BakedLight::PROBE_SIZE >> mip) as usize;
        mip_colors(&light.probes[0], mip)[side * side * 4 + side * side / 2 + side / 2]
    };
    let mut last = 0.0;
    for mip in 0..BakedLight::PROBE_MIPS {
        let red = middle(mip).x;
        assert!(red >= last - 1e-3, "{mip}: {red} after {last}");
        last = red;
    }
    assert!(middle(0).x < 0.03 && last > 0.1, "{last}");

    // From +Z to +X, no step is larger than those inside of the faces.
    let (mip, side) = (3, 16);
    let colors = mip_colors(&light.probes[0], mip);
    let row = side * side / 2;
    let across: Vec<_> = (0..side)
        .map(|x| colors[side * side * 4 + row + x])
        .chain((0..side).map(|x| colors[row + x]))
        .collect();
    let steps: Vec<_> = across.windows(2).map(|w| w[0].distance(w[1])).collect();
    let seam = steps[side - 1];
    let around = steps[side - 2].max(steps[side]);
    assert!(seam < around * 1.5, "{seam} next to {around}");
}

/// The walls of the picture are lit by the volume, and blurring keeps the light.
#[test]
fn baked_reflections_have_the_light_of_the_volume() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let size = Vec3::new(2.0, 1.5, 1.0);
    let mut walls = room(size);
    for wall in &mut walls {
        wall.material.emissive = Vec3::new(1.0, 0.5, 0.0);
    }
    let settings = BakeSettings {
        volume: Some(inside(size, 0.5)),
        probes: vec![ReflectionProbe {
            transform: Mat4::from_scale(size),
            position: Vec3::ZERO,
        }],
    };
    let light = studio
        .renderer
        .bake(&studio.gpu, &scene(Vec3::ZERO, walls), &settings)
        .unwrap();
    let expected = Vec3::new(2.0, 1.0, 0.0);
    for mip in 0..BakedLight::PROBE_MIPS {
        for color in mip_colors(&light.probes[0], mip) {
            let error = (color - expected).abs().max_element();
            assert!(error < 0.2, "{mip}: {color}");
        }
    }
}

/// The probes around it are dark, but across walls.
#[test]
fn a_lit_closet_keeps_its_light() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let size = Vec3::new(3.0, 3.0, 1.0);
    let mut objects = room(size);
    for side in [-0.45, 0.45] {
        let color = Vec3::splat(0.5);
        objects.push(block(Vec3::X * side, Vec3::new(0.1, 1.0, 1.0), color));
        objects.push(block(Vec3::Y * side, Vec3::new(1.0, 0.1, 1.0), color));
    }
    let mut scene = scene(Vec3::ZERO, objects);
    scene.lights.push(Light {
        position: Vec3::ZERO,
        color: Vec3::ONE,
        range: 5.0,
        kind: LightKind::Point,
        shadows: true,
    });
    let volume = studio.bake(&scene, inside(size, 1.0));
    assert_eq!(volume.counts, [3, 3, 1]);
    for probe in 0..9 {
        let light = found(&volume, probe).x;
        assert!((light > 0.1) == (probe == 4), "{probe}: {light}");
    }
}

#[test]
fn a_reflection_probe_inside_of_something_is_refused() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let size = Vec3::splat(3.0);
    let mut objects = room(size);
    objects.push(block(Vec3::X, Vec3::splat(0.6), Vec3::ONE));
    let scene = outdoors(objects);
    let mut bake = |position| {
        let settings = BakeSettings {
            volume: None,
            probes: vec![ReflectionProbe {
                transform: Mat4::from_scale(size),
                position,
            }],
        };
        studio.renderer.bake(&studio.gpu, &scene, &settings)
    };
    let message = bake(Vec3::X).unwrap_err().to_string();
    assert!(
        message.contains("[1, 0, 0]") && message.contains("offset"),
        "{message}"
    );
    bake(Vec3::X * 0.6).unwrap();
}

/// The squares of such distances do not fit in half floats.
#[test]
fn enormous_volumes_stay_finite() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let volume = inside(Vec3::splat(4000.0), 2000.0);
    // Validated by the helper.
    let volume = studio.bake(&scene(Vec3::ONE, Vec::new()), volume);
    assert_eq!(volume.counts, [2, 2, 2]);
}

#[test]
fn settings_that_cannot_work_are_explained() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut refused = |volume, expected: &str| {
        let settings = BakeSettings {
            volume,
            probes: Vec::new(),
        };
        let result = studio
            .renderer
            .bake(&studio.gpu, &Scene::default(), &settings);
        let message = result.unwrap_err().to_string();
        assert!(message.contains(expected), "{message}");
    };
    refused(None, "no light volume");
    refused(Some(inside(Vec3::X, 1.0)), "flat");
    refused(Some(inside(Vec3::ONE, 0.0)), "more than 0");
    refused(Some(inside(Vec3::splat(10.0), 0.25)), "64000 probes");
    // Enough for 20 probes along each side.
    refused(Some(inside(Vec3::splat(10.0), 0.25)), "0.51 meters");
}

#[test]
fn a_lost_gpu_bakes_no_dark_light() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    studio.gpu.device().destroy();
    let settings = BakeSettings {
        volume: Some(inside(Vec3::splat(2.0), 1.0)),
        probes: Vec::new(),
    };
    let baked = studio
        .renderer
        .bake(&studio.gpu, &scene(Vec3::ONE, Vec::new()), &settings);
    let error = baked.unwrap_err();
    assert!(matches!(error, RenderError::DeviceLost(_)), "{error}");
}
