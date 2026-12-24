//! Text and boxes over a picture of a single color.
//!
//! `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

use glam::{Vec2, Vec3, Vec4};
use quilha_render::{
    Camera, Effects, Gpu, OffscreenTarget, Overlay, OverlayItem, Place, RenderError, Renderer,
    RgbaImage, Scene, Sky, Sun, View, point_size, text_width,
};

const SIZES: [(u32, u32); 3] = [(480, 270), (1280, 720), (2560, 1440)];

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

    fn frame(&mut self, size: (u32, u32), scene: &Scene) -> RgbaImage {
        self.target(size)
            .frame(&self.gpu, &mut self.renderer, View::Scene(scene))
            .unwrap()
    }

    fn passes(&mut self, scene: &Scene) -> Vec<&'static str> {
        let target = self.target((64, 64));
        let view = View::Scene(scene);
        let timings = target.profile(&self.gpu, &mut self.renderer, view).unwrap();
        timings.passes.iter().map(|pass| pass.name).collect()
    }
}

/// Nothing but a sky of this gray, and the items over it.
fn over(gray: f32, items: Vec<OverlayItem>) -> Scene {
    let color = Vec3::splat(gray);
    Scene {
        sky: Sky {
            zenith: color,
            horizon: color,
            ground: color,
        },
        sun: Sun {
            color: Vec3::ZERO,
            ..Default::default()
        },
        effects: Effects::NONE,
        overlay: Overlay { items },
        ..Default::default()
    }
}

fn text(place: Place, size: f32, text: &str) -> OverlayItem {
    OverlayItem::Text {
        place,
        size,
        color: Vec4::ONE,
        text: text.into(),
    }
}

fn centered(x: f32, y: f32) -> Place {
    Place {
        anchor: Vec2::splat(0.5),
        offset: Vec2::new(x, y),
    }
}

/// First and last pixels, in x and y, that are at least half lit.
fn lit_bounds(image: &RgbaImage) -> [f32; 4] {
    let lit = image.enumerate_pixels().filter(|(.., p)| p.0[0] > 187);
    let start = [f32::MAX, f32::MAX, 0.0, 0.0];
    lit.fold(start, |[left, top, right, bottom], (x, y, _)| {
        let (x, y) = (x as f32, y as f32);
        [
            left.min(x),
            top.min(y),
            right.max(x + 1.0),
            bottom.max(y + 1.0),
        ]
    })
}

#[test]
fn boxes_are_where_they_should_in_any_size() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let item = OverlayItem::Box {
        place: Place {
            anchor: Vec2::new(1.0, 0.0),
            offset: Vec2::new(-160.0, 80.0),
        },
        size: Vec2::new(160.0, 64.0),
        radius: 0.0,
        color: Vec4::ONE,
    };
    for size in SIZES {
        let image = studio.frame(size, &over(0.0, vec![item.clone()]));
        let point = point_size(size);
        let right = size.0 as f32;
        let expected = [
            right - 240.0 * point,
            48.0 * point,
            right - 80.0 * point,
            112.0 * point,
        ];
        assert_eq!(lit_bounds(&image), expected, "{size:?}");
        // Edges on whole pixels are not blurred.
        assert!(image.pixels().all(|p| p.0[0] < 5 || p.0[0] == 255));
    }
}

#[test]
fn colors_blend_as_light_and_in_order() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let dot = |x, color| OverlayItem::Box {
        place: centered(x, 0.0),
        size: Vec2::splat(200.0),
        radius: 100.0,
        color,
    };
    let items = vec![
        dot(-150.0, Vec4::new(1.0, 1.0, 1.0, 0.5)),
        dot(150.0, Vec4::ONE),
        dot(150.0, Vec4::new(1.0, 0.0, 0.0, 1.0)),
    ];
    let image = studio.frame((960, 720), &over(0.0, items));
    // Half of the light of white, and not half of its number.
    assert!(image.get_pixel(330, 360).0[0].abs_diff(188) <= 1);
    let red = image.get_pixel(630, 360).0;
    assert_eq!(red, [255, 0, 0, 255]);
    // Round corners: out along the diagonal, in along the axis.
    assert!(image.get_pixel(630 + 80, 360 + 80).0[0] < 5);
    assert_eq!(image.get_pixel(630 + 95, 360).0[0], 255);
}

