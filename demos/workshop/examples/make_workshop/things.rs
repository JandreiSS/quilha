//! What can be pushed and carried. The origin is the center of each one, which
//! is also the center of its collider.

use std::error::Error;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use image::RgbaImage;
use quilha_engine::glam::{Mat4, Quat, Vec3};
use serde_json::json;

use super::Parts;
use super::glb::textures::{relief, tiled_noise};
use super::glb::{Glb, Surface, color};
use super::materials::{Boards, Wood, metal, wood};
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

/// Of leather, as those for exercise. 0.35 m wide.
pub fn ball(glb: &mut Glb) -> Result<Parts, Box<dyn Error>> {
    const SIZE: (u32, u32) = (512, 256);
    const RADIUS: f32 = 0.175;
    let wrinkles = |x, y| {
        1.4 * tiled_noise((x, y), SIZE, (128, 64), 420)
            + 1.2 * tiled_noise((x, y), SIZE, (50, 26), 421)
    };
    let bumps = glb.texture(&relief(SIZE, 0.7, wrinkles))?;
    let tan = glb.texture(&RgbaImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let worn = tiled_noise((x, y), SIZE, (9, 6), 422);
        color(
            [150.0, 80.0, 40.0],
            0.68 + 0.42 * worn + 0.09 * wrinkles(x, y),
        )
    }))?;
    let leather = glb.material(json!({
        "name": "leather",
        "normalTexture": { "index": bumps, "scale": 0.6 },
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": tan }, "metallicFactor": 0.0, "roughnessFactor": 0.46,
        },
    }));
    let thread = glb.plain("seams", [0.075, 0.035, 0.018], 0.7);
    let mut seams = Surface::default();
    for seam in 0..4 {
        let turn = Quat::from_rotation_y(seam as f32 * PI / 4.0);
        let line: Vec<Vec3> = (0..=96)
            .map(|i| {
                let (sin, cos) = (i as f32 / 96.0 * TAU).sin_cos();
                turn * Vec3::new(sin, cos, 0.0) * (RADIUS - 0.0012)
            })
            .collect();
        seams.append(Surface::tube(&line, 0.0024, 8));
    }
    for end in [-1.0, 1.0] {
        let mut patch = Surface::lathe(&[(0.04, 0.1694), (0.039, 0.1712), (0.0, 0.1755)], 40);
        patch.transform(Mat4::from_rotation_x((end - 1.0) * FRAC_PI_2));
        seams.append(patch);
    }
    Ok(vec![(leather, Surface::sphere(RADIUS)), (thread, seams)])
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
