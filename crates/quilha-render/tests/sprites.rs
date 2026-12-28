//! Flat images over a color and over a 3D picture.
//!
//! `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU. A picture
//! to look at comes from `cargo test -p quilha-render --test sprites -- --ignored`,
//! in `out/sprites.png`.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

use std::path::Path;

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use quilha_render::{
    Camera, Effects, Gpu, Lighting, Object, OffscreenTarget, Overlay, OverlayItem, Place,
    Projection, RenderError, Renderer, RgbaImage, Scene, Sprite, SpriteImageId, SpriteSheet, View,
};

const SIZE: (u32, u32) = (96, 64);

struct Studio {
    gpu: Gpu,
    renderer: Renderer,
    size: (u32, u32),
}

impl Studio {
    /// Returns `None`, with a message, when this computer has no usable GPU.
    fn new() -> Option<Self> {
        match Gpu::headless() {
            Ok(gpu) => Some(Self {
                renderer: Renderer::new(&gpu, OffscreenTarget::FORMAT),
                gpu,
                size: SIZE,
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

    fn target(&self) -> OffscreenTarget {
        OffscreenTarget::new(&self.gpu, self.size.0, self.size.1).unwrap()
    }

    fn add(&mut self, image: &RgbaImage, columns: u32, rows: u32, pixel: bool) -> SpriteImageId {
        let sheet = SpriteSheet {
            columns,
            rows,
            pixel,
        };
        self.renderer
            .add_sprite_image(&self.gpu, image, sheet)
            .unwrap()
    }

    /// An image with a single color.
    fn plain(&mut self, color: [u8; 4]) -> SpriteImageId {
        self.add(&RgbaImage::from_pixel(4, 4, color.into()), 1, 1, false)
    }

    fn capture(&mut self, scene: &Scene) -> RgbaImage {
        let view = View::Scene(scene);
        self.target()
            .capture(&self.gpu, &mut self.renderer, view)
            .unwrap()
    }

    fn frame(&mut self, scene: &Scene) -> RgbaImage {
        let view = View::Scene(scene);
        self.target()
            .frame(&self.gpu, &mut self.renderer, view)
            .unwrap()
    }

    fn passes(&mut self, scene: &Scene) -> Vec<&'static str> {
        let view = View::Scene(scene);
        let target = self.target();
        let timings = target.profile(&self.gpu, &mut self.renderer, view).unwrap();
        timings.passes.iter().map(|pass| pass.name).collect()
    }

    /// A square with its center at this pixel, counted from the top left.
    fn sprite(&self, image: SpriteImageId, center: Vec2, size: Vec2) -> Sprite {
        let from_middle = center - Vec2::new(self.size.0 as f32, self.size.1 as f32) * 0.5;
        let place = Vec3::new(from_middle.x, -from_middle.y, 0.0);
        Sprite {
            image,
            transform: Mat4::from_translation(place) * Mat4::from_scale(size.extend(1.0)),
            frame: 0,
            flip_x: false,
            color: Vec3::ONE,
            opacity: 1.0,
            glow: false,
            layer: 0.0,
            order: 0.0,
        }
    }

    /// Covers everything.
    fn cover(&self, image: SpriteImageId) -> Sprite {
        let size = Vec2::new(self.size.0 as f32, self.size.1 as f32);
        self.sprite(image, size * 0.5, size)
    }

    /// Nothing in 3D, and a camera that sees one meter in each pixel.
    fn flat(&self, backdrop: Vec3, sprites: Vec<Sprite>) -> Scene {
        Scene {
            camera: Camera {
                position: Vec3::Z * 5.0,
                projection: Projection::Orthographic {
                    height: self.size.1 as f32,
                    far: 10.0,
                },
                ..Default::default()
            },
            sprites,
            backdrop: Some(backdrop),
            ..Default::default()
        }
    }
}

fn to_light(channel: u8) -> f32 {
    let color = f32::from(channel) / 255.0;
    if color <= 0.04045 {
        color / 12.92
    } else {
        ((color + 0.055) / 1.055).powf(2.4)
    }
}

fn light_of(color: [u8; 3]) -> Vec3 {
    Vec3::from_array(color.map(to_light))
}

/// An image of noise, without transparency.
fn noise(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        let [r, g, b, _] = (x * 7919 + y * 104_729 + 1)
            .wrapping_mul(2_654_435_761)
            .to_le_bytes();
        [r, g, b, 255].into()
    })
}

fn a_cube() -> Scene {
    Scene {
        objects: vec![Object {
            transform: Mat4::from_translation(Vec3::Y * 1.7),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn colors_are_the_ones_of_the_files() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let backdrop = [37, 99, 200];
    let (picture, place) = (noise(32, 16), (20, 30));
    for pixel in [false, true] {
        let image = studio.add(&picture, 1, 1, pixel);
        let center = Vec2::new(36.0, 38.0);
        let sprite = studio.sprite(image, center, Vec2::new(32.0, 16.0));
        let mut scene = studio.flat(light_of(backdrop), vec![sprite]);
        // Neither has a say in it.
        scene.camera.exposure = 3.0;
        scene.effects.bloom = 1.0;
        let shown = studio.capture(&scene);
        for (x, y, found) in shown.enumerate_pixels() {
            let inside = x.checked_sub(place.0).zip(y.checked_sub(place.1));
            let expected = inside.and_then(|(x, y)| picture.get_pixel_checked(x, y));
            let [r, g, b] = backdrop;
            let expected = expected.map_or([r, g, b, 255], |pixel| pixel.0);
            assert_eq!(found.0, expected, "{x} {y} {pixel}");
        }
        assert!(studio.frame(&scene) == shown);

        // Over a 3D picture, only the sprite is exact.
        scene.backdrop = None;
        for shown in [studio.frame(&scene), studio.capture(&scene)] {
            for (x, y, expected) in picture.enumerate_pixels() {
                assert_eq!(shown.get_pixel(place.0 + x, place.1 + y), expected);
            }
        }
    }
}

#[test]
fn frames_do_not_leak_into_each_other() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let sheet = RgbaImage::from_fn(192, 192, |x, y| match (x / 64, y / 64) {
        (1, 1) => [255, 0, 0, 255].into(),
        _ => [0, 255, 0, 255].into(),
    });
    for pixel in [false, true] {
        let image = studio.add(&sheet, 3, 3, pixel);
        for side in [8.0, 3.3, 90.0] {
            let sprite = Sprite {
                frame: 4,
                ..studio.sprite(image, Vec2::new(40.3, 30.1), Vec2::splat(side))
            };
            let scene = studio.flat(Vec3::ZERO, vec![sprite]);
            let shown = studio.capture(&scene);
            assert!(shown.pixels().any(|p| p.0[0] == 255), "{side}");
            assert!(shown.pixels().all(|p| p.0[1] == 0), "{side}");
        }
    }
}

#[test]
fn frames_count_from_the_top_left_and_flip_in_place() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    // Each frame has a number in red, and green on its left half.
    let sheet = RgbaImage::from_fn(24, 16, |x, y| {
        let frame = y / 8 * 3 + x / 8;
        let green = if x % 8 < 4 { 200 } else { 0 };
        [frame as u8 * 40 + 10, green, 0, 255].into()
    });
    let image = studio.add(&sheet, 3, 2, true);
    for frame in 0..6 {
        for flip_x in [false, true] {
            let sprite = Sprite {
                frame,
                flip_x,
                ..studio.sprite(image, Vec2::splat(20.0), Vec2::splat(16.0))
            };
            let scene = studio.flat(Vec3::ZERO, vec![sprite]);
            let shown = studio.capture(&scene);
            let [left, right] = [15, 25].map(|x| shown.get_pixel(x, 20).0);
            let red = frame as u8 * 40 + 10;
            assert_eq!([left[0], right[0]], [red; 2], "{frame}");
            assert_eq!([left[1] > 0, right[1] > 0], [!flip_x, flip_x], "{frame}");
        }
    }
}

#[test]
fn soft_edges_are_never_darker_than_both_sides() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for color in [255, 180] {
        // Transparent pixels are black, as most programs save them.
        let disc = RgbaImage::from_fn(64, 64, |x, y| {
            let from_center = Vec2::new(x as f32 - 31.5, y as f32 - 31.5).length();
            let alpha = ((28.0 - from_center) / 4.0).clamp(0.0, 1.0);
            let color = if alpha > 0.0 { color } else { 0 };
            [color, color, color, (alpha * 255.0) as u8].into()
        });
        for pixel in [false, true] {
            let image = studio.add(&disc, 1, 1, pixel);
            for side in [9.0, 23.7, 64.0, 150.0] {
                let mut sprite = studio.sprite(image, Vec2::new(47.7, 31.2), Vec2::splat(side));
                sprite.transform *= Mat4::from_rotation_z(0.4);
                let scene = studio.flat(Vec3::ONE, vec![sprite]);
                let shown = studio.capture(&scene);
                let darkest = shown.pixels().map(|p| p.0[0]).min().unwrap();
                assert!(darkest >= color - 1, "{darkest} {side} {pixel}");
                assert!(darkest <= color.saturating_add(1), "not drawn");
            }
        }
    }
}

/// The light of each texel is spread over the same width, and moves as much as the
/// image does.
#[test]
fn pixel_art_moves_without_shaking() {
    const SCALE: f32 = 3.3;
    let Some(mut studio) = Studio::new() else {
        return;
    };
    // One white column in each four.
    let stripes = RgbaImage::from_fn(16, 4, |x, _| {
        let color = if x % 4 == 2 { 255 } else { 0 };
        [color, color, color, 255].into()
    });
    let image = studio.add(&stripes, 1, 1, true);
    for step in 0..40 {
        let shift = step as f32 * 0.1;
        let left = 10.0 + shift;
        let size = Vec2::new(16.0, 4.0) * SCALE;
        let center = Vec2::new(left + size.x * 0.5, 30.0);
        let scene = studio.flat(Vec3::ZERO, vec![studio.sprite(image, center, size)]);
        let shown = studio.frame(&scene);
        for column in [2, 6, 10, 14] {
            let expected = left + (column as f32 + 0.5) * SCALE;
            let around = (expected as u32 - 5)..(expected as u32 + 6);
            let lights: Vec<_> = around
                .map(|x| (x as f32 + 0.5, to_light(shown.get_pixel(x, 30).0[0])))
                .collect();
            let width: f32 = lights.iter().map(|(_, light)| light).sum();
            let middle = lights.iter().map(|(x, light)| x * light).sum::<f32>() / width;
            assert!((width - SCALE).abs() < 0.05, "{step} {column}: {width}");
            assert!((middle - expected).abs() < 0.05, "{step} {column}");
            let partial = lights.iter().filter(|(_, l)| (0.01..0.99).contains(l));
            assert!(partial.count() <= 2, "{step} {column}: {lights:?}");
        }
    }
}

#[test]
fn layers_then_orders_then_places_decide_what_is_in_front() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let colors = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    let [red, green, blue] = colors.map(|color| studio.plain(color));
    for (sprites, expected) in [
        ([(red, 0.0, 0.0), (green, 0.0, 0.0), (blue, 0.0, 0.0)], 2),
        ([(red, 0.0, 1.0), (green, 0.0, 0.0), (blue, 0.0, 0.0)], 0),
        ([(red, 0.0, 9.0), (green, 0.5, -9.0), (blue, 0.0, 9.0)], 1),
        ([(red, -1.0, 9.0), (green, -2.0, 9.0), (blue, -3.0, 9.0)], 0),
    ] {
        let sprites = sprites.map(|(image, layer, order)| Sprite {
            layer,
            order,
            ..studio.cover(image)
        });
        let scene = studio.flat(Vec3::ZERO, sprites.to_vec());
        let shown = studio.capture(&scene);
        assert_eq!(shown.get_pixel(40, 40).0, colors[expected], "{sprites:?}");
    }
}

