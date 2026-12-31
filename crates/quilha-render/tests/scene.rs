//! Draws small scenes without a window and checks pixels against values worked
//! out here, so the result does not depend on the GPU vendor.
//!
//! `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

mod common;

use std::f32::consts::PI;

use common::{Surface, blurred, gathered};
use glam::{Mat3, Mat4, Vec2, Vec3, Vec3Swizzles, Vec4};
use image::Rgba;
use quilha_render::{
    Camera, ColorSpace, Effects, Filter, Gpu, Light, LightKind, Material, MaterialData,
    MaterialHandle, MeshData, MeshHandle, MeshInstance, Object, OffscreenTarget, Projection,
    RenderError, Renderer, RgbaImage, Sampling, Scene, Shape, Sky, Sun, TextureData, TextureHandle,
    Vertex, View, Wrap,
};

/// Side of the images, in pixels.
const SIZE: u32 = 64;
/// Largest accepted difference per channel, for rounding in the GPU.
const TOLERANCE: u8 = 2;

struct Studio {
    gpu: Gpu,
    renderer: Renderer,
    /// How many times [`Studio::draw_centers`] was used.
    shots: u64,
}

impl Studio {
    /// Returns `None`, with a message, when this computer has no usable GPU.
    fn new() -> Option<Self> {
        match Gpu::headless() {
            Ok(gpu) => Some(Self {
                renderer: Renderer::new(&gpu, OffscreenTarget::FORMAT),
                gpu,
                shots: 0,
            }),
            Err(RenderError::NoAdapter { .. })
                if std::env::var("QUILHA_REQUIRE_GPU").is_ok_and(|value| value == "1") =>
            {
                panic!("QUILHA_REQUIRE_GPU=1, but there is no GPU")
            }
            Err(RenderError::NoAdapter { .. }) => {
                eprintln!("SKIPPED: no GPU available");
                None
            }
            Err(error) => panic!("{error}"),
        }
    }

    fn draw_sized(&mut self, scene: &Scene, size: u32) -> RgbaImage {
        self.draw_rectangle(scene, (size, size))
    }

    fn draw_rectangle(&mut self, scene: &Scene, (width, height): (u32, u32)) -> RgbaImage {
        OffscreenTarget::new(&self.gpu, width, height)
            .unwrap()
            .capture(&self.gpu, &mut self.renderer, View::Scene(scene))
            .unwrap()
    }

    fn draw(&mut self, scene: &Scene) -> RgbaImage {
        self.draw_sized(scene, SIZE)
    }

    /// Only what is in the center of each pixel, without smooth edges. For light
    /// that changes a lot inside a pixel, whose average is something else.
    fn draw_centers(&mut self, scene: &Scene) -> RgbaImage {
        let mut scene = scene.clone();
        // Unlike the last one, so nothing goes on from it.
        self.shots += 1;
        scene.camera.shot = self.shots;
        OffscreenTarget::new(&self.gpu, SIZE, SIZE)
            .unwrap()
            .frame(&self.gpu, &mut self.renderer, View::Scene(&scene))
            .unwrap()
    }

    fn quad(&mut self) -> MeshHandle {
        self.renderer.add_mesh(&self.gpu, &quad()).unwrap()
    }

    fn material(&mut self, data: MaterialData) -> MaterialHandle {
        self.renderer.add_material(&self.gpu, data).unwrap()
    }

    fn try_texture(
        &mut self,
        image: &RgbaImage,
        color_space: ColorSpace,
        filter: Filter,
    ) -> Result<TextureHandle, RenderError> {
        let data = TextureData {
            image,
            color_space,
            sampling: Sampling {
                filter,
                ..Default::default()
            },
        };
        self.renderer.add_texture(&self.gpu, data)
    }

    fn color_texture(&mut self, image: &RgbaImage, filter: Filter) -> Option<TextureHandle> {
        Some(self.try_texture(image, ColorSpace::Srgb, filter).unwrap())
    }
}

/// One meter wide, facing `+Z`, with the whole image upright on it.
fn quad() -> MeshData {
    let vertices = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)]
        .map(|(u, v)| Vertex {
            position: Vec3::new(u - 0.5, 0.5 - v, 0.0),
            normal: Vec3::Z,
            uv: Vec2::new(u, v),
        })
        .to_vec();
    MeshData {
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}

/// Seen from `+Z`, `height` meters fit in the image and everything receives a
/// white light of strength 1.
fn evenly_lit(height: f32) -> Scene {
    Scene {
        camera: Camera {
            position: Vec3::new(0.0, 0.0, 5.0),
            projection: Projection::Orthographic {
                height,
                far: 1000.0,
            },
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
        effects: Effects::NONE,
        ..Default::default()
    }
}

/// Dark, except for a sun of strength 1 in the direction of `to_sun`.
fn sunlit(to_sun: Vec3) -> Scene {
    Scene {
        sun: Sun {
            direction: -to_sun,
            color: Vec3::splat(PI),
            ..Default::default()
        },
        sky: Sky {
            zenith: Vec3::ZERO,
            horizon: Vec3::ZERO,
            ground: Vec3::ZERO,
        },
        ..evenly_lit(2.0)
    }
}

/// Matte plastic of this color, facing the camera.
fn matte(color: [f32; 3]) -> Surface {
    Surface {
        color: color.into(),
        metallic: 0.0,
        roughness: 1.0,
        normal: Vec3::Z,
        view: Vec3::Z,
    }
}

/// What [`evenly_lit`] shows of a matte color.
fn under_sky(color: [f32; 3]) -> [f32; 3] {
    matte(color).lit(Vec3::Z, 0.0, 1.0)
}

/// What [`sunlit`] shows of a matte gray, with the sun behind the camera.
fn under_sun(gray: f32) -> [f32; 3] {
    matte([gray; 3]).lit(Vec3::Z, PI, 0.0)
}

fn instance(mesh: MeshHandle, material: MaterialHandle, transform: Mat4) -> MeshInstance {
    MeshInstance {
        mesh,
        material,
        transform,
        key: 0,
        pose: None,
        sight: Default::default(),
    }
}

/// The bytes the shader writes for a linear color: AgX, as in `tonemap.wgsl`.
fn shown_color(linear: [f32; 3]) -> [u8; 3] {
    let to_agx = Mat3::from_cols(
        Vec3::new(0.842_479_1, 0.042_328_224, 0.042_375_655),
        Vec3::new(0.078_433_6, 0.878_468_6, 0.078_433_6),
        Vec3::new(0.079_223_745, 0.079_166_13, 0.879_143),
    );
    let curve = |value: f32| {
        let x = ((value.max(1e-10).log2() + 12.47393) / 16.5).clamp(0.0, 1.0);
        let terms = [-0.00232, 0.1191, 0.4298, -6.868, 31.96, -40.14, 15.5];
        let y = terms.iter().rev().fold(0.0, |sum, term| sum * x + term);
        y.max(0.0).powf(1.2)
    };
    let contrasted = Vec3::from_array((to_agx * Vec3::from_array(linear)).to_array().map(curve));
    let luminance = Vec3::splat(contrasted.dot(Vec3::new(0.2126, 0.7152, 0.0722)));
    let saturated = to_agx.inverse() * luminance.lerp(contrasted, 1.15);
    saturated
        .to_array()
        .map(|value| linear_to_srgb(value.clamp(0.0, 1.0).powf(2.2)))
}

/// The same for a gray.
fn shown(linear: f32) -> u8 {
    shown_color([linear; 3])[0]
}

fn linear_to_srgb(linear: f32) -> u8 {
    let encoded = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round() as u8
}

fn srgb_to_linear(byte: u8) -> f32 {
    let value = f32::from(byte) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

#[track_caller]
fn assert_color(image: &RgbaImage, (x, y): (u32, u32), linear: [f32; 3]) {
    let expected = shown_color(linear);
    let actual = image.get_pixel(x, y).0;
    let close = (0..3).all(|i| actual[i].abs_diff(expected[i]) <= TOLERANCE);
    assert!(close, "({x}, {y}): {actual:?}, expected {expected:?}");
}

const CENTER: (u32, u32) = (SIZE / 2, SIZE / 2);
const CORNER: (u32, u32) = (1, 1);

#[test]
fn textures_appear_upright_with_their_colors() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let corners = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [0, 0, 0, 255],
    ];
    let image = RgbaImage::from_fn(2, 2, |x, y| Rgba(corners[(y * 2 + x) as usize]));
    let base_color_texture = studio.color_texture(&image, Filter::Nearest);
    let material = studio.material(MaterialData {
        base_color_texture,
        ..Default::default()
    });
    let mut scene = evenly_lit(1.0);
    let mesh = studio.quad();
    scene.meshes.push(instance(mesh, material, Mat4::IDENTITY));
    let picture = studio.draw(&scene);
    for (index, color) in corners.into_iter().enumerate() {
        let (x, y) = (index as u32 % 2, index as u32 / 2);
        let linear = [0, 1, 2].map(|i| srgb_to_linear(color[i]));
        // Next to the outer corner and next to the center of the image.
        for (x, y) in [
            (x * (SIZE - 5) + 2, y * (SIZE - 5) + 2),
            (SIZE / 2 - 3 + x * 5, SIZE / 2 - 3 + y * 5),
        ] {
            assert_color(&picture, (x, y), under_sky(linear));
        }
    }
}

#[test]
fn color_textures_are_srgb_and_multiply_the_factor() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let gray = RgbaImage::from_pixel(4, 4, Rgba([128, 200, 40, 255]));
    let texture = studio.color_texture(&gray, Filter::Linear);
    let linear = [128, 200, 40].map(srgb_to_linear);
    let factor = Vec3::new(1.0, 0.5, 0.8);
    let expected = [0, 1, 2].map(|i| linear[i] * factor[i]);
    let base = MaterialData {
        base_color: factor.extend(1.0),
        base_color_texture: texture,
        ..Default::default()
    };
    let emissive = MaterialData {
        base_color: Vec3::ZERO.extend(1.0),
        metallic: 1.0,
        emissive: factor,
        emissive_texture: texture,
        ..Default::default()
    };
    let mesh = studio.quad();
    for (data, expected) in [(base, under_sky(expected)), (emissive, expected)] {
        let material = studio.material(data);
        let mut scene = evenly_lit(1.0);
        scene.meshes.push(instance(mesh, material, Mat4::IDENTITY));
        assert_color(&studio.draw(&scene), CENTER, expected);
    }
}

