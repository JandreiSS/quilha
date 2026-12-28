//! What can be pushed and carried. The origin is the center of each one, which
//! is also the center of its collider.

use std::error::Error;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use image::RgbaImage;
use quilha_engine::glam::{Mat4, Quat, Vec3};
use serde_json::json;

use super::Parts;
use super::glb::textures::tiled_noise;
use super::glb::{Glb, Surface, color, noise};
use super::materials::{Boards, Wood, ease, metal, wood};
use super::shell::put;

/// 0.45 m wide, of nailed slats.
pub fn wooden_crate(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let pine = wood(
        glb,
        &Wood {
            name: "pine",
            rgb: [206.0, 172.0, 126.0],
            contrast: 0.6,
            roughness: 0.66,
            worn: 0.35,
            salt: 400,
        },
    )?;
    let iron = metal(glb, "nails", [0.36, 0.33, 0.3], 0.5);
    const HALF: f32 = 0.225;
    const THICK: f32 = 0.018;
    const SLATS: usize = 4;
    let pitch = 2.0 * HALF / SLATS as f32;
    let mut slats = Boards::default();
    let mut nails = Surface::default();
    for side in 0..4 {
        let turn = Mat4::from_rotation_y(side as f32 * FRAC_PI_2);
        // The sides that meet at a corner do not go over each other.
        let long = if side % 2 == 0 {
            2.0 * (HALF - THICK)
        } else {
            2.0 * (HALF - 2.0 * THICK)
        };
        for slat in 0..SLATS {
            let y = pitch * (slat as f32 + 0.5) - HALF;
            let place = Vec3::new(0.0, y, HALF - THICK * 1.5);
            slats.turned(
                turn * Mat4::from_translation(place),
                Vec3::new(long, pitch - 0.009, THICK),
            );
        }
        let (post, inset) = (0.06, if side % 2 == 0 { 0.0 } else { THICK });
        for end in [-1.0, 1.0] {
            let x = end * (HALF - inset - post * 0.5);
            slats.turned(
                turn * Mat4::from_translation(Vec3::new(x, 0.0, HALF - THICK * 0.5)),
                Vec3::new(post, 2.0 * HALF, THICK),
            );
            for slat in 0..SLATS {
                for offset in [-0.028, 0.028] {
                    let y = pitch * (slat as f32 + 0.5) - HALF + offset;
                    let mut nail =
                        Surface::lathe(&[(0.0035, 0.0), (0.0028, 0.0009), (0.0, 0.001)], 10);
                    nail.transform(
                        turn * Mat4::from_rotation_translation(
                            Quat::from_rotation_x(FRAC_PI_2),
                            Vec3::new(x + 0.4 * offset, y, HALF - 0.0002),
                        ),
                    );
                    nails.append(nail);
                }
            }
        }
    }
    // The bottom and the lid, between the posts.
    let inner = 2.0 * (HALF - THICK);
    for y in [-1.0, 1.0] {
        for slat in 0..SLATS {
            let wide = inner / SLATS as f32;
            let z = wide * (slat as f32 + 0.5) - inner * 0.5;
            slats.add(
                Vec3::new(0.0, y * (HALF - THICK * 0.5 - 0.001), z),
                Vec3::new(inner, THICK, wide - 0.007),
            );
        }
    }
    // What is seen between the slats.
    slats.add(Vec3::ZERO, Vec3::splat(2.0 * (HALF - 2.0 * THICK) - 0.004));
    Ok(vec![(pine, slats.surface), (iron, nails)])
}