#[test]
fn colors_opacity_and_glow_work_on_light() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let white = studio.plain([255; 4]);
    let behind = Vec3::new(0.2, 0.5, 0.9);
    let sprite = Sprite {
        color: Vec3::new(1.0, 0.5, 0.25),
        opacity: 0.4,
        ..studio.cover(white)
    };
    let light = sprite.color * sprite.opacity;
    for (sprite, expected) in [
        (sprite, light + behind * 0.6),
        (
            Sprite {
                glow: true,
                ..sprite
            },
            (light + behind).min(Vec3::ONE),
        ),
        (
            Sprite {
                opacity: 7.0,
                ..sprite
            },
            sprite.color,
        ),
    ] {
        let scene = studio.flat(behind, vec![sprite]);
        let [r, g, b, a] = studio.capture(&scene).get_pixel(9, 9).0;
        let found = light_of([r, g, b]);
        assert!(found.abs_diff_eq(expected, 0.01), "{found} {expected}");
        assert_eq!(a, 255);
    }
}

/// Neither the depth of the camera nor its place in it hides a sprite, except
/// behind a camera with perspective.
#[test]
fn only_what_is_behind_the_camera_is_hidden() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let white = studio.plain([255; 4]);
    let lit = |studio: &mut Studio, projection, z| {
        let mut sprite = studio.cover(white);
        sprite.transform = Mat4::from_translation(Vec3::Z * z) * sprite.transform;
        let mut scene = studio.flat(Vec3::ZERO, vec![sprite]);
        scene.camera.projection = projection;
        studio.frame(&scene).get_pixel(48, 32).0[0] == 255
    };
    let flat = Projection::Orthographic {
        height: 64.0,
        far: 10.0,
    };
    for z in [0.0, 4.99, 50.0, -500.0] {
        assert!(lit(&mut studio, flat, z), "{z}");
    }
    for (z, expected) in [(0.0, true), (4.99, true), (-40.0, true), (6.0, false)] {
        assert_eq!(lit(&mut studio, Projection::Perspective, z), expected);
    }
}