#[test]
fn distant_textures_use_mipmaps_averaged_in_linear_space() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mesh = studio.quad();
    let checker = RgbaImage::from_fn(256, 256, |x, y| {
        let value = if (x + y) % 2 == 0 { 255 } else { 0 };
        Rgba([value, value, value, 255])
    });
    for filter in [Filter::Linear, Filter::Nearest] {
        let base_color_texture = studio.color_texture(&checker, filter);
        let material = studio.material(MaterialData {
            base_color_texture,
            ..Default::default()
        });
        // Each pixel of the image covers 16 x 16 texels.
        let mut scene = evenly_lit(4.0);
        scene.meshes.push(instance(mesh, material, Mat4::IDENTITY));
        let picture = studio.draw(&scene);
        for x in SIZE / 2 - 7..SIZE / 2 + 7 {
            for y in SIZE / 2 - 7..SIZE / 2 + 7 {
                assert_color(&picture, (x, y), under_sky([0.5; 3]));
            }
        }
    }
}

/// Halving an odd size by taking one sample per pixel would skip texels.
#[test]
fn mipmaps_of_odd_sizes_use_every_texel() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let image = RgbaImage::from_fn(3, 3, |x, y| {
        let value = if (x, y) == (1, 1) { 255 } else { 0 };
        Rgba([value, value, value, 255])
    });
    let base_color_texture = studio.color_texture(&image, Filter::Linear);
    let material = studio.material(MaterialData {
        base_color_texture,
        ..Default::default()
    });
    // The mesh covers exactly the pixel in the middle.
    let mut scene = evenly_lit(65.0);
    let mesh = studio.quad();
    scene.meshes.push(instance(mesh, material, Mat4::IDENTITY));
    assert_color(
        &studio.draw_sized(&scene, 65),
        (32, 32),
        under_sky([0.0625; 3]),
    );
}

#[test]
fn alpha_cutoff_removes_only_what_is_below_it() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mesh = studio.quad();
    let image = RgbaImage::from_fn(2, 1, |x, _| Rgba([0, 0, 0, [100, 200][x as usize]]));
    let base_color_texture = studio.color_texture(&image, Filter::Nearest);
    let (left, right) = ((SIZE / 4, SIZE / 2), (SIZE * 3 / 4, SIZE / 2));
    // Opacities are about 0.39 and 0.78, times the factor.
    for (factor, alpha_cutoff, left_visible, right_visible) in [
        (1.0, None, true, true),
        (1.0, Some(0.3), true, true),
        (1.0, Some(0.5), false, true),
        (0.5, Some(0.5), false, false),
        (0.0, None, true, true),
    ] {
        let material = studio.material(MaterialData {
            base_color: Vec4::new(1.0, 1.0, 1.0, factor),
            base_color_texture,
            alpha_cutoff,
            ..Default::default()
        });
        let mut scene = evenly_lit(1.0);
        scene.meshes.push(instance(mesh, material, Mat4::IDENTITY));
        let picture = studio.draw(&scene);
        for (point, visible) in [(left, left_visible), (right, right_visible)] {
            // The mesh is black in front of a bright sky.
            let dark = picture.get_pixel(point.0, point.1).0[0] < 100;
            assert_eq!(dark, visible, "{factor}, {alpha_cutoff:?}, {point:?}");
        }
    }
}

#[test]
fn back_faces_appear_and_take_light_only_when_double_sided() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mesh = studio.quad();
    // Facing away from the camera, turned or mirrored. The sun is behind the
    // camera, so it only lights normals that point to the camera.
    for transform in [
        Mat4::from_rotation_y(PI),
        Mat4::from_rotation_y(PI) * Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)),
    ] {
        for (double_sided, expected) in [(false, [0.0; 3]), (true, under_sun(0.5))] {
            let material = studio.material(MaterialData {
                base_color: Vec4::new(0.5, 0.5, 0.5, 1.0),
                double_sided,
                ..Default::default()
            });
            let mut scene = sunlit(Vec3::Z);
            scene.meshes.push(instance(mesh, material, transform));
            assert_color(&studio.draw(&scene), CENTER, expected);
        }
    }
}

#[test]
fn mirrored_transforms_still_show_the_outside() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mirror = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
    let mesh = studio.quad();
    for double_sided in [false, true] {
        let material = studio.material(MaterialData {
            base_color: Vec4::new(0.5, 0.5, 0.5, 1.0),
            double_sided,
            ..Default::default()
        });
        for transform in [Mat4::IDENTITY, mirror] {
            let mut scene = sunlit(Vec3::Z);
            scene.meshes.push(instance(mesh, material, transform));
            assert_color(&studio.draw(&scene), CENTER, under_sun(0.5));
        }
    }
    for transform in [Mat4::IDENTITY, mirror] {
        let mut scene = sunlit(Vec3::Z);
        scene.objects.push(Object {
            shape: Shape::Cube,
            transform,
            material: Material {
                color: Vec3::splat(0.5),
                roughness: 1.0,
                ..Default::default()
            },
            ..Default::default()
        });
        assert_color(&studio.draw(&scene), CENTER, under_sun(0.5));
    }
}

#[test]
fn invalid_resources_return_errors() {
    let (Some(mut studio), Some(mut other)) = (Studio::new(), Studio::new()) else {
        return;
    };
    let mut mesh = quad();
    mesh.indices[0] = 99;
    let error = studio.renderer.add_mesh(&studio.gpu, &mesh).unwrap_err();
    assert!(matches!(error, RenderError::InvalidMesh(_)), "{error}");

    for (width, height) in [(0, 0), (0, 4), (1 << 17, 1)] {
        let image = RgbaImage::new(width, height);
        let error = studio
            .try_texture(&image, ColorSpace::Srgb, Filter::Linear)
            .unwrap_err();
        assert!(matches!(error, RenderError::InvalidSize { .. }), "{error}");
    }

    let image = RgbaImage::new(1, 1);
    let texture = |studio: &mut Studio, color_space| {
        Some(
            studio
                .try_texture(&image, color_space, Filter::Linear)
                .unwrap(),
        )
    };
    let srgb = texture(&mut studio, ColorSpace::Srgb);
    let linear = texture(&mut studio, ColorSpace::Linear);
    let foreign = texture(&mut other, ColorSpace::Srgb);
    let plain = MaterialData::default();
    let slots = |srgb, linear| {
        [
            MaterialData {
                base_color_texture: srgb,
                ..plain
            },
            MaterialData {
                emissive_texture: srgb,
                ..plain
            },
            MaterialData {
                normal_texture: linear,
                ..plain
            },
            MaterialData {
                metallic_roughness_texture: linear,
                ..plain
            },
        ]
    };
    for data in slots(srgb, linear) {
        studio.material(data);
    }
    for data in slots(linear, srgb) {
        let error = studio.renderer.add_material(&studio.gpu, data).unwrap_err();
        assert!(
            matches!(error, RenderError::WrongColorSpace { .. }),
            "{error}"
        );
    }
    for data in slots(foreign, foreign) {
        let error = studio.renderer.add_material(&studio.gpu, data).unwrap_err();
        assert!(matches!(error, RenderError::ForeignTexture(_)), "{error}");
    }
    let data = MaterialData {
        roughness: f32::NAN,
        ..plain
    };
    let error = studio.renderer.add_material(&studio.gpu, data).unwrap_err();
    assert!(
        matches!(error, RenderError::InvalidMaterial("roughness")),
        "{error}"
    );
}

#[test]
fn handles_from_another_renderer_are_left_out() {
    let (Some(mut studio), Some(mut other)) = (Studio::new(), Studio::new()) else {
        return;
    };
    let gray = |value| MaterialData {
        base_color: Vec3::splat(value).extend(1.0),
        ..Default::default()
    };
    let (mesh, material) = (studio.quad(), studio.material(gray(0.5)));
    // The same positions in the lists of both renderers.
    let (foreign_mesh, foreign_material) = (other.quad(), other.material(gray(0.1)));
    assert_ne!(mesh, foreign_mesh);

    let mut scene = evenly_lit(1.0);
    let left = Mat4::from_translation(Vec3::new(-0.5, 0.0, 0.0));
    let right = Mat4::from_translation(Vec3::new(0.5, 0.0, 0.0));
    scene.meshes = vec![
        instance(foreign_mesh, material, left),
        instance(mesh, foreign_material, left),
        instance(mesh, material, right),
    ];
    let picture = studio.draw(&scene);
    let sky = [1.0; 3];
    assert_color(&picture, (SIZE / 4, SIZE / 2), sky);
    // The ones left out must not shift the transforms of the others.
    assert_color(&picture, (SIZE * 3 / 4, SIZE / 2), under_sky([0.5; 3]));
}

#[test]
fn orthographic_size_and_color_ignore_the_distance() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mesh = studio.quad();
    let material = studio.material(MaterialData {
        base_color: Vec4::new(0.1, 0.1, 0.1, 1.0),
        ..Default::default()
    });
    let mut pictures = [0.0, -500.0].map(|z| {
        let mut scene = evenly_lit(2.0);
        let transform = Mat4::from_translation(Vec3::new(0.0, 0.0, z));
        scene.meshes.push(instance(mesh, material, transform));
        studio.draw(&scene)
    });
    for picture in &mut pictures {
        assert_color(picture, CENTER, under_sky([0.1; 3]));
        // One meter out of two takes half of the image on each axis.
        let dark = picture.pixels().filter(|pixel| pixel.0[0] < 150).count() as u32;
        assert_eq!(dark, (SIZE / 2).pow(2));
    }
    assert!(pictures[0] == pictures[1]);
}

/// All rays of an orthographic camera are parallel, so a flat polished surface
/// reflects the sun evenly.
#[test]
fn orthographic_highlight_is_even_on_flat_surfaces() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mesh = studio.quad();
    let material = studio.material(MaterialData {
        base_color: Vec4::new(0.0, 0.0, 0.0, 1.0),
        roughness: 0.4,
        ..Default::default()
    });
    let mut scene = sunlit(Vec3::new(0.3, 0.2, 1.0));
    scene.camera.position.z = 1.0;
    let scale = Mat4::from_scale(Vec3::splat(4.0));
    scene.meshes.push(instance(mesh, material, scale));
    let picture = studio.draw(&scene);
    let center = *picture.get_pixel(CENTER.0, CENTER.1);
    assert!(center.0[0] > 20, "no highlight: {center:?}");
    for pixel in picture.pixels() {
        assert!(
            pixel.0[0].abs_diff(center.0[0]) <= 1,
            "{pixel:?}, {center:?}"
        );
    }
}

#[test]
fn orthographic_camera_shows_the_sky_behind_everything() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mesh = studio.quad();
    let material = studio.material(MaterialData {
        // Black metal reflects nothing.
        base_color: Vec4::new(0.0, 0.0, 0.0, 1.0),
        metallic: 1.0,
        ..Default::default()
    });
    let mut scene = evenly_lit(4.0);
    scene.sky.zenith = Vec3::new(0.0, 0.0, 1.0);
    scene.sky.horizon = Vec3::new(1.0, 0.0, 0.0);
    // Almost at the far limit, where the depth is nearly that of the sky.
    let transform = Mat4::from_translation(Vec3::new(0.0, 0.0, -994.9));
    scene.meshes.push(instance(mesh, material, transform));
    let picture = studio.draw(&scene);
    assert_color(&picture, CENTER, [0.0; 3]);
    let [top, middle] = [0, SIZE / 2 - 1].map(|y| picture.get_pixel(CORNER.0, y).0);
    assert!(top[2] > middle[2] + 50, "no gradient: {top:?}, {middle:?}");
    assert!(middle[0] > 200, "{middle:?}");

    // The same sky as in perspective, whatever the height of the image.
    scene.meshes.clear();
    let orthographic = studio.draw(&scene);
    scene.camera.projection = Projection::Perspective;
    assert!(orthographic == studio.draw(&scene));
}

