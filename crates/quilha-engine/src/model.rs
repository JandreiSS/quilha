//! Turns an imported model into renderer resources: the only place that knows
//! both `quilha-assets` and `quilha-render`.

use quilha_assets::Model;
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
        })
        .collect())
}

fn wrap(wrap: quilha_assets::Wrap) -> Wrap {
    match wrap {
        quilha_assets::Wrap::Repeat => Wrap::Repeat,
        quilha_assets::Wrap::Mirror => Wrap::Mirror,
        quilha_assets::Wrap::Clamp => Wrap::Clamp,
    }
}
