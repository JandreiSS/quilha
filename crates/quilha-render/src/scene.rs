use glam::camera::rh::proj::directx::{orthographic, perspective_infinite_reverse};
use glam::camera::rh::view::look_to_mat4;
use glam::{Mat4, Vec3, Vec4};

use crate::{LightHandle, LightVolume, MaterialHandle, MeshHandle, Overlay, Sprite};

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
#[derive(Debug, Clone)]
pub struct Scene {
    pub camera: Camera,
    pub sun: Sun,
    pub sky: Sky,
    pub objects: Vec<Object>,
    /// Loaded meshes, drawn along with `objects`.
    pub meshes: Vec<MeshInstance>,
    /// How the skinned ones of `meshes` are bent.
    pub poses: Vec<Pose>,
    /// Lamps. The first 256 in view are drawn; those with values that are not
    /// finite, or without range or direction, are not.
    pub lights: Vec<Light>,
    /// Meters at which the horizon color covers about two thirds of a surface.
    /// Raise it for large scenes; infinity turns the haze off.
    pub haze_distance: f32,
    pub effects: Effects,
    /// Replaces the haze while present.
    pub fog: Option<Fog>,
    /// Light worked out ahead of time. `None` lights everything from the sky.
    pub light: Option<LightHandle>,
    /// Where [`Lighting::Traced`](crate::Lighting::Traced) keeps a grid of probes
    /// for the light that bounces many times. Without one, it bounces less. Other
    /// lightings do not use it.
    pub volume: Option<LightVolume>,
    /// Flat images in front of all of the above, in the exact colors of their
    /// files.
    pub sprites: Vec<Sprite>,
    /// Linear RGB, from 0 to 1. When set, only this color, `sprites` and
    /// `overlay` are drawn: for a scene that is only 2D.
    pub backdrop: Option<Vec3>,
    /// Text and boxes in front of everything.
    pub overlay: Overlay,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            sun: Sun::default(),
            sky: Sky::default(),
            objects: Vec::new(),
            meshes: Vec::new(),
            poses: Vec::new(),
            lights: Vec::new(),
            haze_distance: 90.0,
            effects: Effects::default(),
            fog: None,
            light: None,
            volume: None,
            sprites: Vec::new(),
            backdrop: None,
            overlay: Overlay::default(),
        }
    }
}

/// What the renderer adds to the light it works out for each surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Effects {
    /// Darkens corners and creases, where less light from around arrives.
    pub ambient_occlusion: bool,
    /// Shows on smooth surfaces what is elsewhere in the picture.
    pub reflections: bool,
    /// Part of the picture spread around bright things, 0 to 1.
    pub bloom: f32,
}

impl Effects {
    pub const NONE: Self = Self {
        ambient_occlusion: false,
        reflections: false,
        bloom: 0.0,
    };
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            ambient_occlusion: true,
            reflections: true,
            bloom: 0.04,
        }
    }
}

/// Air that glows where light crosses it and hides what is far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fog {
    pub color: Vec3,
    /// Part of the light lost per meter.
    pub density: f32,
    /// From -1 to 1: above 0, light goes mostly forward, so the fog is brighter
    /// around lamps; at 0, it goes evenly in every direction.
    pub anisotropy: f32,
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
    /// Distance where drawing starts.
    pub near: f32,
    pub projection: Projection,
    /// Brightness of the picture in EV: each unit up doubles the light, and
    /// each unit down halves it.
    pub exposure: f32,
    /// A different number tells that the picture does not continue the last
    /// one, as when changing to another camera.
    pub shot: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Projection {
    /// Distant things look smaller, according to [`Camera::fov_y`].
    #[default]
    Perspective,
    /// Things keep their size at any distance. The sky still uses
    /// [`Camera::fov_y`].
    Orthographic {
        /// Meters that fit vertically in the image. Must be positive.
        height: f32,
        /// Distance where drawing ends. Must be greater than [`Camera::near`].
        far: f32,
    },
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 1.7, 5.0),
            yaw: 0.0,
            pitch: 0.0,
            fov_y: 60_f32.to_radians(),
            near: 0.05,
            projection: Projection::Perspective,
            exposure: 0.0,
            shot: 0,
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

    /// From the world to clip space, for a picture `aspect` times as wide as it
    /// is tall.
    ///
    /// Reversed depth (1 near, 0 far) keeps the precision of the infinite
    /// perspective uniform over long distances. wgpu shares DirectX's clip space.
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let projection = match self.projection {
            Projection::Perspective => perspective_infinite_reverse(self.fov_y, aspect, self.near),
            Projection::Orthographic { height, far } => {
                let y = height * 0.5;
                let x = y * aspect;
                // Swapping near and far reverses the depth.
                orthographic(-x, x, -y, y, far, self.near)
            }
        };
        projection * self.view()
    }

    /// From the world to the right, up and back of the camera.
    pub(crate) fn view(&self) -> Mat4 {
        let up = self.right().cross(self.forward());
        look_to_mat4(self.position, self.forward(), up)
    }

    /// `lens` and `depth_range` of `common.wgsl`.
    pub(crate) fn lens(&self, aspect: f32) -> [Vec4; 2] {
        match self.projection {
            Projection::Perspective => {
                let y = (self.fov_y * 0.5).tan();
                [
                    Vec4::new(y * aspect, y, 1.0, 0.0),
                    Vec4::new(self.near, 0.0, 0.0, 1.0),
                ]
            }
            Projection::Orthographic { height, far } => {
                let y = height * 0.5;
                [
                    Vec4::new(y * aspect, y, 0.0, 0.0),
                    Vec4::new(far, self.near - far, 1.0, 0.0),
                ]
            }
        }
    }
}