/// Each axis of a texture has its own rule outside the 0 to 1 range.
#[test]
fn textures_wrap_independently_on_each_axis() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    // Values unlike each other after the tone curve, left to right.
    let image = RgbaImage::from_fn(4, 4, |x, y| {
        Rgba([40 + x as u8 * 60, 40 + y as u8 * 60, 0, 255])
    });
    let mut data = quad();
    for vertex in &mut data.vertices {
        vertex.uv = vertex.uv * 4.0 - 1.0;
    }
    let mesh = studio.renderer.add_mesh(&studio.gpu, &data).unwrap();
    // Texel seen at texel `position` of the 16 that cover -1 to 3.
    let expected = |wrap, position: i32| {
        let texel = position - 4;
        match wrap {
            Wrap::Repeat => texel.rem_euclid(4),
            Wrap::Clamp => texel.clamp(0, 3),
            Wrap::Mirror => [0, 1, 2, 3, 3, 2, 1, 0][texel.rem_euclid(8) as usize],
        }
    };
    for (wrap_u, wrap_v) in [
        (Wrap::Repeat, Wrap::Mirror),
        (Wrap::Mirror, Wrap::Clamp),
        (Wrap::Clamp, Wrap::Repeat),
    ] {
        let texture = TextureData {
            image: &image,
            color_space: ColorSpace::Srgb,
            sampling: Sampling {
                wrap_u,
                wrap_v,
                filter: Filter::Nearest,
            },
        };
        let texture = studio.renderer.add_texture(&studio.gpu, texture).unwrap();
        let material = studio.material(MaterialData {
            base_color_texture: Some(texture),
            ..Default::default()
        });
        let mut scene = evenly_lit(1.0);
        scene.meshes.push(instance(mesh, material, Mat4::IDENTITY));
        let picture = studio.draw(&scene);
        for x in 0..16 {
            for y in 0..16 {
                let [r, g, ..] = picture.get_pixel(x * 4 + 2, y * 4 + 2).0;
                let texel = |wrap, position| {
                    let value = 40 + expected(wrap, position as i32) as u8 * 60;
                    srgb_to_linear(value)
                };
                let wanted = [texel(wrap_u, x), texel(wrap_v, y), 0.0];
                let wanted = shown_color(under_sky(wanted));
                for (found, wanted, wrap, position) in
                    [(r, wanted[0], wrap_u, x), (g, wanted[1], wrap_v, y)]
                {
                    assert!(
                        found.abs_diff(wanted) <= TOLERANCE,
                        "{wrap:?} at {position}: {found}, not {wanted}"
                    );
                }
            }
        }
    }
}

/// Haze follows the scale of the scene, so a large model is as clear as a small
/// one.
#[test]
fn haze_distance_scales() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut picture = |distance: f32, haze_distance| {
        let mut scene = sunlit(Vec3::Z);
        scene.haze_distance = haze_distance;
        scene.sky.horizon = Vec3::new(0.0, 0.0, 1.0);
        scene.camera.projection = Projection::Perspective;
        scene.camera.position = Vec3::Z * distance;
        scene.objects.push(Object {
            shape: Shape::Cube,
            transform: Mat4::from_scale(Vec3::splat(distance)),
            material: Material {
                color: Vec3::new(1.0, 0.0, 0.0),
                roughness: 1.0,
                ..Default::default()
            },
            ..Default::default()
        });
        studio.draw(&scene).get_pixel(SIZE / 2, SIZE / 2).0
    };
    let near = picture(2.0, 90.0);
    let far = picture(2000.0, 90.0);
    assert!(
        near[0] > near[2] + 100 && far[2] > far[0] + 100,
        "{near:?} {far:?}"
    );
    for (a, b) in near.into_iter().zip(picture(2000.0, 90_000.0)) {
        assert!(a.abs_diff(b) <= TOLERANCE);
    }
}

/// Exposure works on light, before the tone curve, on surfaces and on the sky.
#[test]
fn exposure_multiplies_light_of_any_strength() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mesh = studio.quad();
    let mut picture = |strength: f32, exposure| {
        let material = studio.material(MaterialData {
            base_color: Vec4::new(0.0, 0.0, 0.0, 1.0),
            metallic: 1.0,
            emissive: Vec3::splat(strength),
            ..Default::default()
        });
        let mut scene = evenly_lit(2.0);
        scene.camera.exposure = exposure;
        let color = Vec3::splat(strength);
        scene.sky = Sky {
            zenith: color,
            horizon: color,
            ground: color,
        };
        scene.meshes.push(instance(mesh, material, Mat4::IDENTITY));
        studio.draw(&scene)
    };
    for (strength, exposure, expected) in [
        (1.0, 0.0, 1.0),
        (4.0, -2.0, 1.0),
        (0.25, 2.0, 1.0),
        (4.0, 0.0, 4.0),
        // More than the texture can store: white, not a broken number.
        (1e6, 0.0, 1e6),
        (1e6, 16.0, 1e6),
    ] {
        let picture = picture(strength, exposure);
        assert_color(&picture, CENTER, [expected; 3]);
        assert_color(&picture, CORNER, [expected; 3]);
    }
    assert!(shown(4.0) > shown(1.0) + 10);
}

/// An average that gave the same weight to every sample would leave this edge
/// white, as the tone curve only comes later.
#[test]
fn edges_of_bright_things_are_smooth() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mesh = studio.quad();
    let material = studio.material(MaterialData {
        base_color: Vec4::new(0.0, 0.0, 0.0, 1.0),
        metallic: 1.0,
        emissive: Vec3::splat(50.0),
        ..Default::default()
    });
    // One meter per pixel, with the sides of the square in the middle of one.
    let mut scene = sunlit(Vec3::Z);
    scene.camera.projection = Projection::Orthographic {
        height: SIZE as f32,
        far: 1000.0,
    };
    let transform = Mat4::from_scale_rotation_translation(
        Vec3::new(16.0, 16.0, 1.0),
        Default::default(),
        Vec3::X * 0.5,
    );
    scene.meshes.push(instance(mesh, material, transform));
    let picture = studio.draw(&scene);
    let row: Vec<_> = [23, 24, 25, 39, 40, 41]
        .map(|x| picture.get_pixel(x, SIZE / 2).0[0])
        .to_vec();
    // Half of the samples weigh 1 and half 1 / 51, of a light of 50.
    let half = shown(50.0 / 52.0);
    for (found, expected) in row.iter().zip([0, half, 255, 255, half, 0]) {
        assert!(found.abs_diff(expected) <= TOLERANCE, "{row:?}");
    }
}

/// A white object that loses or creates light would show up against a sky of
/// the same white.
#[test]
fn white_objects_disappear_in_a_white_sky() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for metallic in [0.0, 1.0] {
        for roughness in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let mut scene = evenly_lit(1.2);
            scene.objects.push(Object {
                shape: Shape::Sphere,
                transform: Mat4::IDENTITY,
                material: Material {
                    color: Vec3::ONE,
                    metallic,
                    roughness,
                    ..Default::default()
                },
                ..Default::default()
            });
            let white = shown(1.0);
            for pixel in studio.draw(&scene).pixels() {
                let close = pixel.0[..3].iter().all(|&c| c.abs_diff(white) <= 1);
                assert!(close, "{metallic}, {roughness}: {pixel:?}, not {white}");
            }
        }
    }
}

/// Draws a square turned by `turn` that fills the image, and returns the
/// color in the middle.
fn turned_square(
    studio: &mut Studio,
    mut scene: Scene,
    data: MaterialData,
    turn: Mat4,
) -> RgbaImage {
    let mesh = studio.quad();
    let material = studio.material(data);
    let transform = turn * Mat4::from_scale(Vec3::splat(20.0));
    scene.camera.position.z = 100.0;
    scene.meshes.push(instance(mesh, material, transform));
    studio.draw(&scene)
}

const GOLD: Vec3 = Vec3::new(0.9, 0.6, 0.2);

#[test]
fn surfaces_follow_the_reference_under_sun_and_sky() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for metallic in [0.0, 1.0] {
        for roughness in [0.3, 0.6, 1.0] {
            for tilt in [0.0, 40.0, 75.0_f32] {
                let turn = Mat4::from_rotation_y(tilt.to_radians());
                let data = MaterialData {
                    base_color: GOLD.extend(1.0),
                    metallic,
                    roughness,
                    ..Default::default()
                };
                let surface = Surface {
                    color: GOLD,
                    metallic,
                    roughness,
                    normal: turn.transform_vector3(Vec3::Z),
                    view: Vec3::Z,
                };
                let picture = turned_square(&mut studio, evenly_lit(2.0), data, turn);
                assert_color(&picture, CENTER, surface.lit(Vec3::Z, 0.0, 1.0));

                // Close to the reflection, to the side and grazing.
                for to_sun in [
                    Vec3::new(
                        (2.0 * tilt).to_radians().sin(),
                        0.1,
                        (2.0 * tilt).to_radians().cos(),
                    ),
                    Vec3::new(0.5, 0.8, 0.6),
                    Vec3::new(0.9, 0.0, -0.2),
                ] {
                    let mut scene = sunlit(to_sun);
                    scene.sun.color = Vec3::ONE;
                    let picture = turned_square(&mut studio, scene, data, turn);
                    assert_color(&picture, CENTER, surface.lit(to_sun, 1.0, 0.0));
                }
            }
        }
    }
}

/// Same as in `sky.wgsl`.
fn sky_color(sky: &Sky, y: f32) -> Vec3 {
    if y < 0.0 {
        let t = (-y / 0.3).min(1.0);
        sky.horizon.lerp(sky.ground, t * t * (3.0 - 2.0 * t))
    } else {
        sky.horizon.lerp(sky.zenith, y.sqrt())
    }
}

fn colorful_sky() -> Sky {
    Sky {
        zenith: Vec3::new(0.05, 0.15, 0.8),
        horizon: Vec3::new(0.9, 0.5, 0.3),
        ground: Vec3::new(0.05, 0.2, 0.05),
    }
}

