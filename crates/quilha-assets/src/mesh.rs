//! One glTF primitive into an indexed triangle list.

use std::collections::HashMap;
use std::rc::Rc;

use glam::{DVec3, Vec2, Vec3};
use gltf::json::Index;
use gltf::json::accessor::{Accessor, ComponentType, Type};
use gltf::json::mesh::{Mode, Semantic};
use gltf::json::validation::Checked;

use crate::accessor::{Buffers, unsigned};
use crate::error::{Fail, malformed, unsupported};
use crate::{Influence, Primitive};

pub(crate) const MAX_VERTICES: usize = 1 << 24;
pub(crate) const MAX_INDICES: usize = 1 << 26;

/// Reads primitives and limits how much they take in total.
pub(crate) struct Loader {
    /// How many more vertices and indices the model may have. Without a total,
    /// many primitives sharing one large accessor would exhaust memory.
    vertices: usize,
    indices: usize,
    /// How many more vertex attributes may be read.
    attributes: usize,
    // Exporters often split a mesh by material and share the vertices, so each
    // accessor is read once.
    positions: HashMap<usize, Rc<[Vec3]>>,
    normals: HashMap<usize, Rc<[Vec3]>>,
    uvs: HashMap<usize, Rc<[Vec2]>>,
    /// By the accessors of the joints and of the weights.
    influences: HashMap<(usize, usize), Rc<[Influence]>>,
}

impl Default for Loader {
    fn default() -> Self {
        Self {
            vertices: MAX_VERTICES,
            indices: MAX_INDICES,
            attributes: 1 << 25,
            positions: HashMap::new(),
            normals: HashMap::new(),
            uvs: HashMap::new(),
            influences: HashMap::new(),
        }
    }
}

fn take(left: &mut usize, amount: usize) -> Result<(), Fail> {
    *left = left.checked_sub(amount).ok_or_else(|| {
        unsupported("the model has too many vertices or indices; simplify or split it")
    })?;
    Ok(())
}

fn floats<const N: usize>(bytes: &[u8]) -> impl Iterator<Item = [f32; N]> {
    bytes.chunks_exact(4 * N).map(|element| {
        std::array::from_fn(|i| {
            let mut word = [0; 4];
            word.copy_from_slice(&element[4 * i..][..4]);
            f32::from_le_bytes(word)
        })
    })
}

pub(crate) const F32_ONLY: [ComponentType; 1] = [ComponentType::F32];
const FRACTIONS: [ComponentType; 3] = [ComponentType::F32, ComponentType::U8, ComponentType::U16];

fn pick<T: Copy>(vertices: &[u32], values: &[T]) -> Vec<T> {
    vertices.iter().map(|&i| values[i as usize]).collect()
}