#[test]
fn text_is_centered_and_sharp_in_any_size() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (word, height) = ("Hall", 160.0);
    let place = Place {
        anchor: Vec2::new(0.25, 0.5),
        offset: Vec2::new(60.0, 0.0),
    };
    for size in SIZES {
        let image = studio.frame(size, &over(0.0, vec![text(place, height, word)]));
        let point = point_size(size);
        let center = Vec2::new(size.0 as f32 * 0.25 + 60.0 * point, size.1 as f32 * 0.5);
        let half = text_width(word, height) * point * 0.5;
        let [left, top, right, bottom] = lit_bounds(&image);
        // Letters have a little room at both sides.
        let room = 0.12 * height * point;
        for (edge, expected) in [
            (left, center.x - half + room * 0.5),
            (right, center.x + half - room * 0.5),
        ] {
            assert!((edge - expected).abs() <= room * 0.5 + 1.0, "{size:?}");
        }
        assert!(((top + bottom) * 0.5 - center.y).abs() < 0.06 * height * point);

        // The stems of the H, below its bar: one pixel at each edge may be gray.
        let y = (bottom - 0.15 * height * point) as u32;
        let row = (left as u32 - 2..(left + 0.6 * height * point) as u32)
            .map(|x| image.get_pixel(x, y).0[0]);
        let row: Vec<_> = row.collect();
        assert!(row.iter().filter(|&&p| p == 255).count() >= 2, "{row:?}");
        for three in row.windows(2) {
            let gray = three.iter().all(|p| (8..250).contains(p));
            assert!(!gray, "{size:?}: {row:?}");
        }
    }
}

/// White letters over a white picture show by their outline.
#[test]
fn light_text_is_read_over_anything() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    for size in SIZES {
        let prompt = text(centered(0.0, 0.0), 22.0, "Abrir");
        let picture = studio.frame(size, &over(50.0, Vec::new()));
        let background = picture.get_pixel(0, 0).0[0];
        assert!(background > 240, "{background}");
        let image = studio.frame(size, &over(50.0, vec![prompt]));
        let dark = image.pixels().filter(|p| p.0[0] < 110).count() as f32;
        // As much of it as the strokes, at least.
        let point = point_size(size);
        let wanted = 0.15 * text_width("Abrir", 22.0) * 22.0 * point * point;
        assert!(dark > wanted, "{size:?}: {dark}, {wanted}");
        assert!(image.pixels().any(|p| p.0[0] >= 250), "{size:?}");
    }
}

#[test]
fn unknown_characters_are_question_marks() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut draw = |word| {
        let item = text(centered(0.0, 0.0), 60.0, word);
        studio.frame((480, 270), &over(0.0, vec![item]))
    };
    assert!(draw("a漢b") == draw("a?b"));
    assert!(draw("ação") != draw("a??o"));
}

#[test]
fn an_empty_overlay_adds_no_pass() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let empty = over(0.2, Vec::new());
    let item = text(centered(0.0, 0.0), 60.0, "a");
    let expected = studio.frame((64, 64), &empty);
    assert!(!studio.passes(&empty).contains(&"overlay"));
    assert_eq!(
        studio.passes(&over(0.2, vec![item.clone()])).last(),
        Some(&"overlay")
    );
    // Items that show nothing do not count, whatever their numbers are.
    let mut useless = vec![text(centered(0.0, 0.0), 60.0, "  ")];
    for number in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        useless.push(text(centered(0.0, 0.0), number, "a"));
        useless.push(OverlayItem::Box {
            place: centered(0.0, 0.0),
            size: Vec2::new(10.0, number),
            radius: number,
            color: Vec4::ONE,
        });
    }
    useless.push(text(centered(f32::NAN, 0.0), 60.0, "a"));
    let useless = over(0.2, useless);
    assert!(!studio.passes(&useless).contains(&"overlay"));

    // What was over the last frames leaves nothing behind.
    studio.renderer = Renderer::new(&studio.gpu, OffscreenTarget::FORMAT);
    let first = studio.frame((64, 64), &over(0.2, vec![item]));
    let after = studio.frame((64, 64), &empty);
    studio.renderer = Renderer::new(&studio.gpu, OffscreenTarget::FORMAT);
    assert!(studio.frame((64, 64), &empty) == expected && first != expected);
    assert!(studio.frame((64, 64), &empty) == after);
}

#[test]
fn a_full_atlas_starts_again() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let size = (960, 720);
    let letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let menu = over(0.0, vec![text(centered(0.0, 0.0), 30.0, "Menu")]);
    let expected = studio.frame(size, &menu);
    // Each fits by itself, but not with all of the ones before it.
    let line = |height: u32| over(0.0, vec![text(centered(0.0, 0.0), height as f32, letters)]);
    let heights = || (60..100).step_by(4);
    let images: Vec<_> = heights().map(|h| studio.frame(size, &line(h))).collect();
    for (height, image) in heights().zip(images).skip(5) {
        studio.renderer = Renderer::new(&studio.gpu, OffscreenTarget::FORMAT);
        assert!(studio.frame(size, &line(height)) == image, "{height}");
    }
    // Too much for any atlas, and a letter larger than one.
    let mut items: Vec<_> = (60..90)
        .step_by(3)
        .map(|height| text(centered(0.0, 0.0), height as f32, letters))
        .collect();
    items.push(text(centered(0.0, 0.0), 1e9, "W"));
    studio.frame(size, &over(0.0, items));
    let scene = Scene {
        camera: Camera {
            shot: 1,
            ..menu.camera
        },
        ..menu
    };
    assert!(studio.frame(size, &scene) == expected);
}