/// White metal shows only the reflection. The sun must not be in it.
#[test]
fn metal_reflects_the_sky_blurred_by_its_roughness() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let sky = colorful_sky();
    for roughness in [0.0, 0.2, 0.5, 1.0] {
        for height in [-80.0, -10.0, -1.0, 0.0, 1.0, 10.0, 45.0, 80.0_f32] {
            let angle = height.to_radians();
            let turn = Mat4::from_rotation_x(-angle / 2.0);
            let data = MaterialData {
                metallic: 1.0,
                roughness,
                ..Default::default()
            };
            let mut scene = evenly_lit(2.0);
            scene.sky = sky;
            let picture = turned_square(&mut studio, scene, data, turn);
            let direction = Vec3::new(0.0, angle.sin(), angle.cos());
            let expected = blurred(
                |direction| sky_color(&sky, direction.y),
                direction,
                roughness.max(0.045),
            );
            assert_color(&picture, CENTER, expected.to_array());
        }
    }
}

/// Above and below the horizon, a matte surface gets the light of its side.
#[test]
fn matte_surfaces_gather_the_sky_around_them() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let sky = colorful_sky();
    for height in [-70.0, -30.0, 0.0, 30.0, 70.0_f32] {
        let turn = Mat4::from_rotation_x(-height.to_radians());
        let mut scene = evenly_lit(2.0);
        scene.sky = sky;
        let data = MaterialData::default();
        let picture = turned_square(&mut studio, scene, data, turn);

        let normal = turn.transform_vector3(Vec3::Z);
        let direction = -Vec3::Z.reflect(normal);
        let color = |direction: Vec3| sky_color(&sky, direction.y);
        // White: what is not reflected is given back by the inside.
        let reflected = Surface {
            normal,
            ..matte([0.0; 3])
        }
        .lit(Vec3::Z, 0.0, 1.0)[0];
        let expected = gathered(color, normal) * (1.0 - reflected)
            + blurred(color, direction, 1.0) * reflected;
        let actual = picture.get_pixel(CENTER.0, CENTER.1).0;
        let expected = shown_color(expected.to_array());
        for (actual, expected) in actual.into_iter().zip(expected) {
            // The three factors of the sky are an approximation.
            assert!(
                actual.abs_diff(expected) <= 6,
                "{height}: {actual}, expected {expected}"
            );
        }
    }
}

#[test]
fn reflections_follow_every_change_of_the_sky() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = evenly_lit(1.2);
    scene.objects.push(Object {
        shape: Shape::Sphere,
        transform: Mat4::IDENTITY,
        material: Material {
            metallic: 1.0,
            ..Default::default()
        },
        ..Default::default()
    });
    let mut pictures = [colorful_sky(), Sky::default(), colorful_sky()].map(|sky| {
        scene.sky = sky;
        studio.draw(&scene)
    });
    assert!(pictures[0] == pictures[2]);
    assert!(pictures[0] != pictures[1]);
    studio.renderer = Renderer::new(&studio.gpu, OffscreenTarget::FORMAT);
    scene.sky = Sky::default();
    pictures[0] = studio.draw(&scene);
    assert!(pictures[0] == pictures[1], "same as in a new renderer");
}

/// Textures of a single color, sampled as plain numbers.
fn data_texture(studio: &mut Studio, color: [u8; 3]) -> Option<TextureHandle> {
    let [r, g, b] = color;
    let image = RgbaImage::from_pixel(4, 4, Rgba([r, g, b, 255]));
    Some(
        studio
            .try_texture(&image, ColorSpace::Linear, Filter::Linear)
            .unwrap(),
    )
}

#[test]
fn roughness_is_green_and_metallic_is_blue() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = sunlit(Vec3::new(0.3, 0.2, 1.0));
    scene.sky = colorful_sky();
    let base = MaterialData {
        base_color: GOLD.extend(1.0),
        ..Default::default()
    };
    let mut draw = |data| {
        let picture = turned_square(&mut studio, scene.clone(), data, Mat4::IDENTITY);
        *picture.get_pixel(CENTER.0, CENTER.1)
    };
    let expected = draw(MaterialData {
        roughness: 51.0 / 255.0 * 0.9,
        metallic: 230.0 / 255.0 * 0.5,
        ..base
    });
    let swapped = draw(MaterialData {
        roughness: 230.0 / 255.0 * 0.9,
        metallic: 51.0 / 255.0 * 0.5,
        ..base
    });
    assert!(
        (0..3).any(|i| expected.0[i].abs_diff(swapped.0[i]) > 5 * TOLERANCE),
        "swapping would not show: {expected:?}, {swapped:?}"
    );
    let texture = data_texture(&mut studio, [255, 51, 230]);
    let picture = turned_square(
        &mut studio,
        scene,
        MaterialData {
            roughness: 0.9,
            metallic: 0.5,
            metallic_roughness_texture: texture,
            ..base
        },
        Mat4::IDENTITY,
    );
    let actual = *picture.get_pixel(CENTER.0, CENTER.1);
    for i in 0..3 {
        assert!(
            actual.0[i].abs_diff(expected.0[i]) <= 1,
            "{actual:?}, {expected:?}"
        );
    }
}

/// A bump leans the same way in the world however the texture is laid on the
/// mesh and whichever side of it is seen.
#[test]
fn normal_textures_bend_the_light_the_right_way() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (straight, mirror) = (Mat4::IDENTITY, Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)));
    let behind = Mat4::from_rotation_y(PI);
    let slanted = Mat4::from_rotation_y(0.5) * Mat4::from_rotation_x(-0.3);
    let same: fn(Vec2) -> Vec2 = |uv| uv;
    // Each layout with the directions of +U and of up in the image.
    let layouts = [
        (same, Vec3::X, Vec3::Y),
        (|uv| Vec2::new(1.0 - uv.x, uv.y), Vec3::NEG_X, Vec3::Y),
        (|uv| Vec2::new(uv.x, 1.0 - uv.y), Vec3::X, Vec3::NEG_Y),
        // A quarter of a turn, repeated.
        (|uv| Vec2::new(uv.y, 1.0 - uv.x) * 3.0, Vec3::NEG_Y, Vec3::X),
    ];
    let sun = Vec3::new(0.4, 0.3, 0.8);
    for (layout, right, up) in layouts {
        let mut data = quad();
        for vertex in &mut data.vertices {
            vertex.uv = layout(vertex.uv);
        }
        let mesh = studio.renderer.add_mesh(&studio.gpu, &data).unwrap();
        for (texel, lean) in [
            ([204, 128, 230], Vec2::X),
            ([52, 128, 230], Vec2::NEG_X),
            ([128, 204, 230], Vec2::Y),
            ([128, 52, 230], Vec2::NEG_Y),
            ([128, 128, 255], Vec2::ZERO),
        ] {
            let normal_texture = data_texture(&mut studio, texel);
            for (transform, normal_scale) in [
                (straight, 1.0),
                (straight, 0.5),
                (mirror, 1.0),
                (behind, 1.0),
                (behind * mirror, 1.0),
                (slanted, 1.0),
            ] {
                let material = studio.material(MaterialData {
                    base_color: Vec4::new(0.5, 0.5, 0.5, 1.0),
                    normal_texture,
                    normal_scale,
                    double_sided: true,
                    ..Default::default()
                });
                let mut scene = sunlit(sun);
                let large = Mat4::from_scale(Vec3::new(8.0, 8.0, 1.0));
                scene
                    .meshes
                    .push(instance(mesh, material, transform * large));

                let texel = texel.map(|c: u8| (f32::from(c) - 128.0) / 127.5);
                let side = lean * texel[0].abs().max(texel[1].abs()) * normal_scale;
                let depth = if lean == Vec2::ZERO { 1.0 } else { texel[2] };
                let bent = right * side.x + up * side.y + Vec3::Z * depth;
                let mut normal = (Mat3::from_mat4(transform) * bent).normalize();
                if normal.z < 0.0 {
                    normal = -normal;
                }
                let expected = Surface {
                    normal,
                    ..matte([0.5; 3])
                }
                .lit(sun, PI, 0.0);
                assert_color(&studio.draw(&scene), CENTER, expected);
            }
        }
    }
}

/// The highlight of a small polished ball is thinner than a pixel. It must not
/// blink as the ball moves.
/// A gray normal texture has no direction, so the surface stays as it is.
#[test]
fn normal_textures_without_direction_change_nothing() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mesh = studio.quad();
    let mut picture = |texel: Option<[u8; 3]>, normal_scale| {
        let normal_texture = texel.and_then(|texel| data_texture(&mut studio, texel));
        let material = studio.material(MaterialData {
            normal_texture,
            normal_scale,
            ..Default::default()
        });
        let mut scene = sunlit(Vec3::new(0.4, 0.3, 0.8));
        let turned = Mat4::from_rotation_y(0.5) * Mat4::from_rotation_x(-0.3);
        scene.meshes.push(instance(mesh, material, turned));
        studio.draw(&scene)
    };
    let expected = picture(None, 1.0);
    assert!(expected.get_pixel(CENTER.0, CENTER.1).0[0] > 100);
    for (texel, scale) in [
        ([128, 128, 128], 1.0),
        ([127, 128, 128], 1.0),
        ([255, 0, 128], 0.0),
    ] {
        assert!(picture(Some(texel), scale) == expected, "{texel:?}");
    }
}

#[test]
fn highlights_of_small_things_do_not_flicker() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let brightest = [0.0, 0.2, 0.4, 0.6, 0.8].map(|shift: f32| {
        // One meter per pixel.
        let mut scene = sunlit(Vec3::new(0.4, 0.5, 1.0));
        scene.camera.projection = Projection::Orthographic {
            height: SIZE as f32,
            far: 1000.0,
        };
        scene.camera.position.z = 100.0;
        // Low enough for the brightest pixel not to saturate.
        scene.sun.color = Vec3::splat(0.2);
        scene.objects.push(Object {
            shape: Shape::Sphere,
            transform: Mat4::from_translation(Vec3::new(shift, shift * 0.5, 0.0))
                * Mat4::from_scale(Vec3::splat(40.0)),
            material: Material {
                color: Vec3::ZERO,
                roughness: 0.05,
                ..Default::default()
            },
            ..Default::default()
        });
        let picture = studio.draw(&scene);
        picture.pixels().map(|pixel| pixel.0[0]).max().unwrap()
    });
    let (min, max) = (
        *brightest.iter().min().unwrap(),
        *brightest.iter().max().unwrap(),
    );
    assert!(min > 60 && max - min < 60, "{brightest:?}");
}

#[test]
fn shapes_can_be_metal_and_give_off_light() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = sunlit(Vec3::NEG_Z);
    scene.objects.push(Object {
        shape: Shape::Cube,
        transform: Mat4::IDENTITY,
        material: Material {
            emissive: Vec3::new(0.1, 0.4, 2.0),
            ..Default::default()
        },
        ..Default::default()
    });
    assert_color(&studio.draw(&scene), CENTER, [0.1, 0.4, 2.0]);

    let mut scene = evenly_lit(2.0);
    scene.objects.push(Object {
        shape: Shape::Cube,
        transform: Mat4::IDENTITY,
        material: Material {
            color: GOLD,
            metallic: 1.0,
            ..Default::default()
        },
        ..Default::default()
    });
    let gold = Surface {
        metallic: 1.0,
        roughness: Material::default().roughness,
        ..matte(GOLD.to_array())
    };
    assert_color(&studio.draw(&scene), CENTER, gold.lit(Vec3::Z, 0.0, 1.0));
}

