//! Boxes around meshes, to skip what a camera or a light does not see.

use glam::{Mat4, Vec3};

/// A box aligned with the axes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    /// Contains nothing.
    pub const EMPTY: Self = Self {
        min: Vec3::INFINITY,
        max: Vec3::NEG_INFINITY,
    };

    pub fn around(points: impl IntoIterator<Item = Vec3>) -> Self {
        points.into_iter().fold(Self::EMPTY, |bounds, point| Self {
            min: bounds.min.min(point),
            max: bounds.max.max(point),
        })
    }

    pub fn corners(&self) -> [Vec3; 8] {
        std::array::from_fn(|corner| {
            let pick = |axis: usize| {
                if corner >> axis & 1 == 0 {
                    self.min[axis]
                } else {
                    self.max[axis]
                }
            };
            Vec3::new(pick(0), pick(1), pick(2))
        })
    }

    /// The box around this one after `matrix`, which may not have perspective.
    pub fn transformed(&self, matrix: &Mat4) -> Self {
        Self::around(self.corners().map(|corner| matrix.transform_point3(corner)))
    }

    pub fn join(&self, other: &Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub fn is_finite(&self) -> bool {
        self.min.is_finite() && self.max.is_finite()
    }
}

/// Whether any part of `bounds` may appear in the picture. `matrix` takes it to
/// clip space. When in doubt, as with numbers that are not finite, it may.
pub(crate) fn visible(matrix: &Mat4, bounds: &Aabb) -> bool {
    let corners = bounds.corners().map(|corner| *matrix * corner.extend(1.0));
    // A box is out of view when all of it is beyond the same side.
    let is_beyond = |outside: fn(glam::Vec4) -> bool| corners.into_iter().all(outside);
    !(is_beyond(|p| p.x < -p.w)
        || is_beyond(|p| p.x > p.w)
        || is_beyond(|p| p.y < -p.w)
        || is_beyond(|p| p.y > p.w)
        || is_beyond(|p| p.z < 0.0)
        || is_beyond(|p| p.z > p.w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Projection};

    const UNIT: Aabb = Aabb {
        min: Vec3::splat(-0.5),
        max: Vec3::splat(0.5),
    };

    #[test]
    fn boxes_follow_their_transform() {
        let turned = Mat4::from_translation(Vec3::X * 3.0) * Mat4::from_rotation_y(0.7);
        let bounds = UNIT.transformed(&turned);
        let half = 0.5 * (0.7_f32.cos() + 0.7_f32.sin());
        assert!(
            bounds
                .max
                .abs_diff_eq(Vec3::new(3.0 + half, 0.5, half), 1e-5)
        );
        assert!(
            bounds
                .min
                .abs_diff_eq(Vec3::new(3.0 - half, -0.5, -half), 1e-5)
        );
        assert_eq!(Aabb::EMPTY.join(&UNIT), UNIT);
        assert!(!Aabb::EMPTY.is_finite() && UNIT.is_finite());
    }

    #[test]
    fn only_boxes_in_view_are_visible() {
        let camera = Camera {
            position: Vec3::ZERO,
            fov_y: 90_f32.to_radians(),
            ..Default::default()
        };
        let flat = Camera {
            projection: Projection::Orthographic {
                height: 20.0,
                far: 50.0,
            },
            ..camera
        };
        // At 10 m, both cameras see 10 m to each side.
        for camera in [camera, flat] {
            let is_visible = |x: f32, y: f32, z: f32| {
                let place = Mat4::from_translation(Vec3::new(x, y, z));
                visible(&(camera.view_projection(1.0) * place), &UNIT)
            };
            assert!(is_visible(0.0, 0.0, -10.0));
            for side in [-1.0, 1.0] {
                assert!(is_visible(side * 9.9, 0.0, -10.0) && is_visible(0.0, side * 9.9, -10.0));
                assert!(!is_visible(side * 11.2, 0.0, -10.0));
                assert!(!is_visible(0.0, side * 11.2, -10.0));
            }
            assert!(is_visible(0.0, 0.0, 0.0), "around the camera");
            assert!(!is_visible(0.0, 0.0, 1.0), "behind");
            assert!(is_visible(f32::NAN, 0.0, 0.0), "unknown");
        }
        let far = Mat4::from_translation(Vec3::NEG_Z * 60.0);
        assert!(visible(&(camera.view_projection(1.0) * far), &UNIT));
        assert!(!visible(&(flat.view_projection(1.0) * far), &UNIT));
    }
}
