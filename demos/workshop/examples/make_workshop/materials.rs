//! What things are made of, and how to put boards together.

use std::error::Error;

use image::{Rgba, RgbaImage};
use quilha_engine::glam::{Mat4, Vec2, Vec3};
use serde_json::json;

use super::glb::textures::{relief, tiled_noise, wood_grain};
use super::glb::{Glb, Surface, color, noise};

type Material = Result<usize, Box<dyn Error>>;

/// Noise of several sizes at once, from 0 to 1.
fn clouds(at: (u32, u32), size: (u32, u32), cells: u32, octaves: u32, salt: u32) -> f32 {
    let (mut sum, mut total) = (0.0, 0.0);
    for octave in 0..octaves {
        let weight = 0.5_f32.powi(octave as i32);
        let cells = cells << octave;
        sum += weight * tiled_noise(at, size, (cells, cells), salt + octave * 7);
        total += weight;
    }
    sum / total
}

pub fn ease(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn textured(
    glb: &mut Glb,
    name: &str,
    colors: &RgbaImage,
    bumps: &RgbaImage,
    bump: f32,
    roughness: &RgbaImage,
) -> Material {
    let colors = glb.texture(colors)?;
    let bumps = glb.texture(bumps)?;
    let roughness = glb.texture(roughness)?;
    Ok(glb.material(json!({
        "name": name,
        "normalTexture": { "index": bumps, "scale": bump },
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": colors },
            "metallicRoughnessTexture": { "index": roughness }, "metallicFactor": 0.0,
        },
    })))
}

/// glTF keeps the roughness in green and the metalness in blue.
fn rough(roughness: f32) -> Rgba<u8> {
    Rgba([255, (roughness * 255.0).round() as u8, 0, 255])
}

pub fn metal(glb: &mut Glb, name: &str, [r, g, b]: [f32; 3], roughness: f32) -> usize {
    glb.material(json!({
        "name": name,
        "pbrMetallicRoughness": {
            "baseColorFactor": [r, g, b, 1.0], "metallicFactor": 1.0, "roughnessFactor": roughness,
        },
    }))
}

/// Meters covered by the texture of the floor: the distance between its cuts.
pub const SLAB: f32 = 2.5;

/// An old floor of concrete, polished by feet and stained by oil.
pub fn concrete(glb: &mut Glb) -> Material {
    const SIZE: (u32, u32) = (1024, 1024);
    // From the cut at the edges of the slab, in pixels.
    let edge = |x: u32, y: u32| x.min(SIZE.0 - 1 - x).min(y.min(SIZE.1 - 1 - y)) as f32;
    let stain = |x, y| {
        let wide = clouds((x, y), SIZE, 3, 4, 101);
        ease(0.57, 0.72, wide)
    };
    let colors = RgbaImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let tone = 0.74 + 0.42 * clouds((x, y), SIZE, 4, 6, 83);
        let speckle = 0.17 * (tiled_noise((x, y), SIZE, (512, 512), 97) - 0.5);
        let cut = 0.3 + 0.7 * ease(0.5, 2.5, edge(x, y));
        let dust = 1.0 - 0.18 * (1.0 - ease(2.0, 40.0, edge(x, y)));
        color(
            [146.0, 144.0, 139.0],
            (tone + speckle) * (1.0 - 0.34 * stain(x, y)) * cut * dust,
        )
    });
    let bumps = relief(SIZE, 1.0, |x, y| {
        1.6 * clouds((x, y), SIZE, 24, 3, 111) + 2.2 * ease(0.0, 3.0, edge(x, y))
    });
    let roughness = RgbaImage::from_fn(SIZE.0 / 2, SIZE.1 / 2, |x, y| {
        let (x, y) = (x * 2, y * 2);
        let wear = clouds((x, y), SIZE, 5, 5, 127);
        rough(0.34 + 0.42 * wear - 0.12 * stain(x, y))
    });
    textured(glb, "worn concrete", &colors, &bumps, 0.5, &roughness)
}

/// Meters covered by the texture of the bricks: 8 bricks by 24 rows.
pub const BRICKS: Vec2 = Vec2::new(1.936, 1.848);
const BRICK_PIXELS: (u32, u32) = (1024, 1024);

/// Which brick a pixel is on, and its distance in millimeters from the mortar.
fn brick_at(x: u32, y: u32) -> (u32, f32) {
    let to_mm = BRICKS * 1000.0 / Vec2::new(BRICK_PIXELS.0 as f32, BRICK_PIXELS.1 as f32);
    let (u, v) = ((x as f32 + 0.5) * to_mm.x, (y as f32 + 0.5) * to_mm.y);
    let row = (v / 77.0) as u32;
    let u = u + if row % 2 == 1 { 121.0 } else { 0.0 };
    let column = (u / 242.0) as u32 % 8;
    let across = |at: f32, size: f32| {
        let at = at.rem_euclid(size);
        at.min(size - at) - 5.5
    };
    let uneven = 3.0 * (tiled_noise((x, y), BRICK_PIXELS, (90, 90), 141) - 0.5);
    let edge = across(u, 242.0).min(across(v, 77.0)) + uneven;
    (row * 8 + column, edge)
}

/// In pixels, which are 1.9 mm wide.
fn brick_height(x: u32, y: u32) -> f32 {
    let (brick, edge) = brick_at(x, y);
    let face = ease(-1.0, 5.0, edge);
    face * (2.6 + 0.8 * noise(brick, 5)) + 0.9 * clouds((x, y), BRICK_PIXELS, 48, 3, 151)
}