/// A lamp in front of the square of [`lamp_picture`], away from its middle.
fn lamp(kind: LightKind) -> Light {
    Light {
        position: Vec3::new(1.4, -1.9, 1.2),
        color: Vec3::new(3.0, 2.0, 1.0),
        range: 3.0,
        kind,
        shadows: false,
    }
}

/// Side in meters of what [`lamp_picture`] shows.
const LAMP_VIEW: f32 = 8.0;

/// A gray square that fills the picture, lit only by `lights`.
fn lamp_picture(studio: &mut Studio, projection: Projection, lights: Vec<Light>) -> RgbaImage {
    let mesh = studio.quad();
    let material = studio.material(MaterialData {
        base_color: Vec4::new(0.5, 0.5, 0.5, 1.0),
        roughness: 0.6,
        ..Default::default()
    });
    let mut scene = sunlit(Vec3::Z);
    scene.sun.color = Vec3::ZERO;
    // Either projection shows the same part of the square.
    scene.camera.position.z = 5.0;
    scene.camera.fov_y = 2.0 * (LAMP_VIEW / 2.0 / 5.0).atan();
    scene.camera.projection = projection;
    scene.haze_distance = f32::INFINITY;
    scene.lights = lights;
    let large = Mat4::from_scale(Vec3::splat(20.0));
    scene.meshes.push(instance(mesh, material, large));
    studio.draw_centers(&scene)
}

const PROJECTIONS: [Projection; 2] = [
    Projection::Perspective,
    Projection::Orthographic {
        height: LAMP_VIEW,
        far: 100.0,
    },
];

/// Every pixel, so a seam between clusters or a lost one would show.
#[test]
fn lamps_follow_the_reference_in_every_pixel() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let axis = Vec3::new(0.3, 0.2, -1.0);
    let (inner, outer) = (0.4, 0.8);
    let spot = LightKind::Spot {
        direction: axis * 2.0,
        inner_angle: inner,
        outer_angle: outer,
    };
    for projection in PROJECTIONS {
        for kind in [LightKind::Point, spot] {
            let light = lamp(kind);
            let picture = lamp_picture(&mut studio, projection, vec![light]);
            let (mut lit, mut dark) = (0, 0);
            for (x, y) in (0..SIZE).flat_map(|x| (0..SIZE).map(move |y| (x, y))) {
                let meters = |pixel: u32| ((pixel as f32 + 0.5) / SIZE as f32 - 0.5) * LAMP_VIEW;
                let point = Vec3::new(meters(x), -meters(y), 0.0);
                let offset = light.position - point;
                let distance = offset.length();
                let window = (1.0 - (distance / light.range).powi(4)).max(0.0).powi(2);
                let cone = match kind {
                    LightKind::Point => 1.0,
                    LightKind::Spot { .. } => {
                        let cosine = axis.normalize().dot(-offset.normalize());
                        let t = (cosine - outer.cos()) / (inner.cos() - outer.cos());
                        let t = t.clamp(0.0, 1.0);
                        t * t * (3.0 - 2.0 * t)
                    }
                };
                let surface = Surface {
                    roughness: 0.6,
                    view: match projection {
                        Projection::Perspective => (Vec3::Z * 5.0 - point).normalize(),
                        Projection::Orthographic { .. } => Vec3::Z,
                    },
                    ..matte([0.5; 3])
                };
                let strength = window * cone / (distance * distance);
                let [response, ..] = surface.lit(offset, strength, 0.0);
                assert_color(&picture, (x, y), (light.color * response).to_array());
                *(if strength > 0.0 { &mut lit } else { &mut dark }) += 1;
            }
            assert!(lit > 200 && dark > 200, "{lit}, {dark}");
        }
    }
}

/// In the middle of its cone, a spot is as strong as a point light.
#[test]
fn narrow_spots_keep_their_strength() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut picture = |kind| {
        let light = Light {
            position: Vec3::Z * 3.0,
            range: 10.0,
            color: Vec3::splat(12.0),
            ..lamp(kind)
        };
        // 1 cm per pixel, and 5 cm from the middle to the edge of 1 degree.
        let projection = Projection::Orthographic {
            height: 0.64,
            far: 100.0,
        };
        lamp_picture(&mut studio, projection, vec![light])
    };
    let point = picture(LightKind::Point);
    let strength = point.get_pixel(CENTER.0, CENTER.1).0[0];
    assert!(strength > 100, "{strength}");
    let degree = 1_f32.to_radians();
    for (inner_angle, outer_angle) in [
        (0.0, degree),
        (degree * 0.5, degree),
        (degree, degree),
        (0.6, 0.6),
    ] {
        let spot = picture(LightKind::Spot {
            direction: Vec3::NEG_Z,
            inner_angle,
            outer_angle,
        });
        let middle = spot.get_pixel(CENTER.0, CENTER.1).0[0];
        assert!(
            middle.abs_diff(strength) <= 5,
            "{inner_angle} to {outer_angle}: {middle}, not {strength}"
        );
        if outer_angle == degree {
            assert_eq!(spot.get_pixel(CENTER.0 + 8, CENTER.1).0[0], 0);
        }
    }
}

#[test]
fn many_lamps_add_up() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let one = lamp(LightKind::Point);
    let expected = lamp_picture(&mut studio, PROJECTIONS[0], vec![one]);
    let part = Light {
        color: one.color / 200.0,
        ..one
    };
    let picture = lamp_picture(&mut studio, PROJECTIONS[0], vec![part; 200]);
    for (actual, expected) in picture.pixels().zip(expected.pixels()) {
        for (actual, expected) in actual.0.into_iter().zip(expected.0) {
            assert!(actual.abs_diff(expected) <= 1, "{actual}, not {expected}");
        }
    }
    // Each one is itself: only the last shines.
    let mut lamps = vec![
        Light {
            color: Vec3::ZERO,
            ..one
        };
        199
    ];
    lamps.push(one);
    assert_eq!(lamp_picture(&mut studio, PROJECTIONS[0], lamps), expected);
    // More than fit: some are left out, but nothing breaks.
    lamp_picture(&mut studio, PROJECTIONS[0], vec![one; 1000]);
    // Gone in the next frame.
    let dark = lamp_picture(&mut studio, PROJECTIONS[0], Vec::new());
    assert_color(&dark, CENTER, [0.0; 3]);
}

/// Whether a ray from `from` in the direction `along` crosses a box, which may
/// have shrunk to nothing.
fn crosses(from: Vec3, along: Vec3, (min, max): (Vec3, Vec3)) -> bool {
    let (a, b) = ((min - from) / along, (max - from) / along);
    let (enter, leave) = (a.min(b).max_element(), a.max(b).min_element());
    max.cmpgt(min).all() && leave > enter.max(0.0)
}

/// The box a cube becomes, made larger by `margin`.
fn cube_box(cube: Mat4, margin: f32) -> (Vec3, Vec3) {
    let center = cube.transform_point3(Vec3::ZERO);
    let half = (cube.transform_point3(Vec3::splat(0.5)) - center) + margin;
    (center - half, center + half)
}

fn block(size: Vec3, center: Vec3) -> Mat4 {
    Mat4::from_translation(center) * Mat4::from_scale(size)
}

