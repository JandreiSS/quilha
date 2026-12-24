//! Writes `assets/boat.glb`, the model of this demo. Everything is computed
//! here, so the asset has no third-party content:
//!
//! `cargo run -p demo-model --example make_boat`
//!
//! The boat exercises the importer: node hierarchy, a hull half reused with a
//! negative scale, shared meshes, embedded textures, a double-sided sail, an
//! alpha-masked net and an emissive lantern.

use std::error::Error;
use std::f32::consts::{FRAC_PI_2, TAU};
use std::io::Cursor;
use std::path::Path;

use image::{ImageFormat, Rgba, RgbaImage};
use quilha_engine::glam::{Quat, Vec2, Vec3};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn Error>> {
    let mut glb = Glb::default();

    let wood = glb.texture(&planks())?;
    let canvas = glb.texture(&canvas())?;
    let net = glb.texture(&net())?;
    let hull = glb.material(json!({
        "name": "hull", "doubleSided": true,
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": wood }, "metallicFactor": 0.0, "roughnessFactor": 0.45,
        },
    }));
    let deck = glb.material(json!({
        "name": "deck",
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": wood }, "baseColorFactor": [1.0, 0.85, 0.65, 1.0],
            "metallicFactor": 0.0, "roughnessFactor": 0.8,
        },
    }));
    let paint = glb.plain("paint", [0.45, 0.03, 0.03], 0.35);
    let spar = glb.plain("spar", [0.35, 0.2, 0.09], 0.6);
    let stand = glb.plain("stand", [0.12, 0.13, 0.15], 0.9);
    let sail = glb.material(json!({
        "name": "sail", "doubleSided": true,
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": canvas }, "metallicFactor": 0.0, "roughnessFactor": 1.0,
        },
    }));
    let rope = glb.material(json!({
        "name": "net", "doubleSided": true, "alphaMode": "MASK", "alphaCutoff": 0.5,
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": net }, "metallicFactor": 0.0, "roughnessFactor": 1.0,
        },
    }));
    let light = glb.material(json!({
        "name": "lantern", "emissiveFactor": [1.0, 0.55, 0.12],
        "pbrMetallicRoughness": { "baseColorFactor": [0.2, 0.12, 0.03, 1.0], "metallicFactor": 0.0 },
    }));

    // Only the starboard half exists; the other one is its mirror image.
    let half = glb.mesh(
        "hull half",
        &[
            (hull, Surface::grid(48, 16, hull_point)),
            (paint, Surface::grid(16, 2, transom_point)),
            (deck, Surface::grid(48, 4, deck_point)),
        ],
    );
    let keel = glb.mesh("keel", &[(paint, Surface::cuboid())]);
    let block = glb.mesh("block", &[(stand, Surface::cuboid())]);
    let lantern = glb.mesh("lantern", &[(light, Surface::cuboid())]);
    let pole = glb.mesh("pole", &[(spar, Surface::cylinder(24))]);
    let sail = glb.mesh("sail", &[(sail, Surface::grid(16, 16, sail_point))]);
    let net = glb.mesh("net", &[(rope, Surface::grid(8, 8, net_point))]);

    let boom_turn = Quat::from_rotation_x(-FRAC_PI_2);
    let nodes = json!([
        { "name": "dock", "children": [1, 2, 3] },
        { "name": "stand aft", "mesh": block, "translation": [0, 0.35, -0.9], "scale": [0.9, 0.7, 0.16] },
        { "name": "stand fore", "mesh": block, "translation": [0, 0.35, 0.9], "scale": [0.9, 0.7, 0.16] },
        { "name": "boat", "translation": [0, 0.65, 0], "children": [4, 5, 6, 7] },
        { "name": "starboard", "mesh": half, "children": [8] },
        { "name": "port", "mesh": half, "scale": [-1, 1, 1], "children": [9] },
        { "name": "keel", "mesh": keel, "translation": [0, -0.06, -0.15], "scale": [0.09, 0.34, 2.9] },
        { "name": "rig", "translation": [0, 0.6, 0.35], "children": [10, 11, 12, 13] },
        { "name": "net starboard", "mesh": net },
        { "name": "net port", "mesh": net },
        { "name": "mast", "mesh": pole, "scale": [0.09, 3.3, 0.09] },
        // The same pole, lying towards the stern.
        { "name": "boom", "mesh": pole, "translation": [0, 0.65, 0], "rotation": boom_turn.to_array(),
          "scale": [0.07, 1.9, 0.07] },
        { "name": "sail", "mesh": sail, "translation": [0, 0.72, -0.06] },
        { "name": "lantern", "mesh": lantern, "translation": [0, 3.36, 0], "scale": [0.16, 0.2, 0.16] },
    ]);

    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/boat.glb");
    let bytes = glb.finish(nodes)?;
    std::fs::write(&path, &bytes)?;
    println!("{} ({} KB)", path.display(), bytes.len() / 1024);
    Ok(())
}

