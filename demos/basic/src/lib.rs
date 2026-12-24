//! The environment Quilha opens by default: a floor, a few shapes, sun, sky and
//! a free camera. It doubles as the shortest example of how to use the engine.
//!
//! What is in the scene is data, in `scenes/demo.ron`. What it does is code.

use std::path::Path;

use quilha_engine::ecs::entity::Entity;
use quilha_engine::render::{Gpu, Renderer, View};
use quilha_engine::scene::{Document, SceneApp, Transform};
use quilha_engine::{App, EngineError, Input};

const SCENE: &str = include_str!("../scenes/demo.ron");

/// Radians per second.
const SPIN: f32 = 0.5;

pub struct BasicDemo {
    app: SceneApp,
    cube: Option<Entity>,
    time: f32,
}

impl Default for BasicDemo {
    fn default() -> Self {
        // A test loads the embedded file, so a broken one never ships.
        let scene = Document::from_ron(SCENE, Path::new("demos/basic/scenes/demo.ron"))
            .unwrap_or_else(|errors| panic!("the demo scene is invalid, fix it:\n{errors}"));
        let app = SceneApp::from_document("Quilha", &scene);
        Self {
            cube: app.entity("cube"),
            app,
            time: 0.0,
        }
    }
}

impl App for BasicDemo {
    fn title(&self) -> &str {
        self.app.title()
    }

    fn load(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<(), EngineError> {
        self.app.load(gpu, renderer)
    }

    fn update(&mut self, input: &Input, dt: f32) {
        self.time += dt;
        if let Some(mut transform) = self
            .cube
            .and_then(|cube| self.app.world_mut().get_mut::<Transform>(cube))
        {
            transform.rotation[1] = (self.time * SPIN).to_degrees();
        }
        self.app.update(input, dt);
    }

    fn view(&self) -> View<'_> {
        self.app.view()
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

#[cfg(test)]
mod tests {
    use quilha_engine::glam::{Mat4, Quat, Vec3};
    use quilha_engine::render::{Camera, Material, Object, Scene, Shape, Sky, Sun};

    use super::*;

    const TOLERANCE: f32 = 1e-5;

    fn scene(demo: &BasicDemo) -> &Scene {
        match demo.view() {
            View::Scene(scene) => scene,
            View::Triangle => panic!("the demo draws a scene"),
        }
    }

    fn close(actual: &[f32], expected: &[f32], what: &str) {
        assert!(
            actual.len() == expected.len()
                && actual
                    .iter()
                    .zip(expected)
                    .all(|(a, e)| (a - e).abs() <= TOLERANCE),
            "{what}: {actual:?}, expected {expected:?}"
        );
    }

    fn object(shape: Shape, transform: Mat4, color: [f32; 3], roughness: f32) -> Object {
        Object {
            shape,
            transform,
            material: Material {
                color: Vec3::from_array(color),
                roughness,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn cube(time: f32) -> Object {
        let transform = Mat4::from_scale_rotation_translation(
            Vec3::splat(1.4),
            Quat::from_rotation_y(time * 0.5),
            Vec3::new(0.0, 0.7, -0.8),
        );
        object(Shape::Cube, transform, [0.75, 0.73, 0.70], 0.5)
    }

    fn check(actual: &Object, expected: &Object) {
        assert_eq!(actual.shape, expected.shape);
        close(
            &actual.transform.to_cols_array(),
            &expected.transform.to_cols_array(),
            "transform",
        );
        let (a, e) = (actual.material, expected.material);
        close(&a.color.to_array(), &e.color.to_array(), "color");
        close(&[a.roughness], &[e.roughness], "roughness");
        assert_eq!(a.grid, e.grid);
    }

    #[test]
    fn scene_file_is_canonical_and_has_the_cube() {
        let document = Document::from_ron(SCENE, Path::new("demo.ron")).unwrap();
        assert_eq!(document.to_ron().unwrap(), SCENE);
        assert!(document.entity("cube").is_some());
    }

    /// The values the demo had when it was built in code.
    #[test]
    fn scene_file_draws_the_original_scene() {
        let demo = BasicDemo::default();
        let scene = scene(&demo);

        let camera = Camera {
            position: Vec3::new(2.6, 2.3, 5.2),
            ..Default::default()
        }
        .look_at(Vec3::new(0.0, 0.7, 0.0));
        let values = |c: Camera| {
            let [x, y, z] = c.position.to_array();
            [x, y, z, c.yaw, c.pitch, c.fov_y, c.near]
        };
        close(&values(scene.camera), &values(camera), "camera");

        let mut floor = object(
            Shape::Plane,
            Mat4::from_scale(Vec3::new(400.0, 1.0, 400.0)),
            [0.2; 3],
            0.9,
        );
        floor.material.grid = true;
        let mut expected = vec![floor, cube(0.0)];
        for (x, color, roughness) in [
            (-2.1, [0.70, 0.10, 0.08], 0.1),
            (-0.7, [0.80, 0.50, 0.08], 0.4),
            (0.7, [0.10, 0.42, 0.16], 0.7),
            (2.1, [0.08, 0.22, 0.65], 1.0),
        ] {
            let transform = Mat4::from_translation(Vec3::new(x, 0.5, 1.4));
            expected.push(object(Shape::Sphere, transform, color, roughness));
        }
        assert_eq!(scene.objects.len(), expected.len());
        for (actual, expected) in scene.objects.iter().zip(&expected) {
            check(actual, expected);
        }

        let sun = |s: Sun| [s.direction, s.color].map(|v| v.to_array()).concat();
        close(&sun(scene.sun), &sun(Sun::default()), "sun");
        let sky = |s: Sky| {
            [s.zenith, s.horizon, s.ground]
                .map(|v| v.to_array())
                .concat()
        };
        close(&sky(scene.sky), &sky(Sky::default()), "sky");
    }

    #[test]
    fn cube_turns_with_time() {
        let mut demo = BasicDemo::default();
        let mut time = 0.0;
        for dt in [0.25, 1.0, 3.5] {
            demo.update(&Input::default(), dt);
            time += dt;
            check(&scene(&demo).objects[1], &cube(time));
        }
    }
}