fn gray_shape(shape: Shape, transform: Mat4) -> Object {
    Object {
        shape,
        transform,
        material: Material {
            color: Vec3::splat(0.5),
            roughness: 1.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A gray floor, lit by the sun alone.
fn sunny_floor(to_sun: Vec3, camera: Camera) -> Scene {
    let mut scene = Scene {
        camera,
        haze_distance: f32::INFINITY,
        ..sunlit(to_sun)
    };
    let floor = Mat4::from_scale(Vec3::splat(400.0));
    scene.objects.push(gray_shape(Shape::Plane, floor));
    scene
}

/// The point of the floor in the middle of a pixel, if there is one.
fn floor_at(camera: &Camera, (x, y): (u32, u32)) -> Option<Vec3> {
    let part = |pixel: u32| (pixel as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
    let up = camera.right().cross(camera.forward());
    let side = camera.right() * part(x) - up * part(y);
    let (from, along) = match camera.projection {
        Projection::Perspective => (
            camera.position,
            camera.forward() + side * (camera.fov_y / 2.0).tan(),
        ),
        Projection::Orthographic { height, .. } => {
            (camera.position + side * height / 2.0, camera.forward())
        }
    };
    let distance = -from.y / along.y;
    (distance > camera.near).then(|| from + along * distance)
}

/// Compares the floor with and without shadows. Every pixel must be dark behind
/// a cube and unchanged elsewhere, except within `margin` meters of an edge.
/// Returns how many were dark and lit.
#[track_caller]
fn assert_cube_shadows(
    studio: &mut Studio,
    scene: &Scene,
    margin: impl Fn(Vec3) -> f32,
) -> (usize, usize) {
    let picture = studio.draw(scene);
    let mut open = scene.clone();
    open.sun.shadow_distance = 0.0;
    let open = studio.draw(&open);
    let cubes: Vec<_> = scene.objects[1..].iter().map(|o| o.transform).collect();
    let to_sun = -scene.sun.direction.normalize();
    let (mut dark, mut lit) = (0, 0);
    for (x, y) in (0..SIZE).flat_map(|x| (0..SIZE).map(move |y| (x, y))) {
        let Some(point) = floor_at(&scene.camera, (x, y)) else {
            continue;
        };
        let to_eye = match scene.camera.projection {
            Projection::Perspective => scene.camera.position - point,
            Projection::Orthographic { .. } => -scene.camera.forward(),
        };
        let margin = margin(point);
        let hit = |along, margin| {
            cubes
                .iter()
                .any(|&cube| crosses(point, along, cube_box(cube, margin)))
        };
        if hit(to_eye, margin) {
            continue;
        }
        let (actual, open) = (picture.get_pixel(x, y).0, open.get_pixel(x, y).0);
        if hit(to_sun, -margin) {
            dark += 1;
            assert!(
                actual[0] <= 2,
                "({x}, {y}), {point}: {actual:?} in the shadow"
            );
        } else if !hit(to_sun, margin) {
            lit += 1;
            assert!(
                actual[0].abs_diff(open[0]) <= 1,
                "({x}, {y}), {point}: {actual:?} in the sun, not {open:?}"
            );
        }
    }
    (dark, lit)
}

#[test]
fn the_sun_casts_shadows_where_rays_are_blocked() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let above = Camera {
        position: Vec3::new(0.0, 30.0, 0.0),
        pitch: -PI / 2.0,
        projection: Projection::Orthographic {
            height: 8.0,
            far: 100.0,
        },
        ..Default::default()
    };
    let ahead = Camera {
        position: Vec3::new(2.5, 2.5, 3.5),
        ..Default::default()
    }
    .look_at(Vec3::ZERO);
    for camera in [above, ahead] {
        let (mut dark, mut lit) = (0, 0);
        for to_sun in [
            Vec3::new(1.0, 1.0, 0.4),
            Vec3::new(-0.6, 0.45, -0.5),
            Vec3::new(0.0, 1.0, 0.0),
        ] {
            let mut scene = sunny_floor(to_sun, camera);
            for (size, center) in [
                (Vec3::new(1.0, 1.0, 1.0), Vec3::new(0.0, 0.5, 0.0)),
                // Floats: its shadow is away from it.
                (Vec3::new(1.5, 0.2, 1.0), Vec3::new(1.5, 1.5, -1.0)),
            ] {
                let place = block(size, center);
                scene.objects.push(gray_shape(Shape::Cube, place));
            }
            let (more_dark, more_lit) = assert_cube_shadows(&mut studio, &scene, |_| 0.15);
            (dark, lit) = (dark + more_dark, lit + more_lit);
        }
        assert!(dark > 80 && lit > 5000, "{dark} {lit}");
    }
}

/// A wall along the view crosses every cascade.
#[test]
fn shadows_continue_from_one_cascade_to_the_next() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let camera = Camera {
        position: Vec3::new(0.0, 2.5, 0.0),
        pitch: -0.45,
        ..Default::default()
    };
    let mut scene = sunny_floor(Vec3::new(1.0, 0.8, 0.0), camera);
    scene.sun.shadow_distance = 100.0;
    let wall = block(Vec3::new(0.5, 1.0, 100.0), Vec3::new(1.0, 0.5, -45.0));
    scene.objects.push(gray_shape(Shape::Cube, wall));
    let margin = |point: Vec3| 0.05 + 0.04 * point.distance(camera.position);
    let (dark, lit) = assert_cube_shadows(&mut studio, &scene, margin);
    assert!(dark > 200 && lit > 500, "{dark} {lit}");

    // And fade before they end.
    scene.sun.shadow_distance = 5.0;
    let picture = studio.draw(&scene);
    scene.sun.shadow_distance = 0.0;
    let open = studio.draw(&scene);
    let (mut far, mut fading) = (0, 0);
    for (x, y) in (0..SIZE).flat_map(|x| (0..SIZE).map(move |y| (x, y))) {
        let Some(point) = floor_at(&camera, (x, y)) else {
            continue;
        };
        let (actual, open) = (picture.get_pixel(x, y).0[0], open.get_pixel(x, y).0[0]);
        let depth = (point - camera.position).dot(camera.forward());
        let to_sun = -scene.sun.direction;
        if depth > 5.05 {
            far += 1;
            assert_eq!(actual, open);
        } else if (4.65..4.85).contains(&depth)
            && crosses(point, to_sun, cube_box(wall, -0.05))
            && !crosses(point, camera.position - point, cube_box(wall, 0.05))
        {
            fading += 1;
            assert!(actual > 20 && actual < open - 10, "{actual} {open}");
        }
    }
    assert!(far > 200 && fading > 0, "{far} {fading}");
}

#[test]
fn things_behind_the_camera_cast_shadows_in_view() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let camera = Camera {
        position: Vec3::new(0.0, 1.5, 0.0),
        pitch: -0.5,
        ..Default::default()
    };
    let mut scene = sunny_floor(Vec3::new(0.0, 1.0, 1.5), camera);
    // Reaches far above and behind everything in the picture.
    let tower = block(Vec3::new(1.2, 60.0, 1.0), Vec3::new(0.0, 30.0, 8.0));
    scene.objects.push(gray_shape(Shape::Cube, tower));
    let (dark, lit) = assert_cube_shadows(&mut studio, &scene, |_| 0.15);
    assert!(dark > 100 && lit > 500, "{dark} {lit}");
}

#[test]
fn surfaces_do_not_shade_themselves() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let camera = Camera {
        position: Vec3::new(0.0, 1.2, 0.0),
        pitch: -0.35,
        ..Default::default()
    };
    for angle in [2.0_f32, 10.0, 27.0, 60.0, 90.0] {
        let (sin, cos) = angle.to_radians().sin_cos();
        for turn in [0.0_f32, 0.6, 2.5] {
            let to_sun = Vec3::new(cos * turn.cos(), sin, cos * turn.sin());
            let mut floor = sunny_floor(to_sun, camera);
            floor.sun.color *= 1.0 / sin.max(0.1);
            // The whole ball is in view, up to where its light ends.
            let mut ball = sunny_floor(to_sun, camera);
            ball.camera = Camera {
                position: Vec3::new(1.0, 1.5, 2.0),
                ..camera
            }
            .look_at(Vec3::ZERO);
            ball.camera.fov_y = 0.4;
            ball.objects = vec![gray_shape(Shape::Sphere, Mat4::IDENTITY)];
            for (mut scene, tolerance) in [(floor, 1), (ball, 3)] {
                let shaded = studio.draw_sized(&scene, 256);
                scene.sun.shadow_distance = 0.0;
                let open = studio.draw_sized(&scene, 256);
                for (x, y, pixel) in shaded.enumerate_pixels() {
                    let open = open.get_pixel(x, y);
                    assert!(
                        pixel.0[0].abs_diff(open.0[0]) <= tolerance,
                        "{angle} degrees, ({x}, {y}): {pixel:?}, not {open:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn cut_out_parts_let_the_sun_through() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    // The left half is cut out. Seen from above, the sheet is off to the side.
    let image = RgbaImage::from_fn(8, 8, |x, _| {
        Rgba([255, 255, 255, if x < 4 { 0 } else { 255 }])
    });
    let base_color_texture = studio.color_texture(&image, Filter::Nearest);
    let mesh = studio.quad();
    let camera = Camera {
        position: Vec3::new(0.0, 30.0, 0.0),
        pitch: -PI / 2.0,
        projection: Projection::Orthographic {
            height: 4.0,
            far: 100.0,
        },
        ..Default::default()
    };
    for (alpha_cutoff, left) in [(Some(0.5), true), (None, false)] {
        let material = studio.material(MaterialData {
            base_color_texture,
            alpha_cutoff,
            // Shadows do not depend on the side that is seen.
            ..Default::default()
        });
        for turn in [-PI / 2.0, PI / 2.0] {
            let mut scene = sunny_floor(Vec3::new(1.0, 1.0, 0.0), camera);
            let sheet = Mat4::from_translation(Vec3::new(3.0, 3.0, 0.0))
                * Mat4::from_rotation_x(turn)
                * Mat4::from_scale(Vec3::splat(2.0));
            scene.meshes.push(instance(mesh, material, sheet));
            let picture = studio.draw(&scene);
            // 16 pixels per meter; the shadow is 2 m wide around the center.
            let is_lit = |x| picture.get_pixel(x, SIZE / 2).0[0] > 100;
            assert_eq!(is_lit(SIZE / 2 - 8), left, "{alpha_cutoff:?}");
            assert!(!is_lit(SIZE / 2 + 8), "{alpha_cutoff:?}");
            assert!(is_lit(3) && is_lit(SIZE - 4));
        }
    }
}

/// Red on its left half and green on the other.
fn two_colors(studio: &mut Studio) -> Option<TextureHandle> {
    let image = RgbaImage::from_fn(8, 8, |x, _| {
        Rgba(if x < 4 {
            [255, 0, 0, 0]
        } else {
            [0, 255, 0, 255]
        })
    });
    studio.color_texture(&image, Filter::Nearest)
}

#[test]
fn textures_with_a_size_repeat_by_the_meter_on_any_shape() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let base_color_texture = two_colors(&mut studio);
    let quad = studio.quad();
    let shape = |studio: &Studio, shape| studio.renderer.shape_mesh(shape);
    let cube = shape(&studio, Shape::Cube);
    let plane = shape(&studio, Shape::Plane);
    let quarter = PI / 2.0;
    let long = Vec3::new(4.0, 1.0, 1.0);
    for (name, mesh, size, transform) in [
        ("front", cube, 1.0, Mat4::from_scale(long)),
        (
            "side",
            cube,
            1.0,
            Mat4::from_rotation_y(-quarter) * Mat4::from_scale(long.zyx()),
        ),
        (
            "top",
            cube,
            1.0,
            Mat4::from_rotation_x(quarter) * Mat4::from_scale(long),
        ),
        (
            "plane",
            plane,
            1.0,
            Mat4::from_rotation_x(quarter) * Mat4::from_scale(long),
        ),
        ("mesh", quad, 1.0, Mat4::from_scale(Vec3::splat(4.0))),
        ("half", cube, 0.5, Mat4::from_scale(long)),
    ] {
        let material = studio.material(MaterialData {
            base_color_texture,
            size: Some(size),
            ..Default::default()
        });
        let mut scene = evenly_lit(1.0);
        scene.meshes.push(instance(mesh, material, transform));
        let picture = studio.draw(&scene);
        // The picture shows the meter in the middle, where a texture ends.
        for x in [4, 12, 20, 28, 36, 44, 52, 60] {
            let meters = x as f32 / SIZE as f32 - 0.5;
            let is_red = (meters / size).rem_euclid(1.0) < 0.5;
            let color = picture.get_pixel(x, SIZE / 2).0;
            assert_eq!(color[0] > color[1], is_red, "{name}, {x}: {color:?}");
        }
    }

    // Whole turns around a sphere, also where it closes, which is towards +Z.
    let ball = shape(&studio, Shape::Sphere);
    let material = studio.material(MaterialData {
        base_color_texture,
        size: Some(2.1),
        ..Default::default()
    });
    let mut scene = evenly_lit(1.0);
    let scale = Mat4::from_scale(Vec3::splat(2.0));
    scene.meshes.push(instance(ball, material, scale));
    let picture = studio.draw(&scene);
    let [left, right] = [28, 36].map(|x| picture.get_pixel(x, SIZE / 2).0);
    assert!(
        left[1] > left[0] && right[0] > right[1],
        "{left:?} {right:?}"
    );

    for size in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let data = MaterialData {
            size: Some(size),
            ..Default::default()
        };
        let made = studio.renderer.add_material(&studio.gpu, data);
        assert!(matches!(made, Err(RenderError::InvalidMaterial("size"))));
    }
}

#[test]
fn shadows_of_cut_out_parts_repeat_by_the_meter_too() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let base_color_texture = two_colors(&mut studio);
    let material = studio.material(MaterialData {
        base_color_texture,
        alpha_cutoff: Some(0.5),
        size: Some(1.0),
        ..Default::default()
    });
    let camera = Camera {
        position: Vec3::new(0.0, 30.0, 0.0),
        pitch: -PI / 2.0,
        projection: Projection::Orthographic {
            height: 4.0,
            far: 100.0,
        },
        ..Default::default()
    };
    let mut scene = sunny_floor(Vec3::new(1.0, 1.0, 0.0), camera);
    let sheet =
        Mat4::from_translation(Vec3::new(3.0, 3.0, 0.0)) * Mat4::from_scale(Vec3::splat(2.0));
    let plane = studio.renderer.shape_mesh(Shape::Plane);
    scene.meshes.push(instance(plane, material, sheet));
    let picture = studio.draw(&scene);
    // 16 pixels per meter, from 1 m to the left of the center.
    let is_lit = |x| picture.get_pixel(x, SIZE / 2).0[0] > 100;
    assert_eq!([20, 28, 36, 44].map(is_lit), [true, false, true, false]);
}

#[test]
fn materials_can_be_replaced_and_removed() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let gray = |value| MaterialData {
        base_color: Vec3::splat(value).extend(1.0),
        ..Default::default()
    };
    let (mesh, material) = (studio.quad(), studio.material(gray(0.5)));
    let mut scene = evenly_lit(1.0);
    scene.meshes.push(instance(mesh, material, Mat4::IDENTITY));
    assert_color(&studio.draw(&scene), CENTER, under_sky([0.5; 3]));
    studio
        .renderer
        .replace_material(&studio.gpu, material, gray(0.1))
        .unwrap();
    assert_color(&studio.draw(&scene), CENTER, under_sky([0.1; 3]));

    studio.renderer.remove_material(material);
    // Its place goes to another, which does not take what the first one had.
    let next = studio.material(gray(0.9));
    assert_ne!(material, next);
    assert_color(&studio.draw(&scene), CENTER, [1.0; 3]);
    let replaced = studio
        .renderer
        .replace_material(&studio.gpu, material, gray(0.2));
    assert!(matches!(replaced, Err(RenderError::ForeignMaterial)));
    // Twice is the same as once.
    studio.renderer.remove_material(material);
    scene.meshes[0].material = next;
    assert_color(&studio.draw(&scene), CENTER, under_sky([0.9; 3]));
}

/// A lamp in a room, a wall 3 m away from it in the direction of `along` and a
/// small block between them. The camera is past the block and sees the wall
/// alone, up to where the light arrives at a slant.
fn shaded_wall(along: Vec3, kind: LightKind) -> Scene {
    let position = Vec3::new(0.3, -0.2, 0.1);
    let mut scene = sunlit(Vec3::Y);
    scene.sun.color = Vec3::ZERO;
    scene.haze_distance = f32::INFINITY;
    scene.camera = Camera {
        position: position + along * 2.0,
        projection: Projection::Orthographic {
            height: 8.0,
            far: 100.0,
        },
        ..scene.camera
    }
    .look_at(position + along * 3.0);
    let side = Vec3::new(0.3, 0.4, 0.2) * (Vec3::ONE - along.abs());
    let block = block(Vec3::splat(0.5), position + along * 1.3 + side);
    let wall = Mat4::from_translation(position + along * 3.5)
        * Mat4::from_scale(Vec3::splat(20.0) - along.abs() * 19.0);
    scene.objects = [block, wall]
        .map(|place| gray_shape(Shape::Cube, place))
        .to_vec();
    scene.lights.push(Light {
        position,
        color: Vec3::splat(20.0),
        range: 12.0,
        kind,
        shadows: true,
    });
    scene
}

fn without_shadows(scene: &Scene) -> Scene {
    let mut scene = scene.clone();
    scene.sun.shadow_distance = 0.0;
    for light in &mut scene.lights {
        light.shadows = false;
    }
    scene
}

const DIRECTIONS: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

fn wide_spot(along: Vec3) -> LightKind {
    LightKind::Spot {
        direction: along * 2.0 + Vec3::new(0.2, 0.3, 0.1),
        inner_angle: 0.5,
        outer_angle: 0.7,
    }
}

/// Compares a [`shaded_wall`], which may have more lamps, with rays towards
/// each lamp. The block must stop the light of each one alone somewhere.
fn assert_block_shadows(studio: &mut Studio, scene: &Scene) {
    let picture = studio.draw(scene);
    // Without shadows, with only the lamps in the bits of the index.
    let open: Vec<_> = (0..1 << scene.lights.len())
        .map(|lamps| {
            let mut scene = without_shadows(scene);
            let mut bits = (0..scene.lights.len()).map(|index| lamps >> index & 1 == 1);
            scene.lights.retain(|_| bits.next().unwrap());
            studio.draw(&scene)
        })
        .collect();
    let camera = scene.camera;
    let up = camera.right().cross(camera.forward());
    let cube = scene.objects[0].transform;
    let mut found = vec![0; open.len()];
    for (x, y) in (0..SIZE).flat_map(|x| (0..SIZE).map(move |y| (x, y))) {
        let meters = |pixel: u32| ((pixel as f32 + 0.5) / SIZE as f32 - 0.5) * 8.0;
        let point =
            camera.position + camera.forward() + camera.right() * meters(x) - up * meters(y);
        let lit = |margin| {
            let mut lamps = 0;
            for (index, light) in scene.lights.iter().enumerate() {
                let is_lit = !crosses(point, light.position - point, cube_box(cube, margin));
                lamps |= usize::from(is_lit) << index;
            }
            lamps
        };
        let lamps = lit(0.0);
        // Left out near the edges of the shadows.
        if lit(-0.04) != lamps || lit(0.04) != lamps {
            continue;
        }
        let actual = picture.get_pixel(x, y).0[0];
        let expected = open[lamps].get_pixel(x, y).0[0];
        found[lamps] += usize::from(open[open.len() - 1].get_pixel(x, y).0[0] > 10);
        assert!(
            actual.abs_diff(expected) <= 2,
            "{:?} ({x}, {y}): {actual}, not {expected}",
            scene.lights
        );
    }
    let all = open.len() - 1;
    let shaded = (0..scene.lights.len()).map(|index| found[all & !(1 << index)]);
    assert!(
        found[all] > 300 && shaded.min() > Some(40),
        "{found:?}, {:?}",
        scene.lights
    );
}

/// Beyond 3 m to the side, the wall belongs to another map of a point light.
#[test]
fn lamps_cast_shadows_in_every_direction() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for along in DIRECTIONS {
        for kind in [LightKind::Point, wide_spot(along)] {
            assert_block_shadows(&mut studio, &shaded_wall(along, kind));
        }
    }
}

