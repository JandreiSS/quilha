//! Shows a glTF model on a floor, with a free camera. `scenes/harbor.ron` shows
//! the same model placed by a scene file.

use std::path::Path;

pub use quilha_engine::assets::AssetError;
use quilha_engine::assets::{self, Model};
use quilha_engine::glam::{Mat4, Vec3};
use quilha_engine::render::{
    Camera, Gpu, Material, Object, Projection, Renderer, Scene, Shape, Sun, View,
};
use quilha_engine::{App, EngineError, FlyCamera, Input, rest_poses, upload_model};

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
        Ok(Self::new(assets::parse_gltf(BOAT, None)?))
    }

    /// Any `.gltf` or `.glb` file.
    pub fn open(path: &Path) -> Result<Self, AssetError> {
        Ok(Self::new(assets::load_gltf(path)?))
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
                ..Default::default()
            },
            ..Default::default()
        };
        Self {
            model,
            scene: Scene {
                camera,
                objects: vec![floor],
                sun: Sun {
                    // The model and its shadow, even from some distance.
                    shadow_distance: radius * 8.0,
                    ..default.sun
                },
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

    fn load(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<(), EngineError> {
        self.scene.meshes = upload_model(&self.model, gpu, renderer)?;
        self.scene.poses = rest_poses(&self.model);
        Ok(())
    }

    fn update(&mut self, input: &Input, dt: f32) {
        self.fly.update(&mut self.scene.camera, input, dt);
    }

    fn view(&self) -> View<'_> {
        View::Scene(&self.scene)
    }
}
