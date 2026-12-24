//! What the programs that make the models of this demo share: surfaces, noise
//! and a writer of binary glTF files.

// Each program uses a part of it.
#![allow(dead_code)]

use std::error::Error;
use std::f32::consts::TAU;
use std::io::Cursor;

use image::{ImageFormat, Rgba, RgbaImage};
use quilha_engine::glam::{Vec2, Vec3};
use serde_json::{Value, json};

pub mod rig;
pub mod shapes;
pub mod textures;

#[derive(Default)]
pub struct Surface {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u16>,
}

impl Surface {
    /// Samples `point(s, t)`; the outside is where `ds x dt` points.
    pub fn grid(columns: u16, rows: u16, point: impl Fn(f32, f32) -> (Vec3, Vec2)) -> Self {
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

    pub fn area(&self, triangle: [u16; 3]) -> Vec3 {
        let [a, b, c] = triangle.map(|index| self.positions[usize::from(index)]);
        (b - a).cross(c - a)
    }

    pub fn quad(&mut self, corners: [Vec3; 4], normals: [Vec3; 4]) {
        let base = self.positions.len() as u16;
        self.positions.extend(corners);
        self.normals.extend(normals);
        self.uvs.extend([Vec2::Y, Vec2::ONE, Vec2::X, Vec2::ZERO]);
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    }

    /// One unit wide, centered at the origin.
    pub fn cuboid() -> Self {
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
    pub fn cylinder(sides: u16) -> Self {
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
pub fn noise(x: u32, y: u32) -> f32 {
    let mut hash = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    hash = (hash ^ (hash >> 15)).wrapping_mul(0x2C1B_3C6D);
    hash = (hash ^ (hash >> 12)).wrapping_mul(0x297A_2D39);
    ((hash ^ (hash >> 15)) & 0xFFFF) as f32 / 65535.0
}

pub fn color(rgb: [f32; 3], shade: f32) -> Rgba<u8> {
    let [r, g, b] = rgb.map(|c| (c * shade).round().clamp(0.0, 255.0) as u8);
    Rgba([r, g, b, 255])
}

/// Collects the parts of a binary glTF file.
#[derive(Default)]
pub struct Glb {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    materials: Vec<Value>,
    meshes: Vec<Value>,
    skins: Vec<Value>,
    animations: Vec<Value>,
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

    pub fn texture(&mut self, image: &RgbaImage) -> Result<usize, Box<dyn Error>> {
        let mut png = Cursor::new(Vec::new());
        image.write_to(&mut png, ImageFormat::Png)?;
        let view = self.view(png.get_ref());
        self.images
            .push(json!({ "bufferView": view, "mimeType": "image/png" }));
        Ok(self.images.len() - 1)
    }

    pub fn material(&mut self, material: Value) -> usize {
        self.materials.push(material);
        self.materials.len() - 1
    }

    pub fn plain(&mut self, name: &str, [r, g, b]: [f32; 3], roughness: f32) -> usize {
        self.material(json!({
            "name": name,
            "pbrMetallicRoughness": {
                "baseColorFactor": [r, g, b, 1.0], "metallicFactor": 0.0, "roughnessFactor": roughness,
            },
        }))
    }

    pub fn mesh(&mut self, name: &str, parts: &[(usize, Surface)]) -> usize {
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

    /// `nodes` starts with the root of the scene; `generator` is the program that
    /// made the file.
    pub fn finish(mut self, generator: &str, nodes: Value) -> Result<Vec<u8>, Box<dyn Error>> {
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        let textures: Vec<_> = (0..self.images.len())
            .map(|image| json!({ "source": image, "sampler": 0 }))
            .collect();
        let mut document = json!({
            "asset": { "version": "2.0", "generator": generator },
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
        // glTF does not allow empty lists.
        for (name, list) in [("skins", self.skins), ("animations", self.animations)] {
            if !list.is_empty() {
                document[name] = list.into();
            }
        }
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
