use std::f32::consts::{PI, TAU};

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};

use crate::bounds::Aabb;
use crate::{Gpu, RenderError};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, Pod, Zeroable)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
    /// Texture coordinates. (0, 0) is the top left of the image, as in glTF.
    pub uv: Vec2,
}

/// Triangles wind counterclockwise when seen from outside.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl MeshData {
    pub(crate) fn validate(&self, max_buffer_size: u64) -> Result<(), RenderError> {
        let invalid = |message| Err(RenderError::InvalidMesh(message));
        let vertex_count = self.vertices.len();
        if vertex_count == 0 || self.indices.is_empty() {
            return invalid("it has no triangles. Skip empty meshes".into());
        }
        if !self.indices.len().is_multiple_of(3) {
            return invalid(format!(
                "it has {} indices, which is not a whole number of triangles. Use 3 per triangle",
                self.indices.len()
            ));
        }
        for (name, bytes) in [
            ("vertices", size_of_val(self.vertices.as_slice()) as u64),
            ("indices", size_of_val(self.indices.as_slice()) as u64),
        ] {
            if bytes > max_buffer_size {
                return invalid(format!(
                    "its {name} take {bytes} bytes and the limit is {max_buffer_size}. Split it \
                     into smaller meshes"
                ));
            }
        }
        if let Some(index) = self.indices.iter().find(|&&i| i as usize >= vertex_count) {
            return invalid(format!(
                "index {index} does not exist: it has {vertex_count} vertices, counted from 0. \
                 Export the mesh again or fix its indices"
            ));
        }
        Ok(())
    }

    /// Adds a unit square centered on `normal * offset`. Textures appear
    /// upright on the sides and with their top towards `-Z` on the floor.
    fn push_quad(&mut self, normal: Vec3, offset: f32) {
        let u = Vec3::Y.cross(normal).normalize_or(Vec3::X);
        let v = normal.cross(u);
        let base = self.vertices.len() as u32;
        for (x, y) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            self.vertices.push(Vertex {
                position: normal * offset + u * x + v * y,
                normal,
                uv: Vec2::new(x + 0.5, 0.5 - y),
            });
        }
        self.indices
            .extend([0, 1, 2, 0, 2, 3].map(|index| base + index));
    }

    pub(crate) fn plane() -> Self {
        let mut mesh = Self::default();
        mesh.push_quad(Vec3::Y, 0.0);
        mesh
    }

    pub(crate) fn cube() -> Self {
        let mut mesh = Self::default();
        for axis in Vec3::AXES {
            mesh.push_quad(axis, 0.5);
            mesh.push_quad(-axis, 0.5);
        }
        mesh
    }

    pub(crate) fn sphere(segments: u32, rings: u32) -> Self {
        let mut mesh = Self::default();
        for ring in 0..=rings {
            let (sin_polar, cos_polar) = (PI * ring as f32 / rings as f32).sin_cos();
            for segment in 0..=segments {
                let (sin, cos) = (TAU * segment as f32 / segments as f32).sin_cos();
                let normal = Vec3::new(sin * sin_polar, cos_polar, cos * sin_polar);
                mesh.vertices.push(Vertex {
                    position: normal * 0.5,
                    normal,
                    uv: Vec2::new(segment as f32 / segments as f32, ring as f32 / rings as f32),
                });
            }
        }
        let stride = segments + 1;
        for ring in 0..rings {
            for segment in 0..segments {
                let a = ring * stride + segment;
                let b = a + stride;
                if ring > 0 {
                    mesh.indices.extend([a, b, a + 1]);
                }
                if ring + 1 < rings {
                    mesh.indices.extend([a + 1, b, b + 1]);
                }
            }
        }
        mesh
    }
}

/// A mesh stored in the GPU.
pub(crate) struct Mesh {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub index_count: u32,
    pub bounds: Aabb,
}

impl Mesh {
    /// Uploads valid data.
    pub fn new(gpu: &Gpu, label: &str, data: &MeshData) -> Self {
        // Not `create_buffer_init`, which panics when memory runs out.
        let buffer = |contents: &[u8], usage| {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: contents.len() as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue.write_buffer(&buffer, 0, contents);
            buffer
        };
        Self {
            vertices: buffer(
                bytemuck::cast_slice(&data.vertices),
                wgpu::BufferUsages::VERTEX,
            ),
            indices: buffer(
                bytemuck::cast_slice(&data.indices),
                wgpu::BufferUsages::INDEX,
            ),
            index_count: data.indices.len() as u32,
            bounds: Aabb::around(data.vertices.iter().map(|vertex| vertex.position)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangles_face_outwards() {
        for (name, mesh) in [
            ("plane", MeshData::plane()),
            ("cube", MeshData::cube()),
            ("sphere", MeshData::sphere(16, 8)),
        ] {
            for triangle in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[triangle[i] as usize]);
                let face = (b.position - a.position).cross(c.position - a.position);
                assert!(face.length() > 1e-6, "{name}: degenerate triangle");
                assert!(face.dot(a.normal) > 0.0, "{name}: inverted triangle");
                // `v` grows down, so textures must turn the other way.
                let turn = (b.uv - a.uv).perp_dot(c.uv - a.uv);
                assert!(turn < 0.0, "{name}: mirrored texture");
            }
        }
    }

    #[test]
    fn broken_meshes_are_refused() {
        let valid = MeshData::plane();
        assert!(valid.validate(1024).is_ok());
        let refused = |change: fn(&mut MeshData), max, expected: &str| {
            let mut mesh = valid.clone();
            change(&mut mesh);
            let message = mesh.validate(max).unwrap_err().to_string();
            assert!(message.contains(expected), "{message}");
        };
        refused(|mesh| mesh.vertices.clear(), 1024, "no triangles");
        refused(|mesh| mesh.indices.clear(), 1024, "no triangles");
        refused(|mesh| mesh.indices.truncate(4), 1024, "4 indices");
        refused(|mesh| mesh.indices[2] = 4, 1024, "index 4");
        refused(|_| (), 127, "128 bytes");
    }
}