/// However far a lamp shines, what is close to it casts shadows.
#[test]
fn lamps_of_any_range_cast_shadows_of_what_is_close() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for range in [12.0, 1000.0] {
        for kind in [LightKind::Point, wide_spot(Vec3::X)] {
            let mut scene = shaded_wall(Vec3::X, kind);
            scene.lights[0].range = range;
            let side = Vec3::new(0.0, 0.1, 0.05);
            let center = scene.lights[0].position + Vec3::X * 0.4 + side;
            scene.objects[0].transform = block(Vec3::splat(0.2), center);
            assert_block_shadows(&mut studio, &scene);
        }
    }
}

/// Each lamp must read its own maps: where the block stops the light of one,
/// the picture is the one of the others.
#[test]
fn lamps_do_not_share_their_shadows() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let kinds = [LightKind::Point, wide_spot(Vec3::X)];
    for (first, second) in kinds.into_iter().flat_map(|a| kinds.map(|b| (a, b))) {
        let mut scene = shaded_wall(Vec3::X, first);
        let moved = Light {
            position: scene.lights[0].position + Vec3::new(0.0, 1.2, 0.5),
            kind: second,
            ..scene.lights[0]
        };
        scene.lights.push(moved);
        assert_block_shadows(&mut studio, &scene);
    }
}

#[test]
fn lamps_do_not_shade_what_they_graze() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for (height, range) in [(0.1, 10.0), (0.5, 10.0), (2.0, 10.0), (0.5, 1000.0)] {
        let camera = Camera {
            position: Vec3::new(0.0, 3.0, 3.0),
            ..Default::default()
        }
        .look_at(Vec3::ZERO);
        let mut scene = sunny_floor(Vec3::Y, camera);
        scene.sun.color = Vec3::ZERO;
        let position = Vec3::new(0.2, height, -0.3);
        let light = Light {
            position,
            color: Vec3::splat(4.0 * height),
            range,
            kind: LightKind::Point,
            shadows: true,
        };
        scene.lights = vec![
            light,
            Light {
                kind: LightKind::Spot {
                    direction: Vec3::new(1.0, -0.4, 0.8),
                    inner_angle: 0.3,
                    outer_angle: 1.2,
                },
                ..light
            },
        ];
        // The ball ends its own light too, at any distance.
        let ball = Mat4::from_translation(Vec3::new(-1.0, 0.0, 0.0));
        for (object, tolerance) in [(scene.objects[0], 1), (gray_shape(Shape::Sphere, ball), 3)] {
            scene.objects = vec![object];
            let shaded = studio.draw_sized(&scene, 256);
            let open = studio.draw_sized(&without_shadows(&scene), 256);
            for (x, y, pixel) in shaded.enumerate_pixels() {
                let open = open.get_pixel(x, y);
                assert!(
                    pixel.0[0].abs_diff(open.0[0]) <= tolerance,
                    "{height} m of {range} m, ({x}, {y}): {pixel:?}, not {open:?}"
                );
            }
        }
    }
}

#[test]
fn lamps_without_room_for_shadows_still_shine() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = shaded_wall(Vec3::X, LightKind::Point);
    let mut light = scene.lights[0];
    light.color /= 3.0;
    // Six maps each, and only two lamps fit.
    scene.lights = vec![light; 3];
    let picture = studio.draw(&scene);
    let mut last = without_shadows(&scene);
    last.lights.truncate(1);
    let last = studio.draw(&last);
    let scene_open = studio.draw(&without_shadows(&scene));
    let mut shaded = 0;
    for ((actual, last), open) in picture.pixels().zip(last.pixels()).zip(scene_open.pixels()) {
        assert!(
            actual.0[0] >= last.0[0].saturating_sub(1),
            "{actual:?} {last:?}"
        );
        shaded += usize::from(actual.0[0].abs_diff(last.0[0]) <= 1 && open.0[0] > last.0[0] + 20);
    }
    assert!(shaded > 40, "{shaded}");
    // Far more than fit.
    scene.lights = vec![light; 300];
    studio.draw(&scene);
}

/// The same scene with only the light spread around bright things.
fn with_bloom(scene: &Scene, bloom: f32) -> Scene {
    Scene {
        effects: Effects {
            bloom,
            ..Effects::NONE
        },
        ..scene.clone()
    }
}

