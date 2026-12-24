//! A scene as an [`App`]: it can be flown around in a window or captured
//! headless, and a game changes it through its `World`.

use std::collections::HashMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use quilha_render::{self as render, View};

use super::world::active_camera;
use super::{Camera, EntityRecord, Transform, extract, spawn};
use crate::{App, FlyCamera, Input};

pub struct SceneApp {
    title: String,
    world: World,
    ids: HashMap<String, Entity>,
    fly: FlyCamera,
    scene: render::Scene,
}

impl SceneApp {
    pub fn new(title: impl Into<String>, entities: &[EntityRecord]) -> Self {
        let mut world = World::new();
        let ids = spawn(&mut world, entities);
        let scene = extract(&mut world);
        Self {
            title: title.into(),
            world,
            ids,
            fly: FlyCamera::default(),
            scene,
        }
    }

    /// Changes show in [`App::view`] after the next update.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// The entity spawned from the record with this id.
    pub fn entity(&self, id: &str) -> Option<Entity> {
        self.ids.get(id).copied()
    }

    /// Flies the local transform of the camera. Under a parent, movement and
    /// rotation are therefore in the parent's frame: "forward" and "up" are
    /// seen rotated on screen as much as the parent is.
    fn fly_camera(&mut self, input: &Input, dt: f32) {
        let camera = active_camera(&mut self.world).unwrap_or_else(|| {
            let transform = Transform {
                position: render::Camera::default().position.to_array(),
                ..Default::default()
            };
            self.world.spawn((Camera::default(), transform)).id()
        });
        let Some(mut transform) = self.world.get_mut::<Transform>(camera) else {
            return;
        };
        let [pitch, yaw, _] = transform.rotation.map(f32::to_radians);
        let before = render::Camera {
            position: Vec3::from_array(transform.position),
            yaw,
            pitch,
            ..Default::default()
        };
        let mut after = before;
        self.fly.update(&mut after, input, dt);
        // Only what changed: converting to radians and back would drift.
        if after.position != before.position {
            transform.position = after.position.to_array();
        }
        if after.pitch != before.pitch {
            transform.rotation[0] = after.pitch.to_degrees();
        }
        if after.yaw != before.yaw {
            transform.rotation[1] = after.yaw.to_degrees();
        }
    }
}

impl App for SceneApp {
    fn title(&self) -> &str {
        &self.title
    }

    fn update(&mut self, input: &Input, dt: f32) {
        self.fly_camera(input, dt);
        self.scene = extract(&mut self.world);
    }

    fn view(&self) -> View<'_> {
        View::Scene(&self.scene)
    }
}

#[cfg(test)]
mod tests {
    use winit::event::ElementState;
    use winit::keyboard::{KeyCode, PhysicalKey};

    use super::*;
    use crate::scene::world::tests::{placed, record};
    use crate::scene::{ComponentData, Document, Shape};

    fn app(position: [f32; 3], rotation: [f32; 3]) -> SceneApp {
        let camera = ComponentData::Camera(Camera::default());
        SceneApp::new(
            "Test",
            &[record(
                "camera",
                None,
                vec![placed(position, rotation), camera],
            )],
        )
    }

    fn scene(app: &SceneApp) -> &render::Scene {
        match app.view() {
            View::Scene(scene) => scene,
            View::Triangle => panic!("a scene app shows a scene"),
        }
    }

    fn local(app: &mut SceneApp) -> Transform {
        let camera = app.entity("camera").unwrap();
        app.world_mut().get::<Transform>(camera).unwrap().clone()
    }

    fn bits(transform: &Transform) -> [[u32; 3]; 3] {
        [transform.position, transform.rotation, transform.scale].map(|v| v.map(f32::to_bits))
    }

    fn holding(code: KeyCode) -> Input {
        let mut input = Input::default();
        input.key_event(PhysicalKey::Code(code), ElementState::Pressed);
        input
    }

    fn mouse(x: f64, y: f64) -> Input {
        let mut input = Input::default();
        input.set_looking(true);
        input.mouse_motion((x, y));
        input
    }

    #[test]
    fn without_input_the_camera_stays_bit_identical() {
        let rotations = [
            [-90.0, 30.0, 0.0],
            [90.0, -0.0, 0.0],
            [-15.387351, 26.565052, 0.0],
            [120.0, 400.0, 0.0],
        ];
        for rotation in rotations {
            let mut app = app([-0.0, 0.1, 1e-7], rotation);
            let before = bits(&local(&mut app));
            for _ in 0..3 {
                app.update(&Input::default(), 0.016);
            }
            assert_eq!(bits(&local(&mut app)), before, "{rotation:?}");
        }
    }