/// For basketball: 0.24 m wide, with pebbled leather and black seams.
pub fn ball(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    const SIZE: (u32, u32) = (2048, 1024);
    const RADIUS: f32 = 0.12;
    let skin: Vec<Skin> = (0..SIZE.0 * SIZE.1)
        .map(|i| {
            let turn = ((i % SIZE.0) as f32 + 0.5) / SIZE.0 as f32 * TAU;
            let down = ((i / SIZE.0) as f32 + 0.5) / SIZE.1 as f32 * PI;
            Skin::at(turn, down, RADIUS)
        })
        .collect();
    let at = |x: u32, y: u32| &skin[(y * SIZE.0 + x % SIZE.0) as usize];
    let worn = |x, y| {
        0.6 * tiled_noise((x, y), SIZE, (10, 6), 422)
            + 0.4 * tiled_noise((x, y), SIZE, (34, 18), 423)
    };

    // Only the relief needs every pixel.
    let colors = RgbaImage::from_fn(SIZE.0 / 2, SIZE.1 / 2, |x, y| {
        let (x, y) = (x * 2, y * 2);
        let (skin, worn) = (at(x, y), worn(x, y));
        // Dirt stays between the pebbles, and what is touched gets lighter.
        let shade = 0.66 + 0.3 * skin.pebble + 0.16 * (worn - 0.5);
        let leather = Vec3::new(196.0, 92.0 + 10.0 * worn, 40.0 + 14.0 * worn) * shade;
        let rubber = Vec3::new(27.0, 24.0, 23.0);
        color(leather.lerp(rubber, skin.seam).to_array(), 1.0)
    });
    // Meters of height, over the meters that a pixel really takes there.
    let bumps = RgbaImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let pixel = PI * RADIUS / SIZE.1 as f32;
        let level = ((y as f32 + 0.5) / SIZE.1 as f32 * PI).sin().max(0.02);
        let right = at(x + 1, y).height - at(x + SIZE.0 - 1, y).height;
        let (above, below) = (y.saturating_sub(1), (y + 1).min(SIZE.1 - 1));
        let up = at(x, above).height - at(x, below).height;
        let slope = Vec3::new(-right / level, -up, 2.0 * pixel).normalize();
        // In coarse steps, which do not show and take half of the space.
        color(((slope * 31.0).round() * 4.0 + 128.0).to_array(), 1.0)
    });
    let rough = RgbaImage::from_fn(SIZE.0 / 2, SIZE.1 / 2, |x, y| {
        let (x, y) = (x * 2, y * 2);
        let skin = at(x, y);
        let leather = 0.74 - 0.2 * skin.pebble - 0.1 * (worn(x, y) - 0.5);
        let rough = leather + (0.6 - leather) * skin.seam;
        color([0.0, rough * 255.0, 0.0], 1.0)
    });
    let [colors, bumps, rough] = [colors, bumps, rough].map(|image| glb.texture(&image));
    let leather = glb.material(json!({
        "name": "pebbled leather",
        "normalTexture": { "index": bumps? },
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": colors? },
            "metallicRoughnessTexture": { "index": rough? },
            "metallicFactor": 0.0,
        },
    }));
    Ok(vec![(leather, Surface::sphere(RADIUS))])
}

/// The surface of the ball at one place.
struct Skin {
    /// From 0, between pebbles, to 1, on top of one.
    pebble: f32,
    /// 1 inside of a seam.
    seam: f32,
    /// Meters.
    height: f32,
}

impl Skin {
    /// `turn` goes around `+Y` from `+Z`, and `down` starts at `+Y`.
    fn at(turn: f32, down: f32, radius: f32) -> Self {
        let (sin, cos) = turn.sin_cos();
        let (level, up) = down.sin_cos();
        let way = Vec3::new(sin * level, up, cos * level);
        let away = seam_distance(way) * radius;
        // In meters: half as wide as the seam, and where the leather bends into it.
        let seam = 1.0 - ease(0.0022, 0.0031, away);
        let bend = 1.0 - ease(0.0024, 0.0062, away);
        let pebble = pebble(turn, down, radius) * (1.0 - bend * bend);
        Self {
            pebble,
            seam,
            height: 0.00028 * pebble - 0.0011 * bend,
        }
    }
}

/// Radians to the nearest seam: two circles that cross at `+Y` and `-Y`, and a
/// loop at each side which comes closer to the middle at the front and the back.
fn seam_distance(way: Vec3) -> f32 {
    let circles = way.x.abs().min(way.z.abs()).asin();
    let side = way.x.abs().min(1.0).acos();
    let around = way.z.atan2(way.y);
    let loops = 0.86 - 0.2 * (2.0 * around).cos();
    let slant = 0.4 * (2.0 * around).sin() / side.sin().max(0.1);
    circles.min((side - loops).abs() / (1.0 + slant * slant).sqrt())
}

