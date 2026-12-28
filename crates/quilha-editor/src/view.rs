//! How the scene is seen while it is edited: the camera, and the way between the
//! world and the points of the picture.

use quilha_engine::glam::{Mat4, Vec2, Vec3, Vec4};
use quilha_engine::render::{Camera, Projection};
use quilha_engine::scene::Ray;
use quilha_engine::{FlyCamera, Input};

/// Meters: something smaller is still seen from a little away.
const SMALLEST: f32 = 0.25;
/// Meters from the plane of a 2D scene to the camera, as the game has it.
const FLAT_DISTANCE: f32 = 1000.0;
/// Meters that fit vertically in the flat view, at least and at most.
const ZOOM: [f32; 2] = [0.05, 5000.0];

/// The camera of the editor. It is never an entity of the scene.
///
/// Places in the picture are in points from its top left corner, `+y` down, and
/// `size` is how large the picture is, in the same points.
#[derive(Debug, Clone, Copy, Default)]
pub struct View {
    pub camera: Camera,
    pub fly: FlyCamera,
}

impl View {
    /// Looks straight at the XY plane, without perspective: how a 2D scene is
    /// seen. `height` is how many meters fit vertically.
    pub fn flat(center: Vec2, height: f32) -> Self {
        Self {
            camera: Camera {
                position: center.extend(FLAT_DISTANCE),
                projection: Projection::Orthographic {
                    height: height.clamp(ZOOM[0], ZOOM[1]),
                    far: 2.0 * FLAT_DISTANCE,
                },
                ..Camera::default()
            },
            fly: FlyCamera::default(),
        }
    }

    /// Meters that fit vertically, if the view is flat.
    pub fn height(&self) -> Option<f32> {
        match self.camera.projection {
            Projection::Perspective => None,
            Projection::Orthographic { height, .. } => Some(height),
        }
    }

    pub fn is_flat(&self) -> bool {
        self.height().is_some()
    }

    /// Drags a flat view: what was at a point of the picture moves by `by`.
    pub fn pan(&mut self, by: Vec2, size: Vec2) {
        if let Some(height) = self.height() {
            let meters = height / size.y;
            self.camera.position += Vec3::new(-by.x, by.y, 0.0) * meters;
        }
    }

    /// Multiplies what fits in a flat view by `factor`. What is at `at` stays
    /// there.
    pub fn zoom(&mut self, factor: f32, at: Vec2, size: Vec2) {
        let Some(height) = self.height() else {
            return;
        };
        let before = self.ray(at, size).origin;
        if let Projection::Orthographic { height: now, .. } = &mut self.camera.projection {
            *now = (height * factor).clamp(ZOOM[0], ZOOM[1]);
        }
        let after = self.ray(at, size).origin;
        self.camera.position += before - after;
    }

    /// Moves by what is held and turns by how the mouse moved.
    pub fn fly(&mut self, input: &Input, dt: f32) {
        self.fly.update(&mut self.camera, input, dt);
    }

    /// Goes back or forward, without turning, until a box fits in the picture.
    pub fn frame(&mut self, low: Vec3, high: Vec3, aspect: f32) {
        if let Projection::Orthographic { height, .. } = &mut self.camera.projection {
            let size = (high - low).max(Vec3::splat(SMALLEST));
            *height = (size.y.max(size.x / aspect) * 1.2).clamp(ZOOM[0], ZOOM[1]);
            let center = (low + high) * 0.5;
            self.camera.position = center.truncate().extend(FLAT_DISTANCE);
            return self.jumped();
        }
        let radius = (low.distance(high) * 0.5).max(SMALLEST);
        let up = (self.camera.fov_y * 0.5).tan();
        // The narrower side decides, with some air around.
        let half = (up * aspect.min(1.0)).atan();
        let distance = radius * 1.2 / half.sin();
        let center = (low + high) * 0.5;
        self.camera.position = center - self.camera.forward() * distance;
        self.jumped();
    }

    /// The picture does not continue the last one.
    pub fn jumped(&mut self) {
        self.camera.shot = self.camera.shot.wrapping_add(1);
    }