/// A distant light, equally strong everywhere.
#[derive(Debug, Clone, Copy)]
pub struct Sun {
    /// Direction the light travels.
    pub direction: Vec3,
    pub color: Vec3,
    /// Meters from the camera with shadows; 0 turns them off. The shorter, the
    /// sharper they are.
    pub shadow_distance: f32,
}

impl Default for Sun {
    fn default() -> Self {
        Self {
            direction: Vec3::new(0.7, -1.0, -0.4),
            color: Vec3::new(7.0, 6.4, 5.5),
            shadow_distance: 60.0,
        }
    }
}

impl Sun {
    /// Straight up if there is no direction.
    pub(crate) fn to_sun(self) -> Vec3 {
        (-self.direction).normalize_or(Vec3::Y)
    }
}

/// A lamp: light that comes from a point and fades with the square of the
/// distance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    pub position: Vec3,
    /// Irradiance at one meter, in the same unit as [`Sun::color`].
    pub color: Vec3,
    /// Meters at which the light has faded to nothing.
    pub range: f32,
    pub kind: LightKind,
    /// A spot takes 1 shadow map and a point light 6, out of 16 for the lights
    /// in view. Those that come after, in the order of the scene, shine without
    /// shadows.
    pub shadows: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LightKind {
    /// Shines in every direction.
    Point,
    /// Shines in a cone. Angles are in radians from its axis.
    Spot {
        /// Direction the light travels.
        direction: Vec3,
        /// Full strength inside of it.
        inner_angle: f32,
        /// No light outside of it.
        outer_angle: f32,
    },
}

/// Sky gradient, also used as light from all around, reflections and distance
/// haze.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sky {
    pub zenith: Vec3,
    pub horizon: Vec3,
    pub ground: Vec3,
}

impl Default for Sky {
    fn default() -> Self {
        Self {
            zenith: Vec3::new(0.11, 0.21, 0.42),
            horizon: Vec3::new(0.42, 0.55, 0.70),
            ground: Vec3::new(0.12, 0.11, 0.10),
        }
    }
}

/// One appearance of a loaded mesh. Its handles must come from the renderer
/// that draws the scene; others are left out of the image.
#[derive(Debug, Clone, Copy)]
pub struct MeshInstance {
    pub mesh: MeshHandle,
    pub material: MaterialHandle,
    pub transform: Mat4,
    /// Tells it apart from one frame to the next. 0 for what never moves.
    pub key: u64,
    /// Index in [`Scene::poses`]. Only bends meshes of
    /// [`Renderer::add_skinned_mesh`](crate::Renderer::add_skinned_mesh), which
    /// appear as modeled without it.
    pub pose: Option<usize>,
    pub sight: Sight,
}

/// Who sees a thing of the scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Sight {
    #[default]
    All,
    /// Only the camera: it casts no shadow, and no ray finds it.
    Camera,
    /// All but the camera: its shadow falls, and mirrors of traced light show it.
    /// With [`Sight::Camera`], the camera and the rest see different things, as
    /// the body of whoever looks without its head.
    Others,
}

/// Where the joints of a skinned mesh are. Many meshes can share one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pose {
    /// Tells it apart from one frame to the next. 0 for what never moves.
    pub key: u64,
    /// For each joint, what takes a vertex from where it was modeled to where
    /// the joint puts it, before [`MeshInstance::transform`].
    pub joints: Vec<Mat4>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Object {
    pub shape: Shape,
    pub transform: Mat4,
    pub material: Material,
    /// Tells it apart from one frame to the next. 0 for what never moves.
    pub key: u64,
    pub sight: Sight,
}

/// Built-in shapes, one unit wide and centered at the origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Shape {
    #[default]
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
    /// 0 is plastic, wood or stone; 1 is bare metal, whose color is the one of
    /// its reflections.
    pub metallic: f32,
    /// Light the surface gives off by itself.
    pub emissive: Vec3,
    /// Draws a one-meter grid in world space, useful as a ruler on floors.
    pub grid: bool,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            color: Vec3::splat(0.6),
            roughness: 0.6,
            metallic: 0.0,
            emissive: Vec3::ZERO,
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
    fn orthographic_covers_its_height_with_reversed_depth() {
        let (height, far) = (6.0, 40.0);
        let camera = Camera {
            near: 0.5,
            projection: Projection::Orthographic { height, far },
            ..Camera::default().look_at(Vec3::new(3.0, 0.0, -2.0))
        };
        let up = camera.right().cross(camera.forward());
        let matrix = camera.view_projection(2.0);
        let project = |distance: f32, x: f32, y: f32| {
            let center = camera.position + camera.forward() * distance;
            matrix.project_point3(center + camera.right() * x + up * y)
        };
        for (distance, depth) in [(0.5, 1.0), (far, 0.0)] {
            // The same corner at any distance: the size does not change.
            let corner = project(distance, height, height / 2.0);
            let expected = Vec3::new(1.0, 1.0, depth);
            assert!(corner.abs_diff_eq(expected, 1e-4), "{corner}");
        }
        assert!(project(1.0, 0.0, 0.0).z > project(2.0, 0.0, 0.0).z);
    }

    #[test]
    fn right_side_appears_on_the_right() {
        let camera = Camera::default().look_at(Vec3::new(4.0, 0.0, -1.0));
        let point = camera.position + camera.forward() * 3.0 + camera.right();
        assert!(camera.view_projection(1.0).project_point3(point).x > 0.0);
    }
}