#[test]
fn only_the_passes_that_are_needed_run() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let white = studio.plain([255; 4]);
    let label = OverlayItem::Text {
        place: Place::default(),
        size: 20.0,
        color: Vec4::ONE,
        text: "Text".into(),
    };
    for lighting in [Lighting::Baked, Lighting::Traced] {
        studio.renderer.set_lighting(lighting);
        let mut scene = studio.flat(Vec3::ONE, vec![studio.cover(white)]);
        scene.objects = a_cube().objects;
        assert_eq!(studio.passes(&scene), ["sprites"]);
        scene.overlay.items.push(label.clone());
        assert_eq!(studio.passes(&scene), ["sprites", "overlay"]);
        scene.sprites.clear();
        assert_eq!(studio.passes(&scene), ["sprites", "overlay"], "the color");

        let mut scene = Scene {
            sprites: vec![studio.cover(white)],
            overlay: Overlay {
                items: vec![label.clone()],
            },
            ..a_cube()
        };
        scene.camera.position = Vec3::Z * 100.0;
        let passes = studio.passes(&scene);
        assert!(passes.ends_with(&["tonemap", "sprites", "overlay"]));
        // Out of view.
        scene.sprites[0].transform = Mat4::from_translation(Vec3::X * 1e6);
        let passes = studio.passes(&scene);
        assert!(passes.ends_with(&["tonemap", "overlay"]));
    }
}

