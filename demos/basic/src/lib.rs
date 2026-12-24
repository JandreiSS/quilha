//! The environment Quilha opens by default: a floor, a few shapes, sun, sky and
//! a free camera. It doubles as the shortest example of how to use the engine.

use quilha_engine::glam::{Mat4, Quat, Vec3};
use quilha_engine::render::{Camera, Material, Object, Scene, Shape, View};
use quilha_engine::{App, FlyCamera, Input};

/// Position of the spinning cube in [`Scene::objects`].
const CUBE: usize = 1;

pub struct BasicDemo {
    scene: Scene,
    fly: FlyCamera,
    time: f32,
}

impl Default for BasicDemo {
    fn default() -> Self {
        let floor = Object {
            shape: Shape::Plane,
            transform: Mat4::from_scale(Vec3::new(400.0, 1.0, 400.0)),
            material: Material {
                color: Vec3::splat(0.2),
                roughness: 0.9,
                grid: true,
            },
        };
        let mut objects = vec![floor, cube(0.0)];
        // From polished to matte, to compare how each surface takes the light.
        for (index, color) in [
            Vec3::new(0.70, 0.10, 0.08),
            Vec3::new(0.80, 0.50, 0.08),
            Vec3::new(0.10, 0.42, 0.16),
            Vec3::new(0.08, 0.22, 0.65),
        ]
        .into_iter()
        .enumerate()
        {
            objects.push(Object {
                shape: Shape::Sphere,
                transform: Mat4::from_translation(Vec3::new(index as f32 * 1.4 - 2.1, 0.5, 1.4)),
                material: Material {
                    color,
                    roughness: 0.1 + index as f32 * 0.3,
                    grid: false,
                },
            });
        }
        let camera = Camera {
            position: Vec3::new(2.6, 2.3, 5.2),
            ..Default::default()
        };
        Self {
            scene: Scene {
                camera: camera.look_at(Vec3::new(0.0, 0.7, 0.0)),
                objects,
                ..Default::default()
            },
            fly: FlyCamera::default(),
            time: 0.0,
        }
    }
}

impl App for BasicDemo {
    fn title(&self) -> &str {
        "Quilha"
    }

    fn update(&mut self, input: &Input, dt: f32) {
        self.time += dt;
        self.scene.objects[CUBE] = cube(self.time);
        self.fly.update(&mut self.scene.camera, input, dt);
    }

    fn view(&self) -> View<'_> {
        View::Scene(&self.scene)
    }
}

fn cube(time: f32) -> Object {
    Object {
        shape: Shape::Cube,
        transform: Mat4::from_scale_rotation_translation(
            Vec3::splat(1.4),
            Quat::from_rotation_y(time * 0.5),
            Vec3::new(0.0, 0.7, -0.8),
        ),
        material: Material {
            color: Vec3::new(0.75, 0.73, 0.70),
            roughness: 0.5,
            grid: false,
        },
    }
}

/// The smallest possible app: checks that the GPU can draw.
pub struct TriangleDemo;

impl App for TriangleDemo {
    fn title(&self) -> &str {
        "Quilha - triangle"
    }

    fn update(&mut self, _input: &Input, _dt: f32) {}

    fn view(&self) -> View<'_> {
        View::Triangle
    }
}
