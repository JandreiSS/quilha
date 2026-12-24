//! Shows a glTF model on a floor, with a free camera. It is also the example of
//! how to turn an imported model into renderer resources.

use std::path::Path;

pub use quilha_assets::AssetError;
use quilha_assets::Model;
use quilha_engine::glam::{Mat4, Vec3};
use quilha_engine::render::{
    Camera, ColorSpace, Filter, Gpu, Material, MaterialData, MeshData, MeshInstance, Object,
    Projection, RenderError, Renderer, Sampling, Scene, Shape, TextureData, TextureHandle, Vertex,
    View, Wrap,
};
use quilha_engine::{App, FlyCamera, Input};

/// Made by `cargo run -p demo-model --example make_boat`.
const BOAT: &[u8] = include_bytes!("../assets/boat.glb");

pub struct ModelDemo {
    model: Model,
    scene: Scene,
    fly: FlyCamera,
}

impl ModelDemo {
    /// The model that comes with the demo.
    pub fn boat() -> Result<Self, AssetError> {
        Ok(Self::new(quilha_assets::parse_gltf(BOAT, None)?))
    }

    /// Any `.gltf` or `.glb` file.
    pub fn open(path: &Path) -> Result<Self, AssetError> {
        Ok(Self::new(quilha_assets::load_gltf(path)?))
    }

    /// Places the floor under `model` and frames it from the side the sun lights.
    pub fn new(model: Model) -> Self {
        let (min, max) = model.bounds().unwrap_or((Vec3::ZERO, Vec3::ONE));
        let center = (min + max) * 0.5;
        let radius = ((max - min).length() * 0.5).max(1e-3);

        let default = Scene::default();
        let direction = Vec3::new(-0.75, 0.3, 0.6).normalize();
        let mut camera = Camera {
            position: center + direction,
            near: (radius * 0.01).min(default.camera.near),
            ..default.camera
        }
        .look_at(center);
        // The shortest distance with every corner of the model in view, as long
        // as the picture is not taller than wide.
        let up = camera.right().cross(camera.forward());
        let slope = (camera.fov_y * 0.5).tan();
        let distance = (0..8)
            .map(|corner| {
                let pick = |bit, max: f32, min: f32| if corner & bit == 0 { min } else { max };
                let corner = Vec3::new(
                    pick(1, max.x, min.x),
                    pick(2, max.y, min.y),
                    pick(4, max.z, min.z),
                ) - center;
                let side = corner.dot(up).abs().max(corner.dot(camera.right()).abs());
                side / slope - corner.dot(camera.forward())
            })
            .fold(0.0, f32::max);
        camera.position = center + direction * (distance * 1.05).max(radius * 0.5);
        let floor_side = (radius * 40.0).max(400.0);
        let floor = Object {
            shape: Shape::Plane,
            transform: Mat4::from_scale_rotation_translation(
                Vec3::new(floor_side, 1.0, floor_side),
                Default::default(),
                Vec3::Y * min.y,
            ),
            material: Material {
                color: Vec3::splat(0.2),
                roughness: 0.9,
                grid: true,
            },
        };
        Self {
            model,
            scene: Scene {
                camera,
                objects: vec![floor],
                // Files in centimeters would otherwise disappear in the haze.
                haze_distance: (radius * 20.0).max(default.haze_distance),
                ..default
            },
            fly: FlyCamera {
                speed: radius * 1.5,
                ..Default::default()
            },
        }
    }

    /// Shows the same view without perspective.
    pub fn orthographic(mut self) -> Self {
        let (min, max) = self.model.bounds().unwrap_or((Vec3::ZERO, Vec3::ONE));
        let diameter = (max - min).length().max(1e-3);
        self.scene.camera.projection = Projection::Orthographic {
            height: diameter,
            far: diameter * 10.0,
        };
        self
    }
}

impl App for ModelDemo {
    fn title(&self) -> &str {
        "Quilha - model"
    }

    fn load(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<(), RenderError> {
        self.scene.meshes = upload(&self.model, gpu, renderer)?;
        Ok(())
    }

    fn update(&mut self, input: &Input, dt: f32) {
        self.fly.update(&mut self.scene.camera, input, dt);
    }

    fn view(&self) -> View<'_> {
        View::Scene(&self.scene)
    }
}

/// Sends `model` to the GPU and returns what to put in [`Scene::meshes`].
pub fn upload(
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
        meshes.push(renderer.add_mesh(gpu, &MeshData { vertices, indices })?);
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
