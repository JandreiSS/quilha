//! What a ray hits first.
//!
//! Only what is drawn can be hit: the back of a surface is not, unless its
//! material has two sides. That is how one clicks through the walls of a room
//! seen from outside.

use glam::{DMat4, DVec2, DVec3, Mat4, Vec3};
use quilha_assets::{Model, Primitive};
use quilha_render::Pose;

use super::Shape;
use crate::rest_poses;

/// Goes on forever from `origin`. The length of `direction` does not matter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

/// A ray in the space of a thing. Its steps are still meters of the world. In
/// `f64`, as something tiny makes it start very far.
struct LocalRay {
    origin: DVec3,
    direction: DVec3,
}

impl LocalRay {
    /// `None` if there is no such ray: `matrix` flattens the thing, or something
    /// is not a number.
    fn new(ray: &Ray, matrix: DMat4) -> Option<Self> {
        let direction = ray.direction.as_dvec3().try_normalize()?;
        let inverse = matrix.inverse();
        let local = Self {
            origin: inverse.transform_point3(ray.origin.as_dvec3()),
            direction: inverse.transform_vector3(direction),
        };
        (local.origin.is_finite() && local.direction.is_finite()).then_some(local)
    }

    /// Where it enters and leaves a box, which may be behind it.
    fn cross_box(&self, low: DVec3, high: DVec3) -> Option<(f64, f64)> {
        let (mut enter, mut leave) = (f64::NEG_INFINITY, f64::INFINITY);
        for axis in 0..3 {
            let (from, along) = (self.origin[axis], self.direction[axis]);
            if along == 0.0 {
                // Dividing would not give a number.
                if from < low[axis] || from > high[axis] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((low[axis] - from) / along, (high[axis] - from) / along);
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
        (enter <= leave).then_some((enter, leave))
    }

    /// Where it goes through a counterclockwise triangle (Moller-Trumbore). From
    /// behind, only if it has `two_sides`.
    fn cross_triangle(&self, [a, b, c]: [DVec3; 3], two_sides: bool) -> Option<f64> {
        let (ab, ac) = (b - a, c - a);
        let across = self.direction.cross(ac);
        let facing = ab.dot(across);
        // Also when it has no area, or the ray is along it.
        if facing == 0.0 || (facing < 0.0 && !two_sides) {
            return None;
        }
        let from = self.origin - a;
        let u = from.dot(across) / facing;
        let around = from.cross(ab);
        let v = self.direction.dot(around) / facing;
        let distance = ac.dot(around) / facing;
        // Written so that what is not a number fails.
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && distance >= 0.0 && distance.is_finite())
            .then_some(distance)
    }
}

/// Smallest and largest corner of a shape.
pub(super) fn shape_bounds(shape: Shape) -> (Vec3, Vec3) {
    let half = match shape {
        Shape::Cube | Shape::Sphere => Vec3::splat(0.5),
        Shape::Plane => Vec3::new(0.5, 0.0, 0.5),
    };
    (-half, half)
}

/// Meters to a shape placed by `matrix`.
pub(super) fn hit_shape(ray: &Ray, matrix: Mat4, shape: Shape) -> Option<f64> {
    let ray = LocalRay::new(ray, matrix.as_dmat4())?;
    let distance = match shape {
        Shape::Cube => {
            let half = DVec3::splat(0.5);
            ray.cross_box(-half, half)?.0
        }
        Shape::Sphere => {
            let squared = ray.direction.length_squared();
            let middle = -ray.origin.dot(ray.direction) / squared;
            // From the closest point, which loses no precision far away.
            let closest = ray.origin + ray.direction * middle;
            let inside = 0.25 - closest.length_squared();
            if inside < 0.0 {
                return None;
            }
            middle - (inside / squared).sqrt()
        }
        Shape::Plane => {
            if ray.direction.y >= 0.0 {
                return None;
            }
            let distance = -ray.origin.y / ray.direction.y;
            let point = ray.origin + ray.direction * distance;
            if point.x.abs().max(point.z.abs()) > 0.5 {
                return None;
            }
            distance
        }
    };
    (distance >= 0.0 && distance.is_finite()).then_some(distance)
}

/// Meters to the square of side 1 that `matrix` places in its XY plane, seen
/// from either side, and where on it. The Z of `matrix` does not matter, so it
/// may be flat.
pub(super) fn hit_square(ray: &Ray, matrix: Mat4) -> Option<(f64, DVec2)> {
    let matrix = matrix.as_dmat4();
    let (x, y) = (matrix.x_axis.truncate(), matrix.y_axis.truncate());
    let across = x.cross(y).try_normalize()?;
    let square = DMat4::from_cols(
        matrix.x_axis,
        matrix.y_axis,
        across.extend(0.0),
        matrix.w_axis,
    );
    let ray = LocalRay::new(ray, square)?;
    let distance = -ray.origin.z / ray.direction.z;
    // Not finite if the ray runs along the plane.
    if !(distance >= 0.0 && distance.is_finite()) {
        return None;
    }
    let point = (ray.origin + ray.direction * distance).truncate();
    (point.abs().max_element() <= 0.5).then_some((distance, point))
}

/// What is worked out once about a model, so that rays pass by it quickly.
pub(super) struct Hull {
    /// Around the whole model at rest.
    pub bounds: Option<(Vec3, Vec3)>,
    /// Around each primitive, as modeled.
    boxes: Vec<(DVec3, DVec3)>,
    /// Of each skin, at rest.
    poses: Vec<Pose>,
}

impl Hull {
    pub fn of(model: &Model) -> Self {
        let around = |primitive: &Primitive| {
            let points = primitive.positions.iter().map(|point| point.as_dvec3());
            points.fold(
                (DVec3::INFINITY, DVec3::NEG_INFINITY),
                |(low, high), point| (low.min(point), high.max(point)),
            )
        };
        Self {
            bounds: model.bounds(),
            boxes: model.primitives.iter().map(around).collect(),
            poses: rest_poses(model),
        }
    }
}

/// Meters to a model placed by `matrix`, with its skins at rest. The holes of a
/// texture count as solid.
pub(super) fn hit_model(ray: &Ray, matrix: Mat4, model: &Model, hull: &Hull) -> Option<f64> {
    let mut nearest: Option<f64> = None;
    for instance in &model.instances {
        let place = matrix.as_dmat4() * instance.transform.as_dmat4();
        let Some(ray) = LocalRay::new(ray, place) else {
            continue;
        };
        let primitive = &model.primitives[instance.primitive];
        let pose = instance.skin.and_then(|skin| hull.poses.get(skin));
        if pose.is_none() {
            let (low, high) = hull.boxes[instance.primitive];
            // A flat box would lose hits to rounding.
            let margin = DVec3::splat((high - low).max_element() * 1e-6);
            let Some((enter, leave)) = ray.cross_box(low - margin, high + margin) else {
                continue;
            };
            if leave < 0.0 || nearest.is_some_and(|nearest| enter > nearest) {
                continue;
            }
        }
        let bent: Option<Vec<Vec3>> = pose.map(|pose| bend(primitive, pose));
        let points = bent.as_ref().unwrap_or(&primitive.positions);
        let two_sides = model.materials[instance.material].double_sided;
        let (triangles, _) = primitive.indices.as_chunks::<3>();
        for triangle in triangles {
            let corners = triangle.map(|index| points[index as usize].as_dvec3());
            if let Some(distance) = ray.cross_triangle(corners, two_sides)
                && nearest.is_none_or(|nearest| distance < nearest)
            {
                nearest = Some(distance);
            }
        }
    }
    nearest
}

/// Where the joints of `pose` take the vertices.
fn bend(primitive: &Primitive, pose: &Pose) -> Vec<Vec3> {
    let vertices = primitive.positions.iter().zip(&primitive.influences);
    vertices
        .map(|(&position, influence)| {
            let pulls = influence.joints.iter().zip(influence.weights);
            pulls
                .map(|(&joint, weight)| {
                    pose.joints[usize::from(joint)].transform_point3(position) * weight
                })
                .sum()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use glam::Vec2;
    use quilha_assets::{Instance, Material, Vec4, parse_gltf};

    use super::*;
    use crate::animation::tests::figure;

    fn ray(origin: [f32; 3], direction: [f32; 3]) -> Ray {
        Ray {
            origin: Vec3::from_array(origin),
            direction: Vec3::from_array(direction),
        }
    }

    fn near(actual: Option<f64>, expected: f64) {
        let close = actual.is_some_and(|actual| (actual - expected).abs() < 1e-4);
        assert!(close, "{actual:?}, not {expected}");
    }

    /// A square on the ground, 1 m wide, facing up, and a triangle without area.
    fn square(double_sided: bool) -> Model {
        Model {
            instances: vec![Instance {
                name: None,
                primitive: 0,
                material: 0,
                transform: Mat4::IDENTITY,
                skin: None,
            }],
            primitives: vec![Primitive {
                positions: [(-0.5, -0.5), (-0.5, 0.5), (0.5, 0.5), (0.5, -0.5)]
                    .map(|(x, z)| Vec3::new(x, 0.0, z))
                    .to_vec(),
                normals: vec![Vec3::ZERO; 4],
                uvs: vec![Vec2::ZERO; 4],
                influences: Vec::new(),
                indices: vec![0, 0, 1, 0, 1, 2, 0, 2, 3],
            }],
            materials: vec![Material {
                name: None,
                base_color: Vec4::ONE,
                base_color_texture: None,
                metallic: 0.0,
                roughness: 1.0,
                metallic_roughness_texture: None,
                normal_texture: None,
                normal_scale: 1.0,
                emissive: Vec3::ZERO,
                emissive_texture: None,
                alpha_cutoff: None,
                double_sided,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn shapes_are_hit_where_they_are_drawn() {
        let still = Mat4::IDENTITY;
        // The length of the direction does not count.
        let down = |x: f32| ray([x, 5.0, 0.0], [0.0, -3.0, 0.0]);
        near(hit_shape(&down(0.4), still, Shape::Cube), 4.5);
        near(hit_shape(&down(0.4), still, Shape::Sphere), 4.7);
        near(hit_shape(&down(0.4), still, Shape::Plane), 5.0);
        for shape in [Shape::Cube, Shape::Sphere, Shape::Plane] {
            assert_eq!(hit_shape(&down(0.6), still, shape), None);
            // Behind the start.
            let away = ray([0.0, 5.0, 0.0], [0.0, 1.0, 0.0]);
            assert_eq!(hit_shape(&away, still, shape), None);
            // From inside or from below, nothing is seen.
            let inside = ray([0.0, -0.1, 0.0], [0.0, 1.0, 0.0]);
            assert_eq!(hit_shape(&inside, still, shape), None);
        }
        // Along a face, where a division by zero is close.
        near(
            hit_shape(&ray([5.0, 0.5, 0.0], [-1.0, 0.0, 0.0]), still, Shape::Cube),
            4.5,
        );
        let along = ray([5.0, 0.0, 0.0], [-1.0, 0.0, 0.0]);
        assert_eq!(hit_shape(&along, still, Shape::Plane), None);
    }

    #[test]
    fn distances_are_meters_of_the_world_whatever_the_scale() {
        let down = ray([0.0, 5.0, 0.0], [0.0, -1.0, 0.0]);
        let scaled = |x, y, z| Mat4::from_scale(Vec3::new(x, y, z));
        near(hit_shape(&down, scaled(1.0, 4.0, 1.0), Shape::Cube), 3.0);
        near(hit_shape(&down, scaled(9.0, 4.0, 1.0), Shape::Sphere), 3.0);
        near(
            hit_shape(&down, scaled(1e-4, 1e-4, 1e-4), Shape::Sphere),
            5.0,
        );
        // Mirrored, which keeps the top of a plane up.
        near(hit_shape(&down, scaled(-2.0, 1.0, 1.0), Shape::Plane), 5.0);
        near(hit_shape(&down, scaled(-2.0, 2.0, 1.0), Shape::Cube), 4.0);
        assert_eq!(hit_shape(&down, scaled(1.0, -1.0, 1.0), Shape::Plane), None);
    }

    #[test]
    fn what_has_no_size_or_is_not_a_number_is_not_hit() {
        let down = ray([0.0, 5.0, 0.0], [0.0, -1.0, 0.0]);
        let (model, hull) = (square(true), Hull::of(&square(true)));
        let places = [
            Mat4::ZERO,
            Mat4::from_scale(Vec3::new(1.0, 0.0, 1.0)),
            Mat4::from_scale(Vec3::NAN),
            Mat4::from_translation(Vec3::INFINITY),
        ];
        let rays = [
            ray([0.0, 5.0, 0.0], [0.0; 3]),
            ray([0.0, 5.0, 0.0], [f32::NAN, -1.0, 0.0]),
            ray([f32::INFINITY, 5.0, 0.0], [0.0, -1.0, 0.0]),
        ];
        let places = places.map(|place| (down, place));
        for (ray, place) in places
            .into_iter()
            .chain(rays.map(|ray| (ray, Mat4::IDENTITY)))
        {
            for shape in [Shape::Cube, Shape::Sphere, Shape::Plane] {
                assert_eq!(hit_shape(&ray, place, shape), None, "{ray:?} {place}");
            }
            assert_eq!(hit_model(&ray, place, &model, &hull), None);
        }
    }

    #[test]
    fn a_thin_model_is_hit_from_the_sides_it_has() {
        for two_sides in [false, true] {
            let model = square(two_sides);
            let hull = Hull::of(&model);
            for place in [
                Mat4::IDENTITY,
                Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)),
                Mat4::from_rotation_y(0.3),
            ] {
                // The first one is on the diagonal that two triangles share.
                for x in [0.0, 0.2] {
                    let down = ray([x, 5.0, 0.0], [0.0, -1.0, 0.0]);
                    near(hit_model(&down, place, &model, &hull), 5.0);
                    let up = ray([x, -5.0, 0.0], [0.0, 1.0, 0.0]);
                    let below = hit_model(&up, place, &model, &hull);
                    assert_eq!(below.is_some(), two_sides, "{place}");
                }
                let beside = ray([0.9, 5.0, 0.0], [0.0, -1.0, 0.0]);
                assert_eq!(hit_model(&beside, place, &model, &hull), None);
            }
        }
    }

    #[test]
    fn a_skinned_model_is_hit_where_it_rests() {
        // Its skeleton stands 0.25 m to the side of where it was modeled.
        let model = parse_gltf(&figure(None), None).unwrap();
        let hull = Hull::of(&model);
        let hit = |x: f32| {
            let ahead = ray([x, 1.5, 5.0], [0.0, 0.0, -1.0]);
            hit_model(&ahead, Mat4::IDENTITY, &model, &hull)
        };
        near(hit(0.7), 5.0);
        near(hit(-0.2), 5.0);
        assert_eq!(hit(-0.4), None);
    }
}
