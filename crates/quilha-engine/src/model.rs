//! Turns an imported model into renderer resources: the only place that knows
//! both `quilha-assets` and `quilha-render`.

use quilha_assets::{Model, Primitive, Vec2};
use quilha_render::{
    ColorSpace, Filter, Gpu, MaterialData, MeshData, MeshInstance, RenderError, Renderer, Sampling,
    TextureData, TextureHandle, Vertex, VertexJoints, Wrap,
};

/// Sends `model` to the GPU and returns what to put in
/// [`Scene::meshes`](quilha_render::Scene::meshes). Those that bend expect
/// [`Scene::poses`](quilha_render::Scene::poses) to have a pose for each skin of
/// the model, in the same order, such as [`rest_poses`](crate::rest_poses).
pub fn upload_model(
    model: &Model,
    gpu: &Gpu,
    renderer: &mut Renderer,
) -> Result<Vec<MeshInstance>, RenderError> {
    let mut meshes = Vec::with_capacity(model.primitives.len());
    for primitive in &model.primitives {
        let boxed = has_no_uvs(primitive).then(|| laid_as_box(primitive));
        let primitive = boxed.as_ref().unwrap_or(primitive);
        let vertices = primitive
            .positions
            .iter()
            .zip(&primitive.normals)
            .zip(&primitive.uvs)
            .map(|((&position, &normal), &uv)| Vertex {
                position,
                normal,
                uv,
            })
            .collect();
        let indices = primitive.indices.clone();
        let data = MeshData { vertices, indices };
        meshes.push(if primitive.influences.is_empty() {
            renderer.add_mesh(gpu, &data)?
        } else {
            let influences = primitive.influences.iter();
            let joints: Vec<_> = influences
                .map(|influence| VertexJoints {
                    joints: influence.joints,
                    weights: influence.weights,
                })
                .collect();
            renderer.add_skinned_mesh(gpu, &data, &joints)?
        });
    }

    // The same image can hold colors for one material and data for another, so
    // a texture is identified by its color space too.
    let mut uploaded: Vec<(usize, ColorSpace, TextureHandle)> = Vec::new();
    let mut texture = |renderer: &mut Renderer, index: Option<usize>, color_space| {
        let Some(index) = index else {
            return Ok(None);
        };
        if let Some(&(.., handle)) = uploaded
            .iter()
            .find(|&&(i, space, _)| i == index && space == color_space)
        {
            return Ok(Some(handle));
        }
        let texture = &model.textures[index];
        let data = TextureData {
            image: &model.images[texture.image],
            color_space,
            sampling: Sampling {
                wrap_u: wrap(texture.wrap_u),
                wrap_v: wrap(texture.wrap_v),
                filter: match texture.filter {
                    quilha_assets::Filter::Linear => Filter::Linear,
                    quilha_assets::Filter::Nearest => Filter::Nearest,
                },
            },
        };
        let handle = renderer.add_texture(gpu, data)?;
        uploaded.push((index, color_space, handle));
        Ok::<_, RenderError>(Some(handle))
    };

    let mut materials = Vec::with_capacity(model.materials.len());
    for material in &model.materials {
        let data = MaterialData {
            base_color: material.base_color,
            base_color_texture: texture(renderer, material.base_color_texture, ColorSpace::Srgb)?,
            metallic: material.metallic,
            roughness: material.roughness,
            metallic_roughness_texture: texture(
                renderer,
                material.metallic_roughness_texture,
                ColorSpace::Linear,
            )?,
            normal_texture: texture(renderer, material.normal_texture, ColorSpace::Linear)?,
            normal_scale: material.normal_scale,
            emissive: material.emissive,
            emissive_texture: texture(renderer, material.emissive_texture, ColorSpace::Srgb)?,
            alpha_cutoff: material.alpha_cutoff,
            double_sided: material.double_sided,
            size: None,
            // The importer does not read it yet.
            occlusion: 0.0,
        };
        materials.push(renderer.add_material(gpu, data)?);
    }

    Ok(model
        .instances
        .iter()
        .map(|instance| MeshInstance {
            mesh: meshes[instance.primitive],
            material: materials[instance.material],
            transform: instance.transform,
            key: 0,
            pose: instance.skin,
            sight: Default::default(),
        })
        .collect())
}

