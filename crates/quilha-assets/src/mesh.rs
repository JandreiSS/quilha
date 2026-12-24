//! One glTF primitive into an indexed triangle list.

use glam::{DVec3, Vec2, Vec3};
use gltf::json::accessor::{ComponentType, Type};
use gltf::json::mesh::{Mode, Semantic};
use gltf::json::validation::Checked;

use crate::Primitive;
use crate::accessor::{Buffers, unsigned};
use crate::error::{Fail, malformed, unsupported};

/// How many more vertices and indices the model may have. Without a total, many
/// primitives sharing one large accessor would exhaust memory.
pub(crate) struct Budget {
    vertices: usize,
    indices: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            vertices: 1 << 24,
            indices: 1 << 26,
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

pub(crate) fn build(
    buffers: &mut Buffers,
    primitive: &gltf::json::mesh::Primitive,
    budget: &mut Budget,
) -> Result<Primitive, Fail> {
    let Checked::Valid(mode) = primitive.mode else {
        return Err(malformed("a primitive has an unknown mode"));
    };
    if !matches!(
        mode,
        Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan
    ) {
        return Err(unsupported(format!(
            "a mesh has {mode:?} geometry; only triangles can be drawn, so remove loose points and \
             edges before exporting"
        )));
    }
    let attribute = |semantic| primitive.attributes.get(&Checked::Valid(semantic)).copied();

    let index = attribute(Semantic::Positions)
        .ok_or_else(|| malformed("a primitive has no POSITION attribute"))?;
    let f32_only = [ComponentType::F32];
    let data = buffers.read(index, "POSITION", Type::Vec3, &f32_only, budget.vertices)?;
    let positions: Vec<Vec3> = floats::<3>(&data.bytes).map(Vec3::from).collect();
    if !positions.iter().all(|p| p.is_finite()) {
        return Err(malformed("a vertex position is infinite or not a number"));
    }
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

    let normals = match attribute(Semantic::Normals) {
        Some(index) => {
            let data = buffers.read(index, "NORMAL", Type::Vec3, &f32_only, count)?;
            let normals: Vec<Vec3> = floats::<3>(&data.bytes)
                .map(|n| unit(Vec3::from(n).as_dvec3()))
                .collect();
            same_count(normals.len(), "NORMAL")?;
            Some(normals)
        }
        None => None,
    };

    let uvs = match attribute(Semantic::TexCoords(0)) {
        Some(index) => {
            let allowed = [ComponentType::F32, ComponentType::U8, ComponentType::U16];
            let data = buffers.read(index, "TEXCOORD_0", Type::Vec2, &allowed, count)?;
            let normalized = buffers.accessor(index)?.normalized;
            let uvs: Vec<Vec2> = match data.component {
                ComponentType::F32 => floats::<2>(&data.bytes).map(Vec2::from).collect(),
                component if normalized => {
                    let width = component.size();
                    let max = if width == 1 { 255.0 } else { 65535.0 };
                    data.bytes
                        .chunks_exact(2 * width)
                        .map(|c| {
                            Vec2::new(unsigned(&c[..width]) as f32, unsigned(&c[width..]) as f32)
                                / max
                        })
                        .collect()
                }
                _ => return Err(malformed("integer TEXCOORD_0 must be normalized")),
            };
            same_count(uvs.len(), "TEXCOORD_0")?;
            if !uvs.iter().all(|uv| uv.is_finite()) {
                return Err(malformed("a UV is infinite or not a number"));
            }
            uvs
        }
        None => vec![Vec2::ZERO; count],
    };

    let source: Vec<u32> = match primitive.indices {
        Some(index) => {
            let allowed = [ComponentType::U8, ComponentType::U16, ComponentType::U32];
            let data = buffers.read(index, "indices", Type::Scalar, &allowed, budget.indices)?;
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
    let indices = triangles(mode, source, budget.indices)?;
    take(&mut budget.indices, indices.len())?;

    if let Some(normals) = normals {
        take(&mut budget.vertices, count)?;
        return Ok(Primitive {
            positions,
            normals,
            uvs,
            indices,
        });
    }

    // Flat normals: every triangle needs vertices of its own.
    take(&mut budget.vertices, count.max(indices.len()))?;
    let mut flat = Primitive {
        positions: Vec::with_capacity(indices.len()),
        normals: Vec::with_capacity(indices.len()),
        uvs: Vec::with_capacity(indices.len()),
        indices: (0..indices.len() as u32).collect(),
    };
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|i| positions[triangle[i] as usize].as_dvec3());
        let normal = unit((b - a).cross(c - a));
        for &i in triangle {
            flat.positions.push(positions[i as usize]);
            flat.normals.push(normal);
            flat.uvs.push(uvs[i as usize]);
        }
    }
    Ok(flat)
}

/// Unit vector, or +Y when there is no direction (degenerate or not finite).
fn unit(v: DVec3) -> Vec3 {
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
