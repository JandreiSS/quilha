//! The geometry of what a 2D scene has and the picture does not show: 2D
//! colliders, characters and the frame of the camera. All of it in the XY plane.

use std::f32::consts::{PI, TAU};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use quilha_engine::glam::{Mat4, Vec2, Vec3};
use quilha_engine::scene::{ComponentData, Sprite};

/// Width over height of the picture that a `Camera2d` is drawn for. The window
/// may have another: the height is what stays.
pub const FRAME_ASPECT: f32 = 16.0 / 9.0;
const RING: usize = 48;

/// The corners of what a `Camera2d` of `height` meters sees, around `matrix`.
pub fn frame(matrix: Mat4, height: f32) -> [Vec3; 4] {
    let center = matrix.w_axis.truncate();
    let half = Vec3::new(height * FRAME_ASPECT, height, 0.0) * 0.5;
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(x, y)| center + half * Vec3::new(x, y, 0.0))
}

/// The radius of a disc after `matrix`, which takes the larger of X and Y.
fn radius_of(matrix: Mat4, radius: f32) -> f32 {
    let x = matrix.x_axis.truncate().truncate().length();
    let y = matrix.y_axis.truncate().truncate().length();
    radius * x.max(y)
}

/// The lines around one 2D collider or character. Nothing for the rest.
pub fn outline(data: &ComponentData, matrix: Mat4, lines: &mut Vec<[Vec3; 2]>) {
    let mut closed = |points: Vec<Vec3>| {
        for (index, &from) in points.iter().enumerate() {
            lines.push([from, points[(index + 1) % points.len()]]);
        }
    };
    let center = matrix.w_axis.truncate();
    let around = |center: Vec3, radius: f32, angle: f32| {
        center + Vec3::new(angle.cos(), angle.sin(), 0.0) * radius
    };
    match data {
        ComponentData::BoxCollider2d(solid) => {
            let half = Vec2::new(solid.width, solid.height) * 0.5;
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
            closed(Vec::from(corners.map(|(x, y)| {
                matrix.transform_point3(Vec3::new(half.x * x, half.y * y, 0.0))
            })));
        }
        ComponentData::BallCollider2d(solid) => {
            let radius = radius_of(matrix, solid.radius);
            let ring = (0..RING).map(|part| {
                let angle = part as f32 / RING as f32 * TAU;
                around(center, radius, angle)
            });
            closed(ring.collect());
            // To see it turn.
            let turned = matrix.x_axis.truncate().normalize_or_zero();
            lines.push([center, center + turned * radius]);
        }
        ComponentData::Walker2d(walker) => {
            // A capsule that stands on the place of the entity.
            let radius = walker.radius;
            let low = center + Vec3::Y * radius;
            let high = center + Vec3::Y * (walker.height - radius).max(radius);
            let half = RING / 2;
            let arc = |center: Vec3, start: f32| {
                (0..=half)
                    .map(move |part| around(center, radius, start + part as f32 / half as f32 * PI))
            };
            closed(arc(high, 0.0).chain(arc(low, PI)).collect());
        }
        _ => {}
    }
}

/// Whether a point of the plane is inside of a 2D collider or character.
pub fn contains(data: &ComponentData, matrix: Mat4, point: Vec2) -> bool {
    let center = matrix.w_axis.truncate().truncate();
    match data {
        ComponentData::BoxCollider2d(solid) => {
            let inverse = matrix.inverse();
            let local = inverse.transform_point3(point.extend(matrix.w_axis.z));
            inverse.is_finite()
                && local.x.abs() <= solid.width * 0.5
                && local.y.abs() <= solid.height * 0.5
        }
        ComponentData::BallCollider2d(solid) => {
            point.distance(center) <= radius_of(matrix, solid.radius)
        }
        ComponentData::Walker2d(walker) => {
            let low = walker.radius;
            let high = (walker.height - walker.radius).max(low);
            let nearest = center + Vec2::Y * (point.y - center.y).clamp(low, high);
            point.distance(nearest) <= walker.radius
        }
        _ => false,
    }
}

/// The corners of a 2D collider before the `Transform`, which its `scale` sizes.
pub fn own_bounds(data: &ComponentData) -> Option<(Vec3, Vec3)> {
    let half = match data {
        ComponentData::BoxCollider2d(solid) => Vec2::new(solid.width, solid.height) * 0.5,
        ComponentData::BallCollider2d(solid) => Vec2::splat(solid.radius),
        _ => return None,
    };
    Some(((-half).extend(0.0), half.extend(0.0)))
}

/// Width and height of a PNG file in pixels, from its first bytes.
pub fn png_size(file: &Path) -> Option<(u32, u32)> {
    let mut head = [0; 24];
    File::open(file).ok()?.read_exact(&mut head).ok()?;
    if !head.starts_with(b"\x89PNG\r\n\x1a\n") || head[12..16] != *b"IHDR" {
        return None;
    }
    let number =
        |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    Some((number(16), number(20))).filter(|&(width, height)| width > 0 && height > 0)
}

/// The `height` that keeps the shape of one frame of an image of `size` pixels.
pub fn height_of(sprite: &Sprite, (width, height): (u32, u32)) -> f32 {
    let frame_width = f64::from(width) / f64::from(sprite.columns.max(1.0));
    let frame_height = f64::from(height) / f64::from(sprite.rows.max(1.0));
    let meters = f64::from(sprite.width) * frame_height / frame_width;
    let meters = (meters * 1e4).round() / 1e4;
    (meters as f32).clamp(0.001, 1000.0)
}