    #[test]
    fn keys_move_the_camera_and_leave_its_rotation_alone() {
        let mut app = app([0.0, 1.0, 0.0], [-15.387351, 90.0, 0.0]);
        let rotation = local(&mut app).rotation;
        app.update(&holding(KeyCode::KeyE), 0.5);
        assert_eq!(local(&mut app).position, [0.0, 3.0, 0.0]);
        app.update(&holding(KeyCode::KeyD), 0.5);
        let position = Vec3::from_array(local(&mut app).position);
        assert!(position.abs_diff_eq(Vec3::new(0.0, 3.0, -2.0), 1e-5));
        assert_eq!(local(&mut app).rotation, rotation);
        assert_eq!(scene(&app).camera.position, position);
    }

    #[test]
    fn the_mouse_turns_the_camera() {
        let mut app = app([0.0; 3], [10.0, 20.0, 0.0]);
        // 0.0025 radians per pixel: a bit over 14 degrees right and 7 down.
        app.update(&mouse(100.0, 50.0), 0.016);
        let [pitch, yaw, roll] = local(&mut app).rotation;
        assert!((pitch - (10.0 - 0.125_f32.to_degrees())).abs() < 1e-4);
        assert!((yaw - (20.0 - 0.25_f32.to_degrees())).abs() < 1e-4);
        assert_eq!(roll, 0.0);
        assert!((scene(&app).camera.yaw.to_degrees() - yaw).abs() < 1e-4);
    }

    #[test]
    fn a_parented_camera_flies_in_its_parents_frame() {
        let camera = ComponentData::Camera(Camera::default());
        let mut app = SceneApp::new(
            "Test",
            &[
                record("rig", None, vec![placed([5.0, 0.0, 0.0], [0.0, 90.0, 0.0])]),
                record(
                    "camera",
                    Some("rig"),
                    vec![placed([0.0, 1.0, 0.0], [0.0; 3]), camera],
                ),
            ],
        );
        app.update(&holding(KeyCode::KeyW), 0.5);
        assert_eq!(local(&mut app).position, [0.0, 1.0, -2.0]);
        assert_eq!(local(&mut app).rotation, [0.0; 3]);
        let world = scene(&app).camera.position;
        assert!(world.abs_diff_eq(Vec3::new(3.0, 1.0, 0.0), 1e-5), "{world}");
    }

    #[test]
    fn a_scene_without_a_camera_can_still_be_flown() {
        let cube = ComponentData::Shape(Shape::Cube);
        let mut app = SceneApp::new("Test", &[record("cube", None, vec![cube])]);
        assert_eq!(app.title(), "Test");
        assert_eq!(scene(&app).objects.len(), 1);
        let start = render::Camera::default().position;
        app.update(&holding(KeyCode::KeyE), 0.5);
        app.update(&holding(KeyCode::KeyE), 0.5);
        assert_eq!(scene(&app).camera.position, start + Vec3::Y * 4.0);
        let mut cameras = app.world_mut().query::<&Camera>();
        assert_eq!(cameras.iter(app.world_mut()).count(), 1);
    }

    #[test]
    fn changes_to_the_world_are_drawn() {
        let cube = ComponentData::Shape(Shape::Cube);
        let mut app = SceneApp::new("Test", &[record("cube", None, vec![cube])]);
        let entity = app.entity("cube").unwrap();
        app.world_mut()
            .get_mut::<Transform>(entity)
            .unwrap()
            .position = [0.0, 7.0, 0.0];
        app.update(&Input::default(), 0.016);
        let position = scene(&app).objects[0]
            .transform
            .transform_point3(Vec3::ZERO);
        assert_eq!(position, Vec3::new(0.0, 7.0, 0.0));
        assert_eq!(app.entity("missing"), None);
    }

    #[test]
    fn playing_does_not_touch_the_document() {
        let text = "(version: 1, entities: [(id: \"box\", components: [Shape(Cube)])])";
        let document = Document::from_ron(text, "test.ron".as_ref()).unwrap();
        let before = document.to_ron().unwrap();
        let mut app = SceneApp::new("test", document.entities());
        let entity = app.entity("box").unwrap();
        app.world_mut()
            .get_mut::<Transform>(entity)
            .unwrap()
            .position = [9.0; 3];
        app.update(&Input::default(), 0.016);
        assert_eq!(app.scene.objects[0].transform.w_axis.x, 9.0);
        assert_eq!(document.to_ron().unwrap(), before);
        assert!(!document.is_modified());
    }
}
