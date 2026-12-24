use std::f32::consts::{PI, TAU};

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
}

/// Triangles wind counterclockwise when seen from outside.
#[derive(Debug, Default)]
pub(crate) struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl MeshData {
    /// Adds a unit square centered on `normal * offset`.
    fn push_quad(&mut self, normal: Vec3, offset: f32) {
        let u = normal.any_orthonormal_vector();
        let v = normal.cross(u);
        let base = self.vertices.len() as u32;
        for (x, y) in [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)] {
            self.vertices.push(Vertex {
                position: normal * offset + u * x + v * y,
                normal,
            });
        }
        self.indices
            .extend([0, 1, 2, 0, 2, 3].map(|index| base + index));
    }

    pub fn plane() -> Self {
        let mut mesh = Self::default();
        mesh.push_quad(Vec3::Y, 0.0);
        mesh
    }

    pub fn cube() -> Self {
        let mut mesh = Self::default();
        for axis in Vec3::AXES {
            mesh.push_quad(axis, 0.5);
            mesh.push_quad(-axis, 0.5);
        }
        mesh
    }

    pub fn sphere(segments: u32, rings: u32) -> Self {
        let mut mesh = Self::default();
        for ring in 0..=rings {
            let (sin_polar, cos_polar) = (PI * ring as f32 / rings as f32).sin_cos();
            for segment in 0..=segments {
                let (sin, cos) = (TAU * segment as f32 / segments as f32).sin_cos();
                let normal = Vec3::new(sin * sin_polar, cos_polar, cos * sin_polar);
                mesh.vertices.push(Vertex {
                    position: normal * 0.5,
                    normal,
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
            }
        }
    }
}