/// Rows of small domes, each a little out of its place.
fn pebble(turn: f32, down: f32, radius: f32) -> f32 {
    const APART: f32 = 0.0027;
    let rows = (PI * radius / (APART * 0.87)).round();
    let row = (down / PI * rows).floor();
    let mut nearest = f32::MAX;
    for row in [row - 1.0, row, row + 1.0] {
        let middle = (row + 0.5) / rows * PI;
        if !(0.0..PI).contains(&middle) {
            continue;
        }
        let around = radius * middle.sin();
        let count = (TAU * around / APART).round().max(1.0);
        let shift = 0.5 * (row as u32 % 2) as f32;
        let first = (turn / TAU * count - shift).floor();
        for index in [first - 1.0, first, first + 1.0, first + 2.0] {
            let own = index.rem_euclid(count) as u32;
            let off = |salt| 0.3 * (noise(own + salt, row as u32) - 0.5) * APART;
            let mut x = (turn / TAU * count - index - shift) * TAU * around / count;
            x += off(7919);
            let y = (down - middle) * radius + off(104_729);
            nearest = nearest.min(x.hypot(y));
        }
    }
    1.0 - ease(0.0004, APART * 0.56, nearest)
}

/// Of paint, 0.11 m wide and 0.14 m high.
pub fn can(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let tin = metal(glb, "tin", [0.72, 0.71, 0.68], 0.24);
    let paint = glb.plain("ochre label", [0.60, 0.30, 0.035], 0.42);
    let paper = glb.plain("white label", [0.80, 0.78, 0.70], 0.55);
    let ends = Surface::lathe(
        &[
            (0.0, -0.068),
            (0.050, -0.068),
            (0.052, -0.07),
            (0.055, -0.068),
            (0.055, -0.062),
            (0.0525, -0.06),
            (0.0525, 0.06),
            (0.055, 0.062),
            (0.055, 0.068),
            (0.052, 0.07),
            (0.049, 0.068),
            (0.047, 0.063),
            (0.040, 0.063),
            (0.039, 0.066),
            (0.0, 0.066),
        ],
        56,
    );
    let label = Surface::lathe(&[(0.0531, -0.055), (0.0531, 0.055)], 56);
    let band = Surface::lathe(&[(0.0534, -0.022), (0.0534, 0.018)], 56);
    Ok(vec![(tin, ends), (paint, label), (paper, band)])
}

/// Of steel, 0.28 by 0.2 by 0.16 m with its handle.
pub fn toolbox(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    let red = glb.plain("red paint", [0.40, 0.028, 0.018], 0.3);
    let steel = metal(glb, "steel", [0.62, 0.61, 0.58], 0.3);
    let grip = glb.plain("black grip", [0.02, 0.02, 0.02], 0.55);
    let mut body = Surface::default();
    put(
        &mut body,
        Vec3::new(0.0, -0.045, 0.0),
        Vec3::new(0.272, 0.11, 0.152),
        0.006,
    );
    // The lid is a little wider and slopes to the handle.
    let mut lid = Surface::rounded(Vec3::new(0.28, 0.05, 0.16), 0.006, 3, 1.0);
    for position in &mut lid.positions {
        if position.y > 0.0 {
            position.z *= 0.62;
        }
        position.y += 0.036;
    }
    lid.smooth();
    body.append(lid);
    let mut metal_parts = Surface::default();
    for x in [-0.085, 0.085] {
        put(
            &mut metal_parts,
            Vec3::new(x, 0.004, 0.0805),
            Vec3::new(0.026, 0.05, 0.006),
            0.002,
        );
    }
    let bar: Vec<Vec3> = [
        (-0.07, 0.055),
        (-0.07, 0.082),
        (-0.062, 0.092),
        (0.062, 0.092),
        (0.07, 0.082),
        (0.07, 0.055),
    ]
    .map(|(x, y)| Vec3::new(x, y, 0.0))
    .to_vec();
    metal_parts.append(Surface::tube(&bar, 0.0035, 10));
    let mut handle = Surface::default();
    put(
        &mut handle,
        Vec3::new(0.0, 0.092, 0.0),
        Vec3::new(0.09, 0.016, 0.02),
        0.007,
    );
    Ok(vec![(red, body), (steel, metal_parts), (grip, handle)])
}