pub fn bricks(glb: &mut Glb) -> Material {
    let (width, height) = BRICK_PIXELS;
    let colors = RgbaImage::from_fn(width, height, |x, y| {
        let (brick, edge) = brick_at(x, y);
        let mottle = 0.72 + 0.5 * clouds((x, y), BRICK_PIXELS, 24, 4, 161);
        let burnt = noise(brick, 3);
        let clay = Vec3::new(146.0, 92.0, 72.0).lerp(Vec3::new(112.0, 76.0, 66.0), burnt)
            * (0.86 + 0.26 * noise(brick, 4));
        let mortar = Vec3::new(152.0, 143.0, 128.0);
        let rgb = mortar.lerp(clay, ease(-0.5, 2.0, edge));
        color(rgb.to_array(), mottle)
    });
    let bumps = relief(BRICK_PIXELS, 0.9, brick_height);
    let roughness = RgbaImage::from_fn(256, 256, |x, y| {
        rough(0.8 + 0.18 * clouds((x, y), (256, 256), 32, 2, 171))
    });
    textured(glb, "bricks", &colors, &bumps, 0.8, &roughness)
}

/// The same bricks under coats of paint. `rgbs` gives a material for each color.
pub fn painted_bricks<const N: usize>(
    glb: &mut Glb,
    paints: [(&str, [f32; 3], f32); N],
) -> Result<[usize; N], Box<dyn Error>> {
    let bumps = glb.texture(&relief(BRICK_PIXELS, 0.75, brick_height))?;
    let dirt = glb.texture(&RgbaImage::from_fn(512, 512, |x, y| {
        let (_, edge) = brick_at(x * 2, y * 2);
        let joint = 0.86 + 0.14 * ease(-3.0, 2.0, edge);
        let cloud = 0.9 + 0.2 * clouds((x, y), (512, 512), 3, 5, 181);
        color([238.0, 238.0, 238.0], joint * cloud)
    }))?;
    Ok(paints.map(|(name, [r, g, b], roughness)| {
        glb.material(json!({
            "name": name,
            "normalTexture": { "index": bumps, "scale": 0.7 },
            "pbrMetallicRoughness": {
                "baseColorTexture": { "index": dirt }, "baseColorFactor": [r, g, b, 1.0],
                "metallicFactor": 0.0, "roughnessFactor": roughness,
            },
        }))
    }))
}

/// How a kind of wood looks. `worn` darkens it in places and makes it rough.
pub struct Wood {
    pub name: &'static str,
    pub rgb: [f32; 3],
    /// How much darker its lines are.
    pub contrast: f32,
    pub roughness: f32,
    pub worn: f32,
    pub salt: u32,
}

/// Sawn wood, with the grain along `u`. A texture covers [`GRAIN`] meters.
pub fn wood(glb: &mut Glb, wood: &Wood) -> Material {
    const SIZE: (u32, u32) = (512, 512);
    let Wood {
        name,
        rgb,
        contrast,
        roughness,
        worn,
        salt,
    } = *wood;
    let dirt = |x, y| worn * ease(0.45, 0.75, clouds((x, y), SIZE, 4, 4, salt + 40));
    let colors = RgbaImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let grain = wood_grain((x, y), SIZE, salt);
        color(
            rgb,
            (1.0 - 0.5 * contrast + contrast * grain) * (1.0 - 0.45 * dirt(x, y)),
        )
    });
    let bumps = relief(SIZE, 1.0, |x, y| 1.3 * wood_grain((x, y), SIZE, salt));
    let gloss = RgbaImage::from_fn(256, 256, |x, y| {
        let grain = wood_grain((x * 2, y * 2), SIZE, salt);
        let used = dirt(x * 2, y * 2);
        rough((roughness + 0.12 * (0.5 - grain) + 0.15 * used).clamp(0.05, 1.0))
    });
    textured(glb, name, &colors, &bumps, 0.5, &gloss)
}

/// Meters covered by the textures of [`wood`].
pub const GRAIN: f32 = 0.8;

/// Collects boards, each cut from another part of the texture.
#[derive(Default)]
pub struct Boards {
    pub surface: Surface,
    count: u32,
}

impl Boards {
    pub fn add(&mut self, center: Vec3, size: Vec3) {
        self.turned(Mat4::from_translation(center), size);
    }

    pub fn turned(&mut self, place: Mat4, size: Vec3) {
        let radius = 0.003_f32.min(size.min_element() * 0.3);
        self.shaped(place, size, radius);
    }

    pub fn shaped(&mut self, place: Mat4, size: Vec3, radius: f32) {
        let mut board = Surface::rounded(size, radius, 2, GRAIN);
        let shift = Vec2::new(noise(self.count, 201), noise(self.count, 202));
        for uv in &mut board.uvs {
            *uv += shift;
        }
        board.transform(place);
        self.surface.append(board);
        self.count += 1;
    }
}

/// Puts the textures of a surface with flat sides on a grid of `tile` meters
/// that is the same for all of them, so that they continue each other.
pub fn world_uv(surface: &mut Surface, tile: Vec2) {
    let places = surface.positions.iter().zip(&surface.normals);
    for (uv, (at, normal)) in surface.uvs.iter_mut().zip(places) {
        let side = normal.abs();
        *uv = if side.y > side.x.max(side.z) {
            Vec2::new(at.x, at.z * normal.y.signum())
        } else if side.x > side.z {
            Vec2::new(-at.z * normal.x.signum(), -at.y)
        } else {
            Vec2::new(at.x * normal.z.signum(), -at.y)
        } / tile;
    }
}