/// Half beam, sheer and bottom of the hull at `along`, from stern (0) to bow (1).
fn section(along: f32) -> (f32, f32, f32, f32) {
    let u = along * 2.0 - 1.0;
    let half_beam = 0.75 * (1.0 - ((u + 0.15) / 1.15).powi(2)).max(0.0).powf(0.8);
    let sheer = 0.75 + 0.2 * u * u;
    let bottom = if u > 0.0 { 0.5 } else { 0.25 } * u.abs().powi(3);
    (u * 2.0, half_beam, sheer, bottom)
}

/// `around` goes from the gunwale (0) to the center line (1).
fn hull_point(along: f32, around: f32) -> (Vec3, Vec2) {
    let (z, half_beam, sheer, bottom) = section(along);
    let (sin, cos) = (around * FRAC_PI_2).sin_cos();
    let position = Vec3::new(
        half_beam * cos.max(0.0).powf(0.6),
        sheer - (sheer - bottom) * sin,
        z,
    );
    (position, Vec2::new(along * 2.0, around))
}

fn transom_point(around: f32, inwards: f32) -> (Vec3, Vec2) {
    let (edge, _) = hull_point(0.0, around);
    let position = Vec3::new(edge.x * (1.0 - inwards), edge.y, edge.z);
    (position, position.truncate())
}

fn deck_point(along: f32, inwards: f32) -> (Vec3, Vec2) {
    const BELOW_GUNWALE: f32 = 0.08;
    // From bow to stern, so that the outside is up.
    let (z, half_beam, sheer, bottom) = section(1.0 - along);
    let sin = BELOW_GUNWALE / (sheer - bottom);
    // Slightly inside the hull, or its edge would show through the planks.
    let edge = 0.985 * half_beam * (1.0 - sin * sin).sqrt().powf(0.6);
    let position = Vec3::new(edge * (1.0 - inwards), sheer - BELOW_GUNWALE, z);
    (position, Vec2::new(z * 0.5, position.x))
}

/// A triangle along the mast and the boom, filled by the wind.
fn sail_point(back: f32, down: f32) -> (Vec3, Vec2) {
    let back = back * down;
    let belly = 0.35 * (back * std::f32::consts::PI).sin() * (down * std::f32::consts::PI).sin();
    let position = Vec3::new(belly, 2.45 * (1.0 - down), -1.75 * back);
    // Reads correctly from port, the side the demo shows.
    (position, Vec2::new(1.0 - back, down))
}

/// From the gunwale to the mast, narrowing as it goes up.
fn net_point(across: f32, up: f32) -> (Vec3, Vec2) {
    let foot = Vec3::new(0.74, 0.77, 0.35 + (across - 0.5) * 0.7);
    let top = Vec3::new(0.05, 2.9, 0.35 + (across - 0.5) * 0.08);
    (foot.lerp(top, up), Vec2::new(across * 2.0, up * 6.0))
}

#[derive(Default)]
struct Surface {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    indices: Vec<u16>,
}

impl Surface {
    /// Samples `point(s, t)`; the outside is where `ds x dt` points.
    fn grid(columns: u16, rows: u16, point: fn(f32, f32) -> (Vec3, Vec2)) -> Self {
        let mut surface = Self::default();
        for row in 0..=rows {
            for column in 0..=columns {
                let (position, uv) = point(
                    f32::from(column) / f32::from(columns),
                    f32::from(row) / f32::from(rows),
                );
                surface.positions.push(position);
                surface.uvs.push(uv);
            }
        }
        for row in 0..rows {
            for column in 0..columns {
                let a = row * (columns + 1) + column;
                let b = a + columns + 1;
                for triangle in [[a, a + 1, b + 1], [a, b + 1, b]] {
                    // The sail and the bow end in a point.
                    if surface.area(triangle).length() > 1e-7 {
                        surface.indices.extend(triangle);
                    }
                }
            }
        }
        surface.normals = vec![Vec3::ZERO; surface.positions.len()];
        for triangle in surface.indices.as_chunks::<3>().0 {
            let area = surface.area(*triangle);
            for &index in triangle {
                surface.normals[usize::from(index)] += area;
            }
        }
        for normal in &mut surface.normals {
            *normal = normal.normalize_or(Vec3::Y);
        }
        surface
    }