    /// From the eye through a point of the picture.
    pub fn ray(&self, at: Vec2, size: Vec2) -> Ray {
        let camera = &self.camera;
        let from_center = at / size * 2.0 - 1.0;
        let up = camera.right().cross(camera.forward());
        if let Some(height) = self.height() {
            let y = height * 0.5;
            let x = y * size.x / size.y;
            return Ray {
                origin: camera.position + camera.right() * x * from_center.x
                    - up * y * from_center.y,
                direction: camera.forward(),
            };
        }
        let y = (camera.fov_y * 0.5).tan();
        let x = y * size.x / size.y;
        Ray {
            origin: camera.position,
            direction: (camera.forward() + camera.right() * x * from_center.x
                - up * y * from_center.y)
                .normalize(),
        }
    }

    /// Where a point of the world is in the picture. `None` behind the camera.
    pub fn project(&self, point: Vec3, size: Vec2) -> Option<Vec2> {
        let clip = self.matrix(size) * point.extend(1.0);
        (before_near(clip) >= 0.0).then(|| to_picture(clip, size))
    }

    /// A line of the world in the picture, without what is behind the camera.
    pub fn line(&self, line: [Vec3; 2], size: Vec2) -> Option<[Vec2; 2]> {
        let matrix = self.matrix(size);
        let [a, b] = line.map(|point| matrix * point.extend(1.0));
        let (from_a, from_b) = (before_near(a), before_near(b));
        // Cut before dividing, which would turn over what is behind.
        let cut = || a.lerp(b, from_a / (from_a - from_b));
        let (a, b) = match (from_a >= 0.0, from_b >= 0.0) {
            (true, true) => (a, b),
            (true, false) => (a, cut()),
            (false, true) => (cut(), b),
            (false, false) => return None,
        };
        Some([to_picture(a, size), to_picture(b, size)])
    }

    /// Meters that a point of the picture covers at `point`. `None` behind the
    /// camera.
    pub fn meters_per_point(&self, point: Vec3, size: Vec2) -> Option<f32> {
        let camera = &self.camera;
        let depth = (point - camera.position).dot(camera.forward());
        let tall = self
            .height()
            .unwrap_or_else(|| 2.0 * depth * (camera.fov_y * 0.5).tan());
        (depth >= camera.near).then(|| tall / size.y)
    }

    fn matrix(&self, size: Vec2) -> Mat4 {
        self.camera.view_projection(size.x / size.y)
    }
}

/// How far past the near plane; negative before it. The depth is reversed.
fn before_near(clip: Vec4) -> f32 {
    clip.w - clip.z
}

fn to_picture(clip: Vec4, size: Vec2) -> Vec2 {
    // On the near plane `w` is the distance to it, which is never 0.
    let on_plane = Vec2::new(clip.x, -clip.y) / clip.w;
    (on_plane + 1.0) * 0.5 * size
}

#[cfg(test)]
mod tests {
    use quilha_engine::Action;

    use super::*;

    const SIZE: Vec2 = Vec2::new(800.0, 450.0);

    fn view() -> View {
        let camera = Camera {
            position: Vec3::new(3.0, 2.0, 4.0),
            ..Camera::default()
        };
        View {
            camera: camera.look_at(Vec3::ZERO),
            ..View::default()
        }
    }

    #[test]
    fn a_ray_goes_through_what_is_drawn_at_its_point() {
        let view = view();
        for at in [
            Vec2::new(0.0, 0.0),
            Vec2::new(400.0, 225.0),
            Vec2::new(790.0, 30.0),
        ] {
            let ray = view.ray(at, SIZE);
            let found = view.project(ray.origin + ray.direction * 7.0, SIZE);
            assert!(found.unwrap().abs_diff_eq(at, 0.01), "{at} {found:?}");
        }
        let center = view.project(Vec3::ZERO, SIZE).unwrap();
        assert!(center.abs_diff_eq(SIZE * 0.5, 0.01), "{center}");
        // Up in the world is up in the picture, where y grows down.
        assert!(view.project(Vec3::Y, SIZE).unwrap().y < center.y);
    }

