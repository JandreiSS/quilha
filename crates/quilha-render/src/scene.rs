use glam::camera::rh::{proj::directx::perspective_infinite_reverse, view::look_to_mat4};
use glam::{Mat4, Vec3};

/// What to draw in a frame.
#[derive(Debug, Clone, Copy)]
pub enum View<'a> {
    /// The classic first triangle: the smallest check that the GPU works.
    Triangle,
    Scene(&'a Scene),
}

/// A 3D scene. Units are meters, `+Y` is up and colors are linear RGB.
///
/// The defaults include sun and sky, so a new scene is never black.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub camera: Camera,
    pub sun: Sun,
    pub sky: Sky,
    pub objects: Vec<Object>,
}

#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub position: Vec3,
    /// Rotation around `+Y` in radians. Zero looks towards `-Z`.
    pub yaw: f32,
    /// Vertical rotation in radians. Positive looks up.
    pub pitch: f32,
    /// Vertical field of view in radians.
    pub fov_y: f32,
    pub near: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 1.7, 5.0),
            yaw: 0.0,
            pitch: 0.0,
            fov_y: 60_f32.to_radians(),
            near: 0.05,
        }
    }
}

impl Camera {
    /// Turns the camera towards `target`.
    pub fn look_at(mut self, target: Vec3) -> Self {
        let direction = (target - self.position).normalize_or(Vec3::NEG_Z);
        self.yaw = (-direction.x).atan2(-direction.z);
        self.pitch = direction.y.asin();
        self
    }

    pub fn forward(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        Vec3::new(-sin_yaw * cos_pitch, sin_pitch, -cos_yaw * cos_pitch)
    }

    pub fn right(&self) -> Vec3 {
        Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin())
    }

    /// Infinite projection with reversed depth (1 near, 0 far), which keeps
    /// precision uniform over long distances. wgpu shares DirectX's clip space.
    pub(crate) fn view_projection(&self, aspect: f32) -> Mat4 {
        let up = self.right().cross(self.forward());
        let view = look_to_mat4(self.position, self.forward(), up);
        perspective_infinite_reverse(self.fov_y, aspect, self.near) * view
    }
}

/// A distant light, equally strong everywhere.
#[derive(Debug, Clone, Copy)]
pub struct Sun {
    /// Direction the light travels.
    pub direction: Vec3,
    pub color: Vec3,
}

impl Default for Sun {
    fn default() -> Self {
        Self {
            direction: Vec3::new(0.7, -1.0, -0.4),
            color: Vec3::new(4.4, 4.0, 3.4),
        }
    }
}

/// Sky gradient, also used as ambient light and distance haze.
#[derive(Debug, Clone, Copy)]
pub struct Sky {
    pub zenith: Vec3,
    pub horizon: Vec3,
    pub ground: Vec3,
}

impl Default for Sky {
    fn default() -> Self {
        Self {
            zenith: Vec3::new(0.05, 0.15, 0.42),
            horizon: Vec3::new(0.42, 0.55, 0.70),
            ground: Vec3::new(0.12, 0.11, 0.10),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Object {
    pub shape: Shape,
    pub transform: Mat4,
    pub material: Material,
}

/// Built-in shapes, one unit wide and centered at the origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Cube,
    Sphere,
    /// Horizontal square facing `+Y`.
    Plane,
}

#[derive(Debug, Clone, Copy)]
pub struct Material {
    pub color: Vec3,
    /// 0 is a mirror-like highlight, 1 is fully matte.
    pub roughness: f32,
    /// Draws a one-meter grid in world space, useful as a ruler on floors.
    pub grid: bool,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            color: Vec3::splat(0.6),
            roughness: 0.6,
            grid: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_at_points_forward_to_the_target() {
        let target = Vec3::new(-3.0, 0.5, 2.0);
        let camera = Camera::default().look_at(target);
        let expected = (target - camera.position).normalize();
        assert!(camera.forward().abs_diff_eq(expected, 1e-5));
    }

    #[test]
    fn projection_centers_the_target_with_reversed_depth() {
        let camera = Camera::default().look_at(Vec3::ZERO);
        let matrix = camera.view_projection(16.0 / 9.0);
        let near = matrix.project_point3(camera.position + camera.forward());
        let far = matrix.project_point3(camera.position + camera.forward() * 100.0);
        assert!(near.truncate().length() < 1e-4);
        assert!(0.0 < far.z && far.z < near.z && near.z < 1.0);
    }

    #[test]
    fn right_side_appears_on_the_right() {
        let camera = Camera::default().look_at(Vec3::new(4.0, 0.0, -1.0));
        let point = camera.position + camera.forward() * 3.0 + camera.right();
        assert!(camera.view_projection(1.0).project_point3(point).x > 0.0);
    }
}
