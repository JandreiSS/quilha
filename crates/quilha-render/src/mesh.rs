use std::f32::consts::{PI, TAU};

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3};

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

/// The joints that a vertex of a skinned mesh follows, by their index in
/// [`Pose::joints`](crate::Pose::joints), and how much it follows each. Only the
/// proportion between the weights matters; those of 0 are left out.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VertexJoints {
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

/// Matches an element of `influences` in `common.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, Pod, Zeroable)]
pub(crate) struct Influence {
    joints: [u16; 4],
    weights: [u16; 4],
}

impl Influence {
    /// The sum of the weights. Being a power of 2, dividing by it is exact.
    const WHOLE: u16 = 1 << 15;

    /// `None` if the weights make no sense.
    fn new(vertex: &VertexJoints) -> Option<Self> {
        let sum: f32 = vertex.weights.iter().sum();
        let is_valid = vertex.weights.iter().all(|&weight| weight >= 0.0);
        if !is_valid || sum <= 0.0 || !sum.is_finite() {
            return None;
        }
        let mut weights = vertex
            .weights
            .map(|weight| (weight / sum * f32::from(Self::WHOLE)).round() as u16);
        // The heaviest takes what rounding left.
        let heaviest = (0..4).max_by_key(|&index| weights[index]).unwrap_or(0);
        weights[heaviest] = 0;
        weights[heaviest] = Self::WHOLE - weights.iter().sum::<u16>();
        Some(Self {
            // The shader reads the joints without weight too, so they must exist.
            joints: std::array::from_fn(|index| match weights[index] {
                0 => vertex.joints[heaviest],
                _ => vertex.joints[index],
            }),
            weights,
        })
    }

    /// Those of a whole mesh.
    pub fn of(data: &MeshData, joints: &[VertexJoints]) -> Result<Vec<Self>, RenderError> {
        if joints.len() != data.vertices.len() {
            return Err(RenderError::InvalidMesh(format!(
                "it has {} vertices and joints for {}. Give one VertexJoints per vertex",
                data.vertices.len(),
                joints.len()
            )));
        }
        let influences = joints.iter().enumerate().map(|(index, vertex)| {
            Self::new(vertex).ok_or_else(|| {
                RenderError::InvalidMesh(format!(
                    "vertex {index} has the weights {:?}. Use finite ones from 0 up, not all 0",
                    vertex.weights
                ))
            })
        });
        influences.collect()
    }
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

    /// See [`Mesh::texture_side`].
    fn texture_side(&self) -> f32 {
        let (mut area, mut covered) = (0.0_f64, 0.0_f64);
        for triangle in self.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| self.vertices[index as usize]);
            let face = (b.position - a.position).cross(c.position - a.position);
            area += f64::from(face.length());
            covered += f64::from((b.uv - a.uv).perp_dot(c.uv - a.uv).abs());
        }
        let side = (area / covered).sqrt() as f32;
        if side.is_normal() { side } else { 0.0 }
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
    pub vertex_count: u32,
    pub index_count: u32,
    pub bounds: Aabb,
    /// Meters, before its transform, that a whole texture covers on average. 0 if
    /// the texture coordinates cover nothing.
    pub texture_side: f32,
    /// `None` if it never bends.
    pub skin: Option<Skin>,
}

pub(crate) struct Skin {
    /// Where its influences start, among those of all the meshes.
    pub first: usize,
    /// For each joint, the box around the vertices that follow it.
    bounds: Vec<Aabb>,
}

impl Skin {
    pub fn new(first: usize, data: &MeshData, influences: &[Influence]) -> Self {
        let mut bounds = Vec::new();
        for (vertex, influence) in data.vertices.iter().zip(influences) {
            let point = Aabb::around([vertex.position]);
            for joint in influence.joints.map(usize::from) {
                if joint >= bounds.len() {
                    bounds.resize(joint + 1, Aabb::EMPTY);
                }
                bounds[joint] = bounds[joint].join(&point);
            }
        }
        Self { first, bounds }
    }

    /// How many joints a pose must have.
    pub fn joint_count(&self) -> usize {
        self.bounds.len()
    }

    /// A box around the mesh in this pose. Each vertex ends between the places
    /// where its joints would put it, so it is inside of the boxes of them all.
    pub fn posed_bounds(&self, joints: &[Mat4]) -> Aabb {
        self.bounds
            .iter()
            .zip(joints)
            .filter(|(bounds, _)| **bounds != Aabb::EMPTY)
            .fold(Aabb::EMPTY, |all, (bounds, joint)| {
                all.join(&bounds.transformed(joint))
            })
    }
}

impl Mesh {
    /// Uploads valid data.
    pub fn new(gpu: &Gpu, label: &str, data: &MeshData) -> Self {
        // Not `create_buffer_init`, which panics when memory runs out.
        let buffer = |contents: &[u8], usage| {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: contents.len() as u64,
                // Rays need all the meshes in one place, so they are copied there.
                usage: usage | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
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
            vertex_count: data.vertices.len() as u32,
            index_count: data.indices.len() as u32,
            bounds: Aabb::around(data.vertices.iter().map(|vertex| vertex.position)),
            texture_side: data.texture_side(),
            skin: None,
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

    #[test]
    fn weights_add_up_to_one_and_leave_out_unused_joints() {
        let influence = |joints, weights| Influence::new(&VertexJoints { joints, weights });
        let third = influence([1, 2, 3, 9], [0.7, 0.7, 0.7, 0.0]).unwrap();
        assert_eq!(third.weights.iter().sum::<u16>(), Influence::WHOLE);
        assert!(third.weights[..3].iter().all(|w| w.abs_diff(10923) <= 1));
        assert!(third.joints.starts_with(&[1, 2, 3]) && third.joints[3] != 9);
        let single = influence([7, 0, 0, 0], [1e-20, 0.0, 0.0, 0.0]).unwrap();
        assert_eq!(single.weights, [Influence::WHOLE, 0, 0, 0]);
        for weights in [
            [0.0; 4],
            [1.0, -0.1, 0.0, 0.0],
            [f32::NAN, 1.0, 0.0, 0.0],
            [f32::INFINITY, 0.0, 0.0, 0.0],
            [f32::MAX; 4],
        ] {
            assert_eq!(influence([0; 4], weights), None, "{weights:?}");
        }
    }

    #[test]
    fn bounds_follow_the_joints() {
        let data = MeshData::plane();
        let joints = data.vertices.iter().map(|vertex| VertexJoints {
            joints: [if vertex.position.x < 0.0 { 0 } else { 2 }; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        });
        let influences = Influence::of(&data, &joints.collect::<Vec<_>>()).unwrap();
        let skin = Skin::new(0, &data, &influences);
        assert_eq!(skin.joint_count(), 3);
        // No vertex follows the one in the middle.
        let pose = [Vec3::ZERO, Vec3::splat(1e6), Vec3::Y * 2.0].map(Mat4::from_translation);
        let expected = Aabb {
            min: Vec3::new(-0.5, 0.0, -0.5),
            max: Vec3::new(0.5, 2.0, 0.5),
        };
        assert_eq!(skin.posed_bounds(&pose), expected);
    }
}