impl Loader {
    /// `skinned` is whether to read what bends the mesh.
    pub(crate) fn build(
        &mut self,
        buffers: &mut Buffers,
        primitive: &gltf::json::mesh::Primitive,
        skinned: bool,
    ) -> Result<Primitive, Fail> {
        let Checked::Valid(mode) = primitive.mode else {
            return Err(malformed("a primitive has an unknown mode"));
        };
        if !matches!(
            mode,
            Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan
        ) {
            return Err(unsupported(format!(
                "a mesh has {mode:?} geometry; only triangles can be drawn, so remove loose \
                 points and edges before exporting"
            )));
        }
        let attribute = |semantic| primitive.attributes.get(&Checked::Valid(semantic)).copied();

        let index = attribute(Semantic::Positions)
            .ok_or_else(|| malformed("a primitive has no POSITION attribute"))?;
        let positions = self.positions(buffers, index)?;
        let count = positions.len();
        let same_count = |len: usize, what: &str| {
            if len == count {
                Ok(())
            } else {
                Err(malformed(format!(
                    "{what} has {len} elements but POSITION has {count}"
                )))
            }
        };
        let normals = attribute(Semantic::Normals)
            .map(|index| self.normals(buffers, index))
            .transpose()?;
        if let Some(normals) = &normals {
            same_count(normals.len(), "NORMAL")?;
        }
        let uvs = attribute(Semantic::TexCoords(0))
            .map(|index| self.uvs(buffers, index))
            .transpose()?;
        if let Some(uvs) = &uvs {
            same_count(uvs.len(), "TEXCOORD_0")?;
        }
        let joints = attribute(Semantic::Joints(0)).filter(|_| skinned);
        let influences = joints
            .map(|joints| {
                let weights = attribute(Semantic::Weights(0))
                    .ok_or_else(|| malformed("a primitive has JOINTS_0 but no WEIGHTS_0"))?;
                self.influences(buffers, joints, weights)
            })
            .transpose()?;
        if let Some(influences) = &influences {
            same_count(influences.len(), "JOINTS_0")?;
        }

        let source: Vec<u32> = match primitive.indices {
            Some(index) => {
                let allowed = [ComponentType::U8, ComponentType::U16, ComponentType::U32];
                let data = buffers.read(index, "indices", Type::Scalar, &allowed, self.indices)?;
                data.bytes
                    .chunks_exact(data.component.size())
                    .map(unsigned)
                    .collect()
            }
            None => (0..count as u32).collect(),
        };
        if source.iter().any(|&i| i as usize >= count) {
            return Err(malformed("a vertex index is out of range"));
        }
        let mut indices = triangles(mode, source, self.indices)?;
        take(&mut self.indices, indices.len())?;

        let pick_uvs = |vertices: &[u32]| match &uvs {
            Some(uvs) => pick(vertices, uvs),
            None => vec![Vec2::ZERO; vertices.len()],
        };
        let pick_influences = |vertices: &[u32]| match &influences {
            Some(influences) => pick(vertices, influences),
            None => Vec::new(),
        };
        if let Some(normals) = normals {
            // Only the vertices in use, in their original order.
            let mut used = indices.clone();
            used.sort_unstable();
            used.dedup();
            take(&mut self.vertices, used.len())?;
            if used.len() < count {
                for index in &mut indices {
                    // Always found: `used` has every index.
                    *index = used.binary_search(index).unwrap_or_default() as u32;
                }
            }
            return Ok(Primitive {
                positions: pick(&used, &positions),
                normals: pick(&used, &normals),
                uvs: pick_uvs(&used),
                influences: pick_influences(&used),
                indices,
            });
        }

        // Flat normals: every triangle needs vertices of its own.
        take(&mut self.vertices, indices.len())?;
        let normals = indices
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|triangle| {
                let [a, b, c] = triangle.map(|i| positions[i as usize].as_dvec3());
                [unit((b - a).cross(c - a)); 3]
            })
            .collect();
        Ok(Primitive {
            positions: pick(&indices, &positions),
            normals,
            uvs: pick_uvs(&indices),
            influences: pick_influences(&indices),
            indices: (0..indices.len() as u32).collect(),
        })
    }

    fn positions(
        &mut self,
        buffers: &mut Buffers,
        index: Index<Accessor>,
    ) -> Result<Rc<[Vec3]>, Fail> {
        if let Some(found) = self.positions.get(&index.value()) {
            return Ok(Rc::clone(found));
        }
        let data = buffers.read(index, "POSITION", Type::Vec3, &F32_ONLY, self.attributes)?;
        let positions: Rc<[Vec3]> = floats::<3>(&data.bytes).map(Vec3::from).collect();
        if !positions.iter().all(|p| p.is_finite()) {
            return Err(malformed("a vertex position is infinite or not a number"));
        }
        take(&mut self.attributes, positions.len())?;
        self.positions.insert(index.value(), Rc::clone(&positions));
        Ok(positions)
    }

    fn normals(
        &mut self,
        buffers: &mut Buffers,
        index: Index<Accessor>,
    ) -> Result<Rc<[Vec3]>, Fail> {
        if let Some(found) = self.normals.get(&index.value()) {
            return Ok(Rc::clone(found));
        }
        let data = buffers.read(index, "NORMAL", Type::Vec3, &F32_ONLY, self.attributes)?;
        let normals: Rc<[Vec3]> = floats::<3>(&data.bytes)
            .map(|n| unit(Vec3::from(n).as_dvec3()))
            .collect();
        take(&mut self.attributes, normals.len())?;
        self.normals.insert(index.value(), Rc::clone(&normals));
        Ok(normals)
    }

    fn uvs(&mut self, buffers: &mut Buffers, index: Index<Accessor>) -> Result<Rc<[Vec2]>, Fail> {
        if let Some(found) = self.uvs.get(&index.value()) {
            return Ok(Rc::clone(found));
        }
        let what = "TEXCOORD_0";
        let uvs = buffers.floats::<2>(index, what, Type::Vec2, &FRACTIONS, self.attributes)?;
        let uvs: Rc<[Vec2]> = uvs.into_iter().map(Vec2::from).collect();
        take(&mut self.attributes, uvs.len())?;
        self.uvs.insert(index.value(), Rc::clone(&uvs));
        Ok(uvs)
    }

    fn influences(
        &mut self,
        buffers: &mut Buffers,
        joints: Index<Accessor>,
        weights: Index<Accessor>,
    ) -> Result<Rc<[Influence]>, Fail> {
        let key = (joints.value(), weights.value());
        if let Some(found) = self.influences.get(&key) {
            return Ok(Rc::clone(found));
        }
        let max = self.attributes;
        let allowed = [ComponentType::U8, ComponentType::U16];
        let joints = buffers.read(joints, "JOINTS_0", Type::Vec4, &allowed, max)?;
        let weights = buffers.floats::<4>(weights, "WEIGHTS_0", Type::Vec4, &FRACTIONS, max)?;
        let width = joints.component.size();
        let count = joints.bytes.len() / (4 * width);
        if weights.len() != count {
            return Err(malformed(format!(
                "WEIGHTS_0 has {} elements but JOINTS_0 has {count}",
                weights.len()
            )));
        }
        let influences: Rc<[Influence]> = joints
            .bytes
            .chunks_exact(4 * width)
            .zip(weights)
            .map(|(joints, weights)| {
                // In 64 bits, large weights cannot overflow.
                let sum: f64 = weights.iter().map(|&w| f64::from(w)).sum();
                if weights.iter().any(|&w| w < 0.0) || sum == 0.0 {
                    return Err(malformed(
                        "a vertex has a negative weight or no weight in any joint",
                    ));
                }
                let weights = weights.map(|w| (f64::from(w) / sum) as f32);
                Ok(Influence {
                    // Exporters leave anything in a joint without weight.
                    joints: std::array::from_fn(|i| {
                        if weights[i] > 0.0 {
                            unsigned(&joints[i * width..][..width]) as u16
                        } else {
                            0
                        }
                    }),
                    weights,
                })
            })
            .collect::<Result<_, _>>()?;
        take(&mut self.attributes, influences.len())?;
        self.influences.insert(key, Rc::clone(&influences));
        Ok(influences)
    }
}