    #[test]
    fn lines_are_cut_at_the_near_plane() {
        let view = view();
        let forward = view.camera.forward();
        let side = view.camera.right();
        let front = view.camera.position + forward * 5.0;
        let behind = view.camera.position - forward * 5.0 + side;
        assert_eq!(view.project(behind, SIZE), None);
        assert_eq!(view.line([behind, behind + side], SIZE), None);

        let [a, b] = view.line([front, behind], SIZE).unwrap();
        assert!(a.abs_diff_eq(SIZE * 0.5, 0.01), "{a}");
        // It leaves by the side it goes to, and does not turn over.
        assert!(b.is_finite() && b.x > a.x, "{b}");
        let [c, d] = view.line([behind, front], SIZE).unwrap();
        assert!(c.abs_diff_eq(b, 0.5) && d.abs_diff_eq(a, 0.01));
    }

    #[test]
    fn a_framed_box_fits_in_the_middle() {
        for aspect in [0.4, 1.0, 16.0 / 9.0] {
            let mut view = view();
            let (low, high) = (Vec3::new(10.0, 0.0, -3.0), Vec3::new(14.0, 2.0, 0.0));
            let (yaw, shot) = (view.camera.yaw, view.camera.shot);
            view.frame(low, high, aspect);
            assert_eq!(view.camera.yaw, yaw);
            assert_ne!(view.camera.shot, shot);
            let size = Vec2::new(400.0 * aspect, 400.0);
            let mut widest = 0.0_f32;
            for corner in 0..8 {
                let pick = |axis: usize| [low, high][corner >> axis & 1][axis];
                let at = view.project(Vec3::new(pick(0), pick(1), pick(2)), size);
                let from_center = (at.unwrap() / size * 2.0 - 1.0).abs().max_element();
                widest = widest.max(from_center);
            }
            assert!((0.2..1.0).contains(&widest), "{aspect}: {widest}");
        }
    }

    #[test]
    fn a_handle_keeps_its_size_at_any_distance() {
        let view = view();
        for distance in [1.0, 40.0] {
            let point = view.camera.position + view.camera.forward() * distance;
            let meters = view.meters_per_point(point, SIZE).unwrap() * 100.0;
            let end = view.project(point + view.camera.right() * meters, SIZE);
            assert!((end.unwrap().x - 500.0).abs() < 0.1);
        }
        assert_eq!(view.meters_per_point(Vec3::splat(9.0), SIZE), None);
    }

    #[test]
    fn a_flat_view_zooms_around_the_pointer_and_drags_what_it_shows() {
        let mut view = View::flat(Vec2::new(2.0, 1.0), 10.0);
        let middle = view.project(Vec3::new(2.0, 1.0, 0.0), SIZE).unwrap();
        assert!(middle.abs_diff_eq(SIZE * 0.5, 0.01), "{middle}");
        // Far or near, a thing has the same size.
        for z in [0.0, -500.0, 500.0] {
            let at = view.project(Vec3::new(2.0, 6.0, z), SIZE).unwrap();
            assert!(at.abs_diff_eq(Vec2::new(400.0, 0.0), 0.01), "{z}: {at}");
        }
        let at = Vec2::new(100.0, 350.0);
        let under = view.ray(at, SIZE).origin;
        view.zoom(0.5, at, SIZE);
        assert_eq!(view.height(), Some(5.0));
        assert!(view.ray(at, SIZE).origin.abs_diff_eq(under, 1e-4));
        assert!(view.ray(at, SIZE).direction.abs_diff_eq(Vec3::NEG_Z, 1e-6));
        view.pan(Vec2::new(30.0, -45.0), SIZE);
        let moved = view.project(under.truncate().extend(0.0), SIZE).unwrap();
        assert!(
            moved.abs_diff_eq(at + Vec2::new(30.0, -45.0), 0.01),
            "{moved}"
        );
        let meters = view.meters_per_point(Vec3::ZERO, SIZE).unwrap();
        assert!((meters - 5.0 / 450.0).abs() < 1e-7);
    }

    #[test]
    fn it_flies_like_the_free_camera() {
        let mut view = view();
        let start = view.camera.position;
        let forward = view.camera.forward();
        view.fly(&Input::default().with_held(Action::Forward), 0.5);
        let moved = view.camera.position - start;
        assert!(moved.abs_diff_eq(forward * 2.0, 1e-4), "{moved}");
    }
}