#[test]
fn bloom_leaves_even_light_alone() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = evenly_lit(1.0);
    scene.objects.push(gray_shape(
        Shape::Cube,
        Mat4::from_scale(Vec3::new(1000.0, 1000.0, 1.0)),
    ));
    for size in [(1, 1), (1, 64), (64, 1), (33, 17), (127, 64)] {
        let plain = studio.draw_rectangle(&scene, size);
        let spread = studio.draw_rectangle(&with_bloom(&scene, 1.0), size);
        for (a, b) in plain.iter().zip(spread.iter()) {
            assert!(a.abs_diff(*b) <= 1, "{size:?}: {a} {b}");
        }
    }
}

#[test]
fn bloom_spreads_the_same_to_every_side() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = evenly_lit(16.0);
    scene.sky = Sky {
        zenith: Vec3::ZERO,
        horizon: Vec3::ZERO,
        ground: Vec3::ZERO,
    };
    scene.objects.push(Object {
        shape: Shape::Cube,
        material: Material {
            emissive: Vec3::splat(200.0),
            ..Default::default()
        },
        ..Default::default()
    });
    // Odd sizes lose a line or a column each time they are halved.
    for (size, tolerance) in [(64, 2), (128, 2), (125, 4)] {
        let plain = studio.draw_sized(&scene, size);
        let spread = studio.draw_sized(&with_bloom(&scene, 0.1), size);
        let last = size - 1;
        for (x, y, pixel) in spread.enumerate_pixels() {
            for mirrored in [(last - x, y), (x, last - y), (y, x)] {
                let other = spread.get_pixel(mirrored.0, mirrored.1);
                assert!(
                    pixel[0].abs_diff(other[0]) <= tolerance,
                    "{size}: {x} {y} {pixel:?} {other:?}"
                );
            }
        }
        // From the edge of the cube on, there is less and less light, but for the
        // noise that hides bands.
        let row: Vec<_> = (size * 5 / 8..size)
            .map(|x| spread.get_pixel(x, size / 2)[0])
            .collect();
        assert!(row.is_sorted_by(|a, b| a + 2 >= *b), "{row:?}");
        assert!(row[0] > 60 && row[0] > row[row.len() - 1] + 20, "{row:?}");
        assert_eq!(plain.get_pixel(size * 5 / 8, size / 2)[0], 0);
    }
}

fn with_occlusion(scene: &Scene) -> Scene {
    Scene {
        effects: Effects {
            ambient_occlusion: true,
            ..Effects::NONE
        },
        ..scene.clone()
    }
}

const BOTH_PROJECTIONS: [Projection; 2] = [
    Projection::Perspective,
    Projection::Orthographic {
        height: 1.8,
        far: 100.0,
    },
];

/// A floor and a wall behind it, which meet at the origin, in an even light.
fn corner(projection: Projection) -> Scene {
    let mut scene = evenly_lit(1.0);
    scene.camera = Camera {
        position: Vec3::new(0.0, 0.7, 1.4),
        projection,
        ..Default::default()
    }
    .look_at(Vec3::ZERO);
    scene.objects = vec![
        gray_shape(
            Shape::Cube,
            block(Vec3::new(20.0, 1.0, 20.0), Vec3::new(0.0, -0.5, 0.0)),
        ),
        gray_shape(
            Shape::Cube,
            block(Vec3::new(20.0, 20.0, 1.0), Vec3::new(0.0, 0.0, -0.5)),
        ),
    ];
    scene
}

#[test]
fn open_surfaces_receive_all_the_light() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for projection in BOTH_PROJECTIONS {
        // From above to almost along the floor.
        for height in [8.0, 2.0, 0.3] {
            let mut scene = corner(projection);
            scene.objects.truncate(1);
            scene.camera.position.y = height;
            scene.camera = scene.camera.look_at(Vec3::ZERO);
            let plain = studio.draw_sized(&scene, 128);
            let occluded = studio.draw_sized(&with_occlusion(&scene), 128);
            for ((x, y, a), b) in plain.enumerate_pixels().zip(occluded.pixels()) {
                assert!(
                    a[0].abs_diff(b[0]) <= 2,
                    "{projection:?} {height}: {x} {y} {a:?} {b:?}"
                );
            }
        }
    }
}

#[test]
fn corners_receive_less_light_from_around_but_not_from_the_sun() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for projection in BOTH_PROJECTIONS {
        let scene = corner(projection);
        let plain = studio.draw_sized(&scene, 128);
        let occluded = studio.draw_sized(&with_occlusion(&scene), 128);
        // How much darker it gets each time farther from the corner, which is
        // in the middle.
        let lost = |y: u32| {
            let [a, b] = [&plain, &occluded].map(|image| image.get_pixel(64, y)[0]);
            i32::from(a) - i32::from(b)
        };
        for away in [[62, 59, 30], [65, 67, 100]] {
            let [near, middle, far] = away.map(lost);
            assert!(near > 8, "{projection:?}: {near}");
            assert!(near > middle && middle > far, "{near} {middle} {far}");
            assert!(far.abs() <= 2, "{projection:?}: {far}");
        }

        let sunny = Scene {
            sun: Sun {
                direction: Vec3::new(-0.5, -1.0, -1.0),
                color: Vec3::ONE,
                shadow_distance: 0.0,
            },
            sky: Sky {
                zenith: Vec3::ZERO,
                horizon: Vec3::ZERO,
                ground: Vec3::ZERO,
            },
            ..scene
        };
        assert!(studio.draw(&sunny) == studio.draw(&with_occlusion(&sunny)));
    }
}

#[test]
fn things_do_not_darken_what_is_far_behind_them() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for projection in BOTH_PROJECTIONS {
        let mut scene = evenly_lit(1.0);
        scene.camera.projection = projection;
        scene.objects = vec![
            gray_shape(
                Shape::Cube,
                block(Vec3::new(50.0, 50.0, 1.0), Vec3::new(0.0, 0.0, -1.5)),
            ),
            gray_shape(Shape::Cube, Mat4::from_scale(Vec3::splat(0.8))),
        ];
        let plain = studio.draw_sized(&scene, 128);
        let occluded = studio.draw_sized(&with_occlusion(&scene), 128);
        for (a, b) in plain.iter().zip(occluded.iter()) {
            assert!(a.abs_diff(*b) <= 2, "{projection:?}: {a} {b}");
        }
    }
}

fn with_reflections(scene: &Scene) -> Scene {
    Scene {
        effects: Effects {
            reflections: true,
            ..Effects::NONE
        },
        ..scene.clone()
    }
}

/// Gives off this color and reflects nothing.
fn glowing(emissive: Vec3) -> Material {
    Material {
        color: Vec3::ZERO,
        metallic: 1.0,
        emissive,
        ..Default::default()
    }
}

/// Bright metal.
fn mirror(roughness: f32) -> Material {
    Material {
        color: Vec3::ONE,
        metallic: 1.0,
        roughness,
        ..Default::default()
    }
}

/// A mirror for a floor, with something that glows standing on it. It starts at
/// `z` = 0 and the camera looks at it from the front.
fn mirror_floor(projection: Projection, glow: Vec3) -> Scene {
    let mut scene = evenly_lit(1.0);
    scene.camera = Camera {
        position: Vec3::new(0.0, 1.3, 3.0),
        projection,
        ..Default::default()
    }
    .look_at(Vec3::new(0.0, 0.1, 0.0));
    let floor = Mat4::from_scale(Vec3::splat(400.0));
    let thing = block(Vec3::ONE, Vec3::new(0.0, 0.5, -0.5));
    scene.objects = vec![
        Object {
            material: mirror(0.0),
            ..gray_shape(Shape::Plane, floor)
        },
        Object {
            material: glowing(glow),
            ..gray_shape(Shape::Cube, thing)
        },
    ];
    scene.haze_distance = f32::INFINITY;
    scene
}

#[test]
fn smooth_floors_reflect_what_stands_on_them() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let orthographic = Projection::Orthographic {
        height: 3.0,
        far: 100.0,
    };
    for projection in [Projection::Perspective, orthographic] {
        let mut scene = mirror_floor(projection, Vec3::X);
        scene.sky = Sky {
            zenith: Vec3::ZERO,
            horizon: Vec3::ZERO,
            ground: Vec3::ZERO,
        };
        let picture = studio.draw(&with_reflections(&scene));
        let thing = scene.objects[1].transform;
        let (mut found, mut empty) = (0, 0);
        for (x, y) in (0..SIZE).flat_map(|x| (0..SIZE).map(move |y| (x, y))) {
            let Some(point) = floor_at(&scene.camera, (x, y)) else {
                continue;
            };
            let to_eye = match projection {
                Projection::Perspective => scene.camera.position - point,
                Projection::Orthographic { .. } => -scene.camera.forward(),
            };
            // What one or two pixels may cover of the floor.
            let margin = 0.15;
            if crosses(point, to_eye, cube_box(thing, margin)) {
                continue;
            }
            let along = Vec3::new(-to_eye.x, to_eye.y, -to_eye.z);
            if crosses(point, along, cube_box(thing, -margin)) {
                found += 1;
                assert_color(&picture, (x, y), [1.0, 0.0, 0.0]);
            } else if !crosses(point, along, cube_box(thing, margin)) {
                empty += 1;
                assert_color(&picture, (x, y), [0.0; 3]);
            }
        }
        assert!(found > 50 && empty > 500, "{projection:?}: {found} {empty}");
    }
}

/// Everything is as bright as the sky, so a part of a reflection that is lost,
/// or counted twice, shows.
#[test]
fn reflections_join_what_is_around_without_a_seam() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for projection in BOTH_PROJECTIONS {
        for roughness in [0.0, 0.3, 0.6] {
            let mut scene = mirror_floor(projection, Vec3::ONE);
            scene.objects[0].material = mirror(roughness);
            scene.objects.push(Object {
                material: mirror(roughness),
                ..gray_shape(
                    Shape::Sphere,
                    Mat4::from_translation(Vec3::new(1.2, 0.5, 0.0)),
                )
            });
            let picture = studio.draw_sized(&with_reflections(&scene), 128);
            for (x, y, pixel) in picture.enumerate_pixels() {
                assert!(
                    pixel[0].abs_diff(shown(1.0)) <= 3,
                    "{projection:?} {roughness}: {x} {y} {pixel:?}"
                );
            }
        }
    }
}

#[test]
fn what_is_out_of_the_picture_is_not_reflected() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for projection in BOTH_PROJECTIONS {
        // Shows what is behind the camera, whose place in the picture has
        // something else.
        let mut scene = evenly_lit(1.0);
        scene.camera.projection = projection;
        scene.sky = colorful_sky();
        scene.objects = vec![
            Object {
                material: mirror(0.0),
                ..gray_shape(Shape::Cube, block(Vec3::new(9.0, 9.0, 1.0), Vec3::ZERO))
            },
            Object {
                material: glowing(Vec3::X),
                ..gray_shape(
                    Shape::Cube,
                    block(Vec3::splat(0.2), Vec3::new(0.0, 0.0, 4.0)),
                )
            },
        ];
        let plain = studio.draw(&scene);
        assert!(studio.draw(&with_reflections(&scene)) == plain);
    }
}