/// What a flat picture skips is not taken as done by the next one, nor the other
/// way around.
#[test]
fn flat_and_solid_pictures_do_not_affect_each_other() {
    let (Some(mut first), Some(mut second)) = (Studio::new(), Studio::new()) else {
        return;
    };
    let solid = Scene {
        effects: Effects::default(),
        ..a_cube()
    };
    let flat = |studio: &mut Studio| {
        let image = studio.add(&noise(8, 8), 1, 1, true);
        let mut scene = studio.flat(Vec3::splat(0.2), vec![studio.cover(image)]);
        scene.overlay.items.push(OverlayItem::Box {
            place: Place {
                anchor: Vec2::splat(0.5),
                offset: Vec2::ZERO,
            },
            size: Vec2::splat(200.0),
            radius: 30.0,
            color: Vec4::new(1.0, 0.0, 0.0, 0.5),
        });
        studio.capture(&scene)
    };
    let expected = (flat(&mut first), first.capture(&solid));
    let solid = second.capture(&solid);
    assert!(expected == (flat(&mut second), solid));
}

#[test]
fn what_cannot_be_drawn_is_left_out() {
    let (Some(mut studio), Some(mut other)) = (Studio::new(), Studio::new()) else {
        return;
    };
    let white = studio.plain([255; 4]);
    let foreign = other.plain([255; 4]);
    let good = studio.cover(white);
    let sprites = vec![
        studio.cover(foreign),
        Sprite { frame: 1, ..good },
        Sprite {
            frame: u32::MAX,
            ..good
        },
        Sprite {
            transform: good.transform * f32::NAN,
            ..good
        },
        Sprite {
            opacity: f32::NAN,
            ..good
        },
        Sprite {
            layer: f32::INFINITY,
            ..good
        },
        Sprite {
            transform: Mat4::ZERO,
            ..good
        },
    ];
    let mut scene = studio.flat(Vec3::ZERO, sprites);
    let is_black = |image: RgbaImage| image.pixels().all(|p| p.0 == [0, 0, 0, 255]);
    assert!(is_black(studio.capture(&scene)));
    scene.backdrop = Some(Vec3::new(f32::NAN, -1.0, f32::NEG_INFINITY));
    assert!(is_black(studio.capture(&scene)));
    // Finite, so it is drawn, by a GPU that may not take such numbers well.
    scene.sprites = vec![Sprite {
        transform: Mat4::from_scale(Vec3::splat(f32::MAX)),
        ..good
    }];
    studio.capture(&scene);
    scene.sprites = vec![good];
    scene.camera.position.x = f32::NAN;
    assert!(is_black(studio.capture(&scene)));
}