    fn area(&self, triangle: [u16; 3]) -> Vec3 {
        let [a, b, c] = triangle.map(|index| self.positions[usize::from(index)]);
        (b - a).cross(c - a)
    }

    fn quad(&mut self, corners: [Vec3; 4], normals: [Vec3; 4]) {
        let base = self.positions.len() as u16;
        self.positions.extend(corners);
        self.normals.extend(normals);
        self.uvs.extend([Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO]);
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    }

    /// One unit wide, centered at the origin.
    fn cuboid() -> Self {
        let mut surface = Self::default();
        for axis in Vec3::AXES {
            for normal in [axis, -axis] {
                let u = normal.any_orthonormal_vector();
                let v = normal.cross(u);
                let corners = [-u - v, u - v, u + v, v - u].map(|c| (normal + c) * 0.5);
                surface.quad(corners, [normal; 4]);
            }
        }
        surface
    }

    /// One unit wide and tall, standing on the origin.
    fn cylinder(sides: u16) -> Self {
        let mut surface = Self::default();
        let rim = |side: u16| {
            let (sin, cos) = (TAU * f32::from(side) / f32::from(sides)).sin_cos();
            Vec3::new(sin, 0.0, cos)
        };
        for side in 0..sides {
            let (a, b) = (rim(side), rim(side + 1));
            let (a5, b5) = (a * 0.5, b * 0.5);
            surface.quad([a5, b5, b5 + Vec3::Y, a5 + Vec3::Y], [a, b, b, a]);
            for (cap, [first, second]) in [(Vec3::Y, [a5, b5]), (Vec3::ZERO, [b5, a5])] {
                let base = surface.positions.len() as u16;
                surface.positions.extend([cap, cap + first, cap + second]);
                surface.normals.extend([cap * 2.0 - Vec3::Y; 3]);
                surface.uvs.extend([Vec2::ZERO; 3]);
                surface.indices.extend([base, base + 1, base + 2]);
            }
        }
        surface
    }
}

/// A repeatable pseudo-random value from 0 to 1.
fn noise(x: u32, y: u32) -> f32 {
    let mut hash = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    hash = (hash ^ (hash >> 15)).wrapping_mul(0x2C1B_3C6D);
    hash = (hash ^ (hash >> 12)).wrapping_mul(0x297A_2D39);
    ((hash ^ (hash >> 15)) & 0xFFFF) as f32 / 65535.0
}

fn color(rgb: [f32; 3], shade: f32) -> Rgba<u8> {
    let [r, g, b] = rgb.map(|c| (c * shade).round().clamp(0.0, 255.0) as u8);
    Rgba([r, g, b, 255])
}

/// Eight planks along `u`, each with its own tone, grain and end joint.
fn planks() -> RgbaImage {
    const PLANK: u32 = 32;
    RgbaImage::from_fn(256, PLANK * 8, |x, y| {
        let (plank, across) = (y / PLANK, y % PLANK);
        let joint = (x + plank * 97) % 256;
        if across < 2 || joint < 2 {
            return color([38.0, 22.0, 12.0], 1.0);
        }
        let tone = 0.82 + 0.3 * noise(plank, 7);
        let grain = 0.9 + 0.2 * noise(x / 24 + plank * 31, y);
        color([168.0, 108.0, 58.0], tone * grain)
    })
}

/// Off-white cloth with a blue stripe and the letter Q, which makes a mirrored
/// or upside-down sail obvious.
fn canvas() -> RgbaImage {
    const SIDE: u32 = 512;
    RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let uv = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / SIDE as f32;
        let from_center = (uv - Vec2::new(0.57, 0.64)) * Vec2::new(1.75, 2.45);
        let ring = (from_center.length() - 0.27).abs() < 0.05;
        let tail = from_center - Vec2::splat(0.21);
        let tail = (tail.x - tail.y).abs() < 0.06 && (tail.x + tail.y).abs() < 0.2;
        let stripe = (0.88..0.94).contains(&uv.y);
        let seam = y % 64 < 2;
        let weave = 0.97 + 0.03 * noise(x / 2, y / 2);
        if ring || tail || stripe {
            color([22.0, 58.0, 120.0], weave)
        } else {
            color([236.0, 228.0, 208.0], if seam { 0.8 } else { weave })
        }
    })
}

/// Ropes with holes between them.
fn net() -> RgbaImage {
    RgbaImage::from_fn(64, 64, |x, y| {
        if (x + 5) % 32 < 10 || (y + 5) % 32 < 10 {
            Rgba([92, 70, 44, 255])
        } else {
            Rgba([92, 70, 44, 0])
        }
    })
}