/// Unit vector, or +Y when there is no direction (degenerate or not finite).
pub(crate) fn unit(v: DVec3) -> Vec3 {
    // Scaled by the largest component so that squaring cannot overflow.
    let largest = v.abs().max_element();
    (v / largest)
        .try_normalize()
        .map_or(Vec3::Y, |n| n.as_vec3())
}

fn triangles(mode: Mode, source: Vec<u32>, limit: usize) -> Result<Vec<u32>, Fail> {
    let count = source.len();
    if mode == Mode::Triangles {
        return if count > 0 && count.is_multiple_of(3) {
            Ok(source)
        } else {
            Err(malformed(format!(
                "a triangle list has {count} vertices, not a multiple of 3"
            )))
        };
    }
    if count < 3 {
        return Err(malformed(
            "a triangle strip or fan has fewer than 3 vertices",
        ));
    }
    if count - 2 > limit / 3 {
        return Err(unsupported("the model has too many indices; split it"));
    }
    Ok((0..count - 2)
        .flat_map(|i| match mode {
            Mode::TriangleFan => [source[i + 1], source[i + 2], source[0]],
            // Every other strip triangle is wound backwards.
            _ => [source[i], source[i + 1 + i % 2], source[i + 2 - i % 2]],
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use gltf::json::Root;

    use super::*;
    use crate::source::Resolver;

    /// Builds primitives that use the given POSITION and NORMAL accessors, of
    /// six zero vertices each, and the first three vertices.
    fn build_all(mut loader: Loader, primitives: &[(u32, u32)]) -> Result<(), Fail> {
        let root = Root::from_str(&format!(
            r#"{{"asset": {{"version": "2.0"}}, "accessors": [{}
                {{"componentType": 5121, "type": "SCALAR", "count": 3}}]}}"#,
            r#"{"componentType": 5126, "type": "VEC3", "count": 6},"#.repeat(4)
        ))
        .unwrap();
        let mut buffers = Buffers::new(&root, None, Resolver::new(None));
        for (position, normal) in primitives {
            let primitive = gltf::json::deserialize::from_str(&format!(
                r#"{{"attributes": {{"POSITION": {position}, "NORMAL": {normal}}}, "indices": 4}}"#
            ))
            .unwrap();
            loader.build(&mut buffers, &primitive, false)?;
        }
        Ok(())
    }

    #[test]
    fn totals_are_limited_and_shared_attributes_count_once() {
        let limited = |vertices, indices, attributes| Loader {
            vertices,
            indices,
            attributes,
            ..Default::default()
        };
        let shared = [(0, 1); 3];
        // The three indices are all zero: each primitive has one vertex.
        assert!(build_all(limited(3, 9, 12), &shared).is_ok());
        assert!(build_all(limited(2, 9, 12), &shared).is_err());
        assert!(build_all(limited(3, 8, 12), &shared).is_err());
        assert!(build_all(limited(3, 9, 11), &shared).is_err());
        assert!(build_all(limited(3, 9, 23), &[(0, 1), (2, 3)]).is_err());
        assert!(build_all(limited(3, 9, 24), &[(0, 1), (2, 3)]).is_ok());
    }
}
