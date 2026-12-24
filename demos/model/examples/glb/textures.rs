//! Images that repeat at their edges.

use std::f32::consts::{PI, TAU};

use image::{Rgba, RgbaImage};
use quilha_engine::glam::Vec3;

use super::noise;

/// Noise that changes smoothly over a grid of `cells`, and repeats at the edges
/// of an image of this `size`.
pub fn tiled_noise((x, y): (u32, u32), size: (u32, u32), cells: (u32, u32), salt: u32) -> f32 {
    let (u, v) = (
        x as f32 / size.0 as f32 * cells.0 as f32,
        y as f32 / size.1 as f32 * cells.1 as f32,
    );
    let at =
        |column: u32, row: u32| noise(column % cells.0 + salt * 1009, row % cells.1 + salt * 31);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (column, row) = (u as u32, v as u32);
    let (tx, ty) = (ease(u.fract()), ease(v.fract()));
    let top = at(column, row) * (1.0 - tx) + at(column + 1, row) * tx;
    let bottom = at(column, row + 1) * (1.0 - tx) + at(column + 1, row + 1) * tx;
    top * (1.0 - ty) + bottom * ty
}

/// Dark and light lines along `u`, from 0 to 1.
pub fn wood_grain(at: (u32, u32), size: (u32, u32), salt: u32) -> f32 {
    let wave =
        tiled_noise(at, size, (3, 5), salt) + 0.35 * tiled_noise(at, size, (6, 14), salt + 1);
    let v = at.1 as f32 / size.1 as f32;
    let rings = 0.5 + 0.5 * ((wave * 1.6 + v * 11.0) * TAU).sin();
    let fibers = tiled_noise(at, size, (10, size.1 / 3), salt + 2);
    let tone = tiled_noise(at, size, (2, 7), salt + 3);
    0.3 * rings.powf(1.6) + 0.35 * fibers + 0.35 * tone
}

/// A normal map from heights in pixels. `+X` is towards `+u` and `+Y` towards
/// the top of the image.
pub fn relief(
    (width, height): (u32, u32),
    strength: f32,
    at: impl Fn(u32, u32) -> f32,
) -> RgbaImage {
    let heights: Vec<f32> = (0..width * height)
        .map(|i| at(i % width, i / width))
        .collect();
    let height_at = |x: u32, y: u32| heights[((y % height) * width + x % width) as usize];
    RgbaImage::from_fn(width, height, |x, y| {
        let right = (height_at(x + 1, y) - height_at(x + width - 1, y)) * 0.5;
        let down = (height_at(x, y + 1) - height_at(x, y + height - 1)) * 0.5;
        let normal = Vec3::new(-right * strength, down * strength, 1.0).normalize();
        let [r, g, b] = normal.to_array().map(|c| (c * 127.5 + 127.5).round() as u8);
        Rgba([r, g, b, 255])
    })
}

/// Marks of the trowel.
pub fn plaster_height(x: u32, y: u32) -> f32 {
    let size = (512, 512);
    4.0 * tiled_noise((x, y), size, (12, 12), 31)
        + 2.0 * tiled_noise((x, y), size, (40, 32), 32)
        + 0.8 * tiled_noise((x, y), size, (120, 120), 33)
}

/// Threads that go over and under each other.
pub fn weave_height(x: u32, y: u32) -> f32 {
    const THREAD: u32 = 8;
    let round = |at: u32| ((at % THREAD) as f32 / THREAD as f32 * PI).sin();
    let over = (x / THREAD + y / THREAD).is_multiple_of(2);
    let thread = if over {
        round(y) * (0.6 + 0.4 * round(x))
    } else {
        round(x) * (0.6 + 0.4 * round(y))
    };
    1.6 * thread + 0.8 * noise(x, y)
}