#[test]
fn images_that_do_not_fit_their_grid_are_refused() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for (size, (columns, rows), reason) in [
        ((10, 10), (3, 1), "10 pixels do not divide into 3"),
        ((10, 9), (1, 2), "9 pixels do not divide into 2"),
        ((10, 10), (0, 1), "no frames"),
        ((10, 10), (1, 0), "no frames"),
        ((0, 10), (1, 1), "empty"),
        ((257, 1), (257, 1), "257 frames"),
        ((10, 10), (u32::MAX, u32::MAX), "frames"),
        ((8193, 1), (1, 1), "8193x1"),
    ] {
        let image = RgbaImage::new(size.0, size.1);
        let sheet = SpriteSheet {
            columns,
            rows,
            pixel: false,
        };
        let added = studio.renderer.add_sprite_image(&studio.gpu, &image, sheet);
        let error = added.unwrap_err();
        assert!(matches!(error, RenderError::BadSheet(_)), "{error}");
        assert!(error.to_string().contains(reason), "{error}");
    }
    // The most there can be.
    studio.add(&noise(256, 3), 256, 1, false);
}

#[test]
#[ignore = "draws a picture to look at"]
fn a_picture_to_look_at() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    studio.size = (1280, 720);
    let soft = |x: u32, y: u32, side: f32| {
        let half = side * 0.5;
        Vec2::new(x as f32 + 0.5 - half, y as f32 + 0.5 - half) / half
    };
    // Four leaves of different colors, with round edges.
    let leaves = RgbaImage::from_fn(512, 256, |x, y| {
        let at = soft(x % 128, y % 128, 128.0);
        let edge = 0.85 * (1.0 - at.x.abs()).max(0.0).powf(0.6);
        let alpha = ((edge - at.y.abs()) * 30.0).clamp(0.0, 1.0);
        let vein = if at.y.abs() < 0.04 { 60 } else { 0 };
        let color = [[80, 150, 60], [200, 140, 40], [190, 70, 40], [90, 110, 170]];
        let [r, g, b] = color[(x / 128) as usize].map(|c: u8| c.saturating_add(vein));
        [r, g, b, (alpha * 255.0) as u8].into()
    });
    let light = RgbaImage::from_fn(128, 128, |x, y| {
        let power = (1.0 - soft(x, y, 128.0).length()).max(0.0).powi(2);
        [255, 255, 255, (power * 255.0) as u8].into()
    });
    let boat = [
        "................",
        ".......k........",
        ".......krr......",
        ".......krrr.....",
        ".....w.kwww.....",
        "....ww.kwwww....",
        "...www.krrrr....",
        "...www.krrrrr...",
        "..wwww.kwwwww...",
        "..wwww.kwwwwww..",
        ".......k........",
        ".bbbbbbbbbbbbbb.",
        ".boooooooooooob.",
        "..bbbbbbbbbbbb..",
        "....bbbbbbbb....",
        "................",
    ];
    let boat = RgbaImage::from_fn(16, 16, |x, y| {
        match boat[y as usize].as_bytes()[x as usize] {
            b'r' => [214, 50, 40, 255],
            b'b' => [110, 60, 20, 255],
            b'w' => [240, 235, 220, 255],
            b'k' => [30, 20, 20, 255],
            b'o' => [220, 170, 60, 255],
            _ => [0; 4],
        }
        .into()
    });
    let leaves = studio.add(&leaves, 4, 2, false);
    let light = studio.add(&light, 1, 1, false);
    let [soft_boat, hard_boat] = [false, true].map(|pixel| studio.add(&boat, 1, 1, pixel));
    let turned = |mut sprite: Sprite, angle: f32| {
        sprite.transform *= Mat4::from_quat(Quat::from_rotation_z(angle));
        sprite
    };
    let mut sprites = Vec::new();
    for index in 0..24 {
        let at = Vec2::new(
            60.0 + index as f32 * 50.0,
            130.0 + (index % 3) as f32 * 40.0,
        );
        let sprite = Sprite {
            frame: index % 4,
            opacity: if index % 5 == 0 { 0.5 } else { 1.0 },
            order: -(index as f32),
            ..studio.sprite(leaves, at, Vec2::splat(150.0))
        };
        sprites.push(turned(sprite, index as f32 * 0.5));
    }
    for (index, side) in [16.0, 40.0, 53.0, 120.0, 200.0].into_iter().enumerate() {
        let x = [40.0, 90.0, 160.0, 270.0, 450.0][index];
        for (image, x) in [(hard_boat, x), (soft_boat, x + 640.0)] {
            let sprite = Sprite {
                flip_x: index % 2 == 1,
                ..studio.sprite(image, Vec2::new(x, 420.0), Vec2::splat(side))
            };
            let angle = if index == 3 { 0.35 } else { 0.0 };
            sprites.push(turned(sprite, angle));
        }
    }
    for (index, color) in [Vec3::new(1.0, 0.5, 0.1), Vec3::new(0.1, 0.5, 1.0)]
        .into_iter()
        .enumerate()
    {
        for glow in [false, true] {
            let x = 200.0 + index as f32 * 120.0 + if glow { 640.0 } else { 0.0 };
            sprites.push(Sprite {
                color,
                glow,
                layer: 1.0,
                ..studio.sprite(light, Vec2::new(x, 600.0), Vec2::splat(230.0))
            });
        }
    }
    let scene = studio.flat(light_of([70, 80, 100]), sprites);
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&folder).unwrap();
    let shown = studio.capture(&scene);
    shown.save(folder.join("sprites.png")).unwrap();
}