/// Whether the file says nothing about where textures go.
fn has_no_uvs(primitive: &Primitive) -> bool {
    primitive.uvs.iter().all(|&uv| uv == Vec2::ZERO)
}

/// The same triangles with a texture on each side as on a box, one meter to a
/// texture. A vertex between two sides becomes two.
fn laid_as_box(primitive: &Primitive) -> Primitive {
    let mut made = Primitive {
        positions: Vec::with_capacity(primitive.positions.len()),
        normals: Vec::with_capacity(primitive.normals.len()),
        uvs: Vec::with_capacity(primitive.uvs.len()),
        influences: Vec::with_capacity(primitive.influences.len()),
        indices: Vec::with_capacity(primitive.indices.len()),
    };
    // Where each vertex went for each of the three axes.
    let mut places = vec![[None; 3]; primitive.positions.len()];
    for triangle in primitive.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|index| primitive.positions[index as usize]);
        let facing = (b - a).cross(c - a).abs();
        let side = if facing.y >= facing.x && facing.y >= facing.z {
            1
        } else {
            usize::from(facing.z >= facing.x) * 2
        };
        for &index in triangle {
            let index = index as usize;
            let place = *places[index][side].get_or_insert_with(|| {
                let position = primitive.positions[index];
                made.positions.push(position);
                made.normals.push(primitive.normals[index]);
                made.influences.extend(primitive.influences.get(index));
                // As on the shapes: upright on the sides, and with the top
                // towards -Z on the floor.
                made.uvs.push(match side {
                    0 => Vec2::new(position.z, -position.y),
                    1 => Vec2::new(position.x, position.z),
                    _ => Vec2::new(position.x, -position.y),
                });
                made.positions.len() as u32 - 1
            });
            made.indices.push(place);
        }
    }
    made
}

fn wrap(wrap: quilha_assets::Wrap) -> Wrap {
    match wrap {
        quilha_assets::Wrap::Repeat => Wrap::Repeat,
        quilha_assets::Wrap::Mirror => Wrap::Mirror,
        quilha_assets::Wrap::Clamp => Wrap::Clamp,
    }
}

#[cfg(test)]
mod tests {
    use quilha_assets::Vec3;

    use super::*;

    #[test]
    fn a_model_without_texture_coordinates_gets_those_of_a_box() {
        // Two sides of a box that share an edge.
        let positions = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(0.0, 0.0, 2.0),
        ];
        let plain = Primitive {
            positions: positions.to_vec(),
            normals: vec![Vec3::Z; 4],
            uvs: vec![Vec2::ZERO; 4],
            influences: Vec::new(),
            indices: vec![0, 1, 2, 0, 3, 1],
        };
        assert!(has_no_uvs(&plain));
        let laid = laid_as_box(&plain);
        let corner = |index: usize| {
            let vertex = laid.indices[index] as usize;
            (laid.positions[vertex], laid.uvs[vertex])
        };
        for (index, &from) in plain.indices.iter().enumerate() {
            assert_eq!(corner(index).0, positions[from as usize]);
        }
        let front = [0, 1, 2].map(|index| corner(index).1);
        assert_eq!(
            front,
            [Vec2::ZERO, Vec2::new(2.0, 0.0), Vec2::new(0.0, -2.0)]
        );
        let floor = [3, 4, 5].map(|index| corner(index).1);
        assert_eq!(
            floor,
            [Vec2::ZERO, Vec2::new(0.0, 2.0), Vec2::new(2.0, 0.0)]
        );
        // Only those of the edge are there twice.
        assert_eq!((laid.positions.len(), laid.uvs.len()), (6, 6));
        assert!(!has_no_uvs(&laid));
    }
}