/// Collects the parts of a binary glTF file.
#[derive(Default)]
struct Glb {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    materials: Vec<Value>,
    meshes: Vec<Value>,
}

impl Glb {
    fn view(&mut self, bytes: &[u8]) -> usize {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        self.views.push(json!({
            "buffer": 0, "byteOffset": self.data.len(), "byteLength": bytes.len(),
        }));
        self.data.extend(bytes);
        self.views.len() - 1
    }

    fn accessor(&mut self, bytes: &[u8], mut accessor: Value) -> usize {
        accessor["bufferView"] = self.view(bytes).into();
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    fn texture(&mut self, image: &RgbaImage) -> Result<usize, Box<dyn Error>> {
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, ImageFormat::Png)?;
        let view = self.view(png.get_ref());
        self.images
            .push(json!({ "bufferView": view, "mimeType": "image/png" }));
        Ok(self.images.len() - 1)
    }

    fn material(&mut self, material: Value) -> usize {
        self.materials.push(material);
        self.materials.len() - 1
    }

    fn plain(&mut self, name: &str, [r, g, b]: [f32; 3], roughness: f32) -> usize {
        self.material(json!({
            "name": name,
            "pbrMetallicRoughness": {
                "baseColorFactor": [r, g, b, 1.0], "metallicFactor": 0.0, "roughnessFactor": roughness,
            },
        }))
    }

    fn mesh(&mut self, name: &str, parts: &[(usize, Surface)]) -> usize {
        let mut primitives = Vec::new();
        for (material, surface) in parts {
            let count = surface.positions.len();
            let min = surface.positions.iter().copied().reduce(Vec3::min);
            let max = surface.positions.iter().copied().reduce(Vec3::max);
            let bounds = [min, max].map(|corner| corner.unwrap_or_default().to_array());
            let position = self.accessor(
                &floats(surface.positions.iter().flat_map(|v| v.to_array())),
                json!({ "componentType": 5126, "type": "VEC3", "count": count,
                        "min": bounds[0], "max": bounds[1] }),
            );
            let normal = self.accessor(
                &floats(surface.normals.iter().flat_map(|v| v.to_array())),
                json!({ "componentType": 5126, "type": "VEC3", "count": count }),
            );
            let uv = self.accessor(
                &floats(surface.uvs.iter().flat_map(|v| v.to_array())),
                json!({ "componentType": 5126, "type": "VEC2", "count": count }),
            );
            let indices: Vec<u8> = surface
                .indices
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect();
            let indices = self.accessor(
                &indices,
                json!({ "componentType": 5123, "type": "SCALAR", "count": surface.indices.len() }),
            );
            primitives.push(json!({
                "attributes": { "POSITION": position, "NORMAL": normal, "TEXCOORD_0": uv },
                "indices": indices, "material": material,
            }));
        }
        self.meshes
            .push(json!({ "name": name, "primitives": primitives }));
        self.meshes.len() - 1
    }

    /// `nodes` starts with the root of the scene.
    fn finish(mut self, nodes: Value) -> Result<Vec<u8>, Box<dyn Error>> {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        let textures: Vec<_> = (0..self.images.len())
            .map(|image| json!({ "source": image, "sampler": 0 }))
            .collect();
        let document = json!({
            "asset": { "version": "2.0", "generator": "Quilha make_boat" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": nodes,
            "meshes": self.meshes,
            "materials": self.materials,
            "textures": textures,
            "samplers": [{ "magFilter": 9729, "minFilter": 9987 }],
            "images": self.images,
            "accessors": self.accessors,
            "bufferViews": self.views,
            "buffers": [{ "byteLength": self.data.len() }],
        });
        let mut text = serde_json::to_vec(&document)?;
        text.resize(text.len().next_multiple_of(4), b' ');

        let total = 12 + 8 + text.len() + 8 + self.data.len();
        let mut file = Vec::with_capacity(total);
        file.extend(b"glTF");
        file.extend(2_u32.to_le_bytes());
        file.extend(u32::try_from(total)?.to_le_bytes());
        for (kind, chunk) in [(b"JSON", &text), (b"BIN\0", &self.data)] {
            file.extend(u32::try_from(chunk.len())?.to_le_bytes());
            file.extend(kind);
            file.extend(chunk);
        }
        Ok(file)
    }
}

fn floats(values: impl Iterator<Item = f32>) -> Vec<u8> {
    values.flat_map(f32::to_le_bytes).collect()
}
