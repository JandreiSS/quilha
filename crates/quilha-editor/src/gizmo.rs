//! Moving, turning and scaling with the mouse, as math on a [`Transform`].
//!
//! The numbers of a `Transform` are relative to the parent, so each handle
//! changes as few of them as possible: moving follows the axes of the parent, and
//! each ring turns one of the three angles. That is why nothing has to be taken
//! apart again, and what is snapped is a number that a person would write.

use std::array;
use std::f64::consts::TAU;

use quilha_engine::glam::{DMat4, DQuat, DVec3, EulerRot, Mat4, Vec2, Vec3};
use quilha_engine::scene::{ComponentKind, EntityRecord, Ray, Transform, schema};

use crate::view::View;

/// How long the handles are in the picture, in points.
const LENGTH: f32 = 90.0;
/// How close to a handle the mouse takes it, in points.
const REACH: f32 = 8.0;
/// Where the squares that move along two axes start and end.
const SQUARE: [f64; 2] = [0.3, 0.5];
/// Half the side of the square that scales everything.
const CENTER: f64 = 0.12;
const RING_PARTS: usize = 64;
/// Below it, a ring is seen from its edge, and is pulled instead of followed.
const EDGE: f64 = 0.3;
/// Farther than this from the start, in meters, the mouse is near the horizon.
const FARTHEST: f64 = 10_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Move,
    Turn,
    Scale,
}

/// What the mouse takes. The numbers are axes: 0 is X, 1 is Y and 2 is Z.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    /// Along or around one axis.
    Axis(usize),
    /// Along the two other axes.
    Plane(usize),
    /// In every direction.
    All,
}

/// The steps that values are rounded to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Snap {
    pub meters: f64,
    pub degrees: f64,
    pub scale: f64,
}

impl Default for Snap {
    fn default() -> Self {
        Self {
            meters: 0.25,
            degrees: 15.0,
            scale: 0.1,
        }
    }
}

impl Snap {
    /// Rounds a position to the grid.
    pub fn place(&self, point: Vec3) -> Vec3 {
        Vec3::from_array(point.to_array().map(|v| step(f64::from(v), self.meters)))
    }
}

/// Which angles an entity can have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turns {
    /// Around X, Y and Z.
    axes: [bool; 3],
    /// Up to straight up and down.
    level: bool,
}

impl Turns {
    /// Only what validation accepts for `entity`.
    pub fn of(entity: &EntityRecord) -> Self {
        let camera = entity.component(ComponentKind::Camera).is_some();
        let walker = entity.component(ComponentKind::Walker).is_some();
        Self {
            axes: [!walker, true, !walker && !camera],
            level: camera,
        }
    }
}

/// The handles of an entity, as seen now.
#[derive(Debug, Clone)]
pub struct Gizmo {
    tool: Tool,
    transform: Transform,
    turns: Turns,
    /// From the parent to the world.
    parent: DMat4,
    /// Of the entity, in the world.
    center: DVec3,
    /// Length of the handles in meters.
    size: f64,
    /// Of the camera, in the world.
    right: DVec3,
    up: DVec3,
    /// From the camera to the entity.
    look: DVec3,
}

impl Gizmo {
    /// `parent` goes from the parent to the world. `None` if the entity is behind
    /// the camera, or its parent flattens everything.
    pub fn new(
        tool: Tool,
        transform: &Transform,
        parent: Mat4,
        turns: Turns,
        view: &View,
        viewport: Vec2,
    ) -> Option<Self> {
        let parent = parent.as_dmat4();
        if !parent.inverse().is_finite() {
            return None;
        }
        let center = parent.transform_point3(wide(transform.position));
        let meters = view.meters_per_point(center.as_vec3(), viewport)?;
        let camera = &view.camera;
        Some(Self {
            tool,
            transform: transform.clone(),
            turns,
            parent,
            center,
            size: f64::from(meters * LENGTH),
            right: camera.right().as_dvec3(),
            up: camera.right().cross(camera.forward()).as_dvec3(),
            look: (center - camera.position.as_dvec3()).normalize_or_zero(),
        })
    }

    /// The lines of each handle, in the world. A handle that cannot be pulled
    /// from here is left out. The ones to look at first come first.
    pub fn handles(&self) -> Vec<(Handle, Vec<[Vec3; 2]>)> {
        let mut handles = Vec::new();
        if self.tool == Tool::Scale {
            let (right, up) = (self.right * CENTER, self.up * CENTER);
            let corners = [right + up, up - right, -right - up, right - up];
            handles.push((Handle::All, self.outline(&corners)));
        }
        for axis in 0..3 {
            if self.tool != Tool::Move {
                break;
            }
            let [u, v] = others(axis).map(|other| self.direction(other));
            if u.cross(v).normalize_or_zero().dot(self.look).abs() < 0.15 {
                continue;
            }
            let [near, far] = SQUARE;
            let corners = [
                u * near + v * near,
                u * far + v * near,
                u * far + v * far,
                u * near + v * far,
            ];
            handles.push((Handle::Plane(axis), self.outline(&corners)));
        }
        for axis in 0..3 {
            let lines = if self.tool == Tool::Turn {
                if !self.turns.axes[axis] {
                    continue;
                }
                self.ring(axis)
            } else {
                let direction = self.direction(axis);
                if direction.dot(self.look).abs() > 0.995 {
                    continue;
                }
                let end = self.center + direction * self.size;
                vec![[self.center.as_vec3(), end.as_vec3()]]
            };
            handles.push((Handle::Axis(axis), lines));
        }
        handles
    }

    /// The handle under the mouse.
    pub fn handle_at(&self, view: &View, viewport: Vec2, cursor: Vec2) -> Option<Handle> {
        let mut nearest: Option<(Handle, f32)> = None;
        for (handle, lines) in self.handles() {
            let lines: Vec<[Vec2; 2]> = lines
                .into_iter()
                .filter_map(|line| view.line(line, viewport))
                .collect();
            let filled = !matches!(handle, Handle::Axis(_));
            let distance = if filled && is_inside(&lines, cursor) {
                0.0
            } else {
                let distances = lines.iter().map(|&line| distance_to(line, cursor));
                distances.fold(f32::INFINITY, f32::min)
            };
            if distance <= REACH && nearest.is_none_or(|(_, nearest)| distance < nearest) {
                nearest = Some((handle, distance));
            }
        }
        nearest.map(|(handle, _)| handle)
    }

    /// Starts to pull a handle with the mouse at `ray`.
    pub fn grab(&self, handle: Handle, ray: Ray) -> Option<Drag> {
        let inverse = self.parent.inverse();
        let line = Line::new(ray);
        let motion = match (self.tool, handle) {
            (Tool::Move, Handle::Axis(axis)) => {
                let direction = self.direction(axis);
                Motion::Along {
                    axis,
                    origin: self.center,
                    direction,
                    from: line.along(self.center, direction)?,
                    // What is a meter in the world, in the numbers of the parent.
                    unit: self.parent.col(axis).truncate().length().recip(),
                }
            }
            (Tool::Move, Handle::Plane(axis)) => {
                let origin = wide(self.transform.position);
                let from = line.within(inverse).cross(origin, DVec3::AXES[axis])?;
                Motion::Across { axis, origin, from }
            }
            (Tool::Scale, Handle::Axis(axis)) => {
                let direction = self.direction(axis);
                Motion::Stretch {
                    axis,
                    origin: self.center,
                    direction,
                    from: line.along(self.center, direction)?,
                    size: self.size,
                }
            }
            (Tool::Scale, Handle::All) => {
                let normal = self.up.cross(self.right);
                let from = line.cross(self.center, normal)?;
                Motion::Grow {
                    origin: self.center,
                    normal,
                    from,
                    pull: (self.right + self.up).normalize_or_zero() / self.size,
                }
            }
            (Tool::Turn, Handle::Axis(axis)) if self.turns.axes[axis] => {
                let line = line.within(inverse);
                let center = wide(self.transform.position);
                let normal = self.turn_axis(axis);
                let facing = normal.dot(line.direction).abs();
                if facing >= EDGE {
                    let across = (line.cross(center, normal)? - center).try_normalize()?;
                    Motion::Follow {
                        axis,
                        center,
                        normal,
                        across,
                        last: 0.0,
                    }
                } else {
                    let across = line.direction.cross(normal).try_normalize()?;
                    Motion::Pull {
                        axis,
                        center,
                        normal: line.direction,
                        from: line.cross(center, line.direction)?,
                        pull: across / self.ring_radius(),
                    }
                }
            }
            _ => return None,
        };
        Some(Drag {
            start: self.transform.clone(),
            inverse,
            level: self.turns.level,
            motion,
        })
    }

    /// Where an axis that moves or scales points, in the world.
    fn direction(&self, axis: usize) -> DVec3 {
        let axis = if self.tool == Tool::Scale {
            orientation(&self.transform) * DVec3::AXES[axis]
        } else {
            DVec3::AXES[axis]
        };
        self.parent.transform_vector3(axis).normalize_or_zero()
    }

    /// What an angle turns around, inside the parent: yaw comes first, and takes
    /// the axes of the others with it.
    fn turn_axis(&self, axis: usize) -> DVec3 {
        let [pitch, yaw, _] = self.transform.rotation;
        let mut before = Transform::default();
        match axis {
            0 => before.rotation = [0.0, yaw, 0.0],
            1 => {}
            _ => before.rotation = [pitch, yaw, 0.0],
        }
        orientation(&before) * DVec3::AXES[axis]
    }

    /// In the units of the parent.
    fn ring_radius(&self) -> f64 {
        let lengths = (0..3).map(|axis| self.parent.col(axis).truncate().length());
        self.size * 3.0 / lengths.sum::<f64>()
    }

    fn ring(&self, axis: usize) -> Vec<[Vec3; 2]> {
        let normal = self.turn_axis(axis);
        let u = normal.any_orthonormal_vector();
        let v = normal.cross(u);
        let (center, radius) = (wide(self.transform.position), self.ring_radius());
        let point = |part: usize| {
            let (sin, cos) = (TAU * part as f64 / RING_PARTS as f64).sin_cos();
            let point = center + (u * cos + v * sin) * radius;
            self.parent.transform_point3(point).as_vec3()
        };
        (0..RING_PARTS)
            .map(|part| [point(part), point(part + 1)])
            .collect()
    }

    /// Closed lines through corners given in handle lengths from the center.
    fn outline(&self, corners: &[DVec3; 4]) -> Vec<[Vec3; 2]> {
        let points = corners.map(|corner| (self.center + corner * self.size).as_vec3());
        (0..4).map(|i| [points[i], points[(i + 1) % 4]]).collect()
    }
}

/// A handle being pulled.
#[derive(Debug, Clone)]
pub struct Drag {
    start: Transform,
    /// From the world to the parent.
    inverse: DMat4,
    level: bool,
    motion: Motion,
}

#[derive(Debug, Clone)]
enum Motion {
    Along {
        axis: usize,
        origin: DVec3,
        direction: DVec3,
        from: f64,
        unit: f64,
    },
    /// Inside the parent.
    Across {
        axis: usize,
        origin: DVec3,
        from: DVec3,
    },
    Stretch {
        axis: usize,
        origin: DVec3,
        direction: DVec3,
        from: f64,
        size: f64,
    },
    Grow {
        origin: DVec3,
        normal: DVec3,
        from: DVec3,
        pull: DVec3,
    },
    /// The mouse goes around the center. Inside the parent, as is `Pull`.
    Follow {
        axis: usize,
        center: DVec3,
        normal: DVec3,
        /// Where it was taken, seen from the center.
        across: DVec3,
        /// Radians so far, to count more than half a turn.
        last: f64,
    },
    /// The mouse goes along a ring seen from its edge.
    Pull {
        axis: usize,
        center: DVec3,
        normal: DVec3,
        from: DVec3,
        pull: DVec3,
    },
}

impl Drag {
    /// The transform with the mouse at `ray`, rounded to `snap` or to 1e-4.
    /// `None` where the mouse says nothing, such as above the horizon: keep the
    /// last one.
    pub fn update(&mut self, ray: Ray, snap: Option<Snap>) -> Option<Transform> {
        let line = Line::new(ray);
        let mut result = self.start.clone();
        let round = |value: f64, size: Option<f64>| match size {
            Some(size) => step(value, size),
            None => step(value, 1e-4),
        };
        let mut turn = |axis: usize, radians: f64| {
            let angle = f64::from(self.start.rotation[axis]) + radians.to_degrees();
            let angle = round(angle, snap.map(|snap| snap.degrees));
            result.rotation[axis] = if axis == 0 && self.level {
                angle.clamp(-90.0, 90.0)
            } else {
                half_turn(angle)
            };
        };
        match &mut self.motion {
            Motion::Along {
                axis,
                origin,
                direction,
                from,
                unit,
            } => {
                let meters = line.along(*origin, *direction)? - *from;
                if meters.abs() > FARTHEST {
                    return None;
                }
                let place = f64::from(self.start.position[*axis]) + meters * *unit;
                result.position[*axis] = round(place, snap.map(|snap| snap.meters));
            }
            Motion::Across { axis, origin, from } => {
                let moved = line
                    .within(self.inverse)
                    .cross(*origin, DVec3::AXES[*axis])?
                    - *from;
                if moved.abs().max_element() > FARTHEST {
                    return None;
                }
                for other in others(*axis) {
                    let place = f64::from(self.start.position[other]) + moved[other];
                    result.position[other] = round(place, snap.map(|snap| snap.meters));
                }
            }
            Motion::Stretch {
                axis,
                origin,
                direction,
                from,
                size,
            } => {
                let factor = 1.0 + (line.along(*origin, *direction)? - *from) / *size;
                let scale = f64::from(self.start.scale[*axis]) * factor;
                result.scale[*axis] = allowed_scale(scale, snap) as f32;
            }
            Motion::Grow {
                origin,
                normal,
                from,
                pull,
            } => {
                let pulled = (line.cross(*origin, *normal)? - *from).dot(*pull);
                let start = self.start.scale.map(f64::from);
                let largest = start.into_iter().fold(0.0, f64::max);
                let smallest = start.into_iter().fold(f64::INFINITY, f64::min);
                // One factor for all, or the proportions would change.
                let [min, max] = scale_limits();
                let factor = allowed_scale(largest * pulled.exp2(), snap) / largest;
                let factor = factor.max(min / smallest).min(max / largest);
                result.scale = start.map(|scale| step(scale * factor, 1e-4).max(min as f32));
            }
            Motion::Follow {
                axis,
                center,
                normal,
                across,
                last,
            } => {
                let at = line.within(self.inverse).cross(*center, *normal)? - *center;
                let angle = normal.cross(*across).dot(at).atan2(across.dot(at));
                // The same direction, in the turn closest to the last one.
                *last = angle + ((*last - angle) / TAU).round() * TAU;
                turn(*axis, *last);
            }
            Motion::Pull {
                axis,
                center,
                normal,
                from,
                pull,
            } => {
                let at = line.within(self.inverse).cross(*center, *normal)?;
                turn(*axis, (at - *from).dot(*pull));
            }
        }
        Some(result)
    }
}

/// A ray in `f64`. The length of `direction` is 1.
struct Line {
    origin: DVec3,
    direction: DVec3,
}

impl Line {
    fn new(ray: Ray) -> Self {
        Self {
            origin: ray.origin.as_dvec3(),
            direction: ray.direction.as_dvec3().normalize_or_zero(),
        }
    }

    fn within(&self, inverse: DMat4) -> Self {
        let direction = inverse.transform_vector3(self.direction);
        Self {
            origin: inverse.transform_point3(self.origin),
            direction: direction.normalize_or_zero(),
        }
    }

    /// How far along an axis it passes closest to it.
    fn along(&self, origin: DVec3, axis: DVec3) -> Option<f64> {
        let between = origin - self.origin;
        let facing = axis.dot(self.direction);
        let apart = 1.0 - facing * facing;
        if apart < 1e-6 {
            return None;
        }
        let ahead = between.dot(self.direction);
        let along = (facing * ahead - between.dot(axis)) / apart;
        // Behind the camera, the axis goes the other way in the picture.
        (ahead + facing * along > 0.0).then_some(along)
    }

    fn cross(&self, origin: DVec3, normal: DVec3) -> Option<DVec3> {
        let distance = (origin - self.origin).dot(normal) / self.direction.dot(normal);
        (distance.is_finite() && distance > 0.0).then(|| self.origin + self.direction * distance)
    }
}

/// The closest multiple of `size`, as the shortest decimal there is for it.
fn step(value: f64, size: f64) -> f32 {
    // Adding zero turns -0.0 into 0.0.
    ((value / size).round() * size) as f32 + 0.0
}

/// Rounded, and never down to nothing.
fn allowed_scale(value: f64, snap: Option<Snap>) -> f64 {
    let [min, max] = scale_limits();
    let size = snap.map_or(1e-4, |snap| snap.scale);
    f64::from(step(value, size))
        .max(f64::from(step(size, size)))
        .clamp(min, max)
}

/// Of each number of `Transform.scale`, as validation has them.
fn scale_limits() -> [f64; 2] {
    let schema = schema(ComponentKind::Transform);
    let field = schema.fields.iter().find(|field| field.name == "scale");
    let limits = field.and_then(|field| Some([field.min?, field.max?]));
    limits.unwrap_or([1e-4, 1e5]).map(f64::from)
}

/// The same angle, above -180 and up to 180.
fn half_turn(degrees: f32) -> f32 {
    if degrees > -180.0 && degrees <= 180.0 {
        return degrees;
    }
    let turns = ((f64::from(degrees) - 180.0) / 360.0).ceil();
    step(f64::from(degrees) - turns * 360.0, 1e-4)
}

fn others(axis: usize) -> [usize; 2] {
    array::from_fn(|i| (axis + 1 + i) % 3)
}

fn wide(values: [f32; 3]) -> DVec3 {
    DVec3::from_array(values.map(f64::from))
}

fn orientation(transform: &Transform) -> DQuat {
    let [pitch, yaw, roll] = wide(transform.rotation).to_array().map(f64::to_radians);
    DQuat::from_euler(EulerRot::YXZ, yaw, pitch, roll)
}

fn distance_to([a, b]: [Vec2; 2], point: Vec2) -> f32 {
    let line = b - a;
    let along = (point - a).dot(line) / line.length_squared().max(f32::MIN_POSITIVE);
    point.distance(a + line * along.clamp(0.0, 1.0))
}

/// Whether a point is inside of the convex shape that `lines` close.
fn is_inside(lines: &[[Vec2; 2]], point: Vec2) -> bool {
    let sides = || lines.iter().map(|&[a, b]| (b - a).perp_dot(point - a));
    !lines.is_empty() && (sides().all(|side| side >= 0.0) || sides().all(|side| side <= 0.0))
}

#[cfg(test)]
mod tests {
    use quilha_engine::glam::Quat;
    use quilha_engine::render::Camera;

    use super::*;

    const SIZE: Vec2 = Vec2::new(1280.0, 720.0);
    const ANY: Turns = Turns {
        axes: [true; 3],
        level: false,
    };

    fn view() -> View {
        let camera = Camera {
            position: Vec3::new(4.0, 5.0, 9.0),
            ..Camera::default()
        };
        View {
            camera: camera.look_at(Vec3::new(0.5, 0.5, 0.0)),
            ..View::default()
        }
    }

    /// Turned and scaled, evenly or not.
    fn parents() -> [Mat4; 3] {
        let turned = Quat::from_euler(quilha_engine::glam::EulerRot::YXZ, 0.7, 0.3, -0.4);
        [
            Mat4::IDENTITY,
            Mat4::from_scale_rotation_translation(Vec3::splat(2.0), turned, Vec3::X),
            Mat4::from_scale_rotation_translation(Vec3::new(0.5, 3.0, 1.5), turned, Vec3::Y),
        ]
    }

    fn transform() -> Transform {
        Transform {
            position: [0.3, 0.4, -0.2],
            rotation: [20.0, 50.0, -10.0],
            scale: [1.0, 2.0, 0.5],
        }
    }

    fn gizmo(tool: Tool, transform: &Transform, parent: Mat4) -> Gizmo {
        Gizmo::new(tool, transform, parent, ANY, &view(), SIZE).unwrap()
    }

    /// A ray to a point of the world.
    fn to(point: DVec3) -> Ray {
        let origin = view().camera.position;
        Ray {
            origin,
            direction: point.as_vec3() - origin,
        }
    }

    #[test]
    fn moving_along_an_axis_follows_the_mouse_and_changes_one_number() {
        for parent in parents() {
            for axis in 0..3 {
                let start = transform();
                let gizmo = gizmo(Tool::Move, &start, parent);
                let direction = gizmo.direction(axis);
                let from = gizmo.center + direction * 0.4;
                let mut drag = gizmo.grab(Handle::Axis(axis), to(from)).unwrap();
                let still = drag.update(to(from), None).unwrap();
                assert!(still == start, "{still:?}");

                let moved = drag.update(to(from + direction * 0.7), None).unwrap();
                let world = |t: &Transform| parent.transform_point3(Vec3::from_array(t.position));
                let by = world(&moved) - world(&start);
                assert!(
                    by.as_dvec3().abs_diff_eq(direction * 0.7, 1e-3),
                    "{parent} {axis}: {by}"
                );
                for other in others(axis) {
                    assert_eq!(moved.position[other], start.position[other]);
                }

                let snapped = drag.update(to(from + direction * 0.7), Some(Snap::default()));
                let value = snapped.unwrap().position[axis];
                assert_eq!(value % 0.25, 0.0, "{value}");
                assert!((value - moved.position[axis]).abs() <= 0.1251);
            }
        }
    }

    #[test]
    fn moving_on_a_plane_follows_the_mouse() {
        for parent in parents() {
            for axis in 0..3 {
                let start = transform();
                let gizmo = gizmo(Tool::Move, &start, parent);
                let [u, v] = others(axis).map(|other| gizmo.direction(other));
                let from = gizmo.center + (u + v) * 0.3;
                let Some(mut drag) = gizmo.grab(Handle::Plane(axis), to(from)) else {
                    panic!("{axis}");
                };
                let by = u * 0.5 - v * 0.2;
                let moved = drag.update(to(from + by), None).unwrap();
                let world = |t: &Transform| parent.transform_point3(Vec3::from_array(t.position));
                let found = (world(&moved) - world(&start)).as_dvec3();
                assert!(found.abs_diff_eq(by, 2e-3), "{axis}: {found} {by}");
                assert_eq!(moved.position[axis], start.position[axis]);
            }
        }
    }

    #[test]
    fn a_ring_turns_around_its_axis_by_the_angle_of_the_mouse() {
        let start = transform();
        for parent in parents() {
            for axis in 0..3 {
                let gizmo = gizmo(Tool::Turn, &start, parent);
                let normal = gizmo.turn_axis(axis);
                let u = normal.any_orthonormal_vector();
                let at = |degrees: f64| {
                    let arm = DQuat::from_axis_angle(normal, degrees.to_radians()) * u;
                    to(gizmo
                        .parent
                        .transform_point3(wide(start.position) + arm * 0.5))
                };
                let mut drag = gizmo.grab(Handle::Axis(axis), at(0.0)).unwrap();
                if !matches!(drag.motion, Motion::Follow { .. }) {
                    continue;
                }
                let turned = drag.update(at(40.0), None).unwrap();
                let expected =
                    DQuat::from_axis_angle(normal, 40_f64.to_radians()) * orientation(&start);
                let error = orientation(&turned).angle_between(expected);
                assert!(error < 1e-4, "{axis}: {error} {turned:?}");
                for other in others(axis) {
                    assert_eq!(turned.rotation[other], start.rotation[other]);
                }
                // The same ray gives the angle of the ring that is drawn.
                let snapped = drag.update(at(40.0), Some(Snap::default())).unwrap();
                assert_eq!(snapped.rotation[axis] % 15.0, 0.0);

                // Past half a turn, without jumping back.
                for degrees in [120.0, 200.0, 280.0, 350.0, 370.0] {
                    drag.update(at(degrees), None).unwrap();
                }
                let Motion::Follow { last, .. } = drag.motion else {
                    unreachable!()
                };
                assert!((last.to_degrees() - 370.0).abs() < 0.01, "{last}");
            }
        }
    }

    #[test]
    fn a_ring_seen_from_its_edge_is_pulled_sideways() {
        let mut view = view();
        view.camera = Camera {
            position: Vec3::new(0.0, 0.0, 5.0),
            ..Camera::default()
        };
        let start = Transform::default();
        let gizmo = Gizmo::new(Tool::Turn, &start, Mat4::IDENTITY, ANY, &view, SIZE).unwrap();
        let ray = |x: f32| view.ray(Vec2::new(640.0 + x, 360.0), SIZE);
        let mut drag = gizmo.grab(Handle::Axis(1), ray(0.0)).unwrap();
        // The near side goes right with the mouse, one ring radius per radian.
        let turned = drag.update(ray(LENGTH), None).unwrap();
        assert!((turned.rotation[1] - 57.3).abs() < 0.1, "{turned:?}");
        let near = turned.matrix().transform_point3(Vec3::Z);
        assert!(near.x > 0.5);
    }

    #[test]
    fn scaling_follows_the_handle_and_never_gets_to_zero() {
        for parent in parents() {
            for axis in 0..3 {
                let start = transform();
                let gizmo = gizmo(Tool::Scale, &start, parent);
                let direction = gizmo.direction(axis) * gizmo.size;
                let end = gizmo.center + direction;
                let mut drag = gizmo.grab(Handle::Axis(axis), to(end)).unwrap();
                let doubled = drag.update(to(end + direction), None).unwrap();
                let factor = doubled.scale[axis] / start.scale[axis];
                assert!((factor - 2.0).abs() < 1e-3, "{axis}: {factor}");
                for other in others(axis) {
                    assert_eq!(doubled.scale[other], start.scale[other]);
                }
                let back = end - direction * 1.5;
                let least = drag.update(to(back), None).unwrap();
                assert_eq!(least.scale[axis], 0.0001);
                let least = drag.update(to(back), Some(Snap::default())).unwrap();
                assert_eq!(least.scale[axis], 0.1);
            }
        }
    }

    #[test]
    fn scaling_everything_keeps_the_proportions_and_the_limits() {
        let start = transform();
        let gizmo = gizmo(Tool::Scale, &start, Mat4::IDENTITY);
        let pull = (gizmo.right + gizmo.up).normalize() * gizmo.size;
        let mut drag = gizmo.grab(Handle::All, to(gizmo.center)).unwrap();
        let doubled = drag.update(to(gizmo.center + pull), None).unwrap();
        for axis in 0..3 {
            let factor = doubled.scale[axis] / start.scale[axis];
            assert!((factor - 2.0).abs() < 1e-3, "{doubled:?}");
        }
        let snapped = drag.update(to(gizmo.center + pull * 0.2), Some(Snap::default()));
        assert_eq!(snapped.unwrap().scale, [1.15, 2.3, 0.575]);

        let edge = Transform {
            scale: [100_000.0, 0.0001, 1.0],
            ..Transform::default()
        };
        let gizmo = self::gizmo(Tool::Scale, &edge, Mat4::IDENTITY);
        let mut drag = gizmo.grab(Handle::All, to(gizmo.center)).unwrap();
        for by in [pull, -pull] {
            let scaled = drag.update(to(gizmo.center + by), None).unwrap();
            assert_eq!(scaled.scale, edge.scale, "one of them is at its limit");
        }
    }

    #[test]
    fn snapped_values_are_the_shortest_decimals() {
        for (size, decimals) in [(0.25, 2), (0.1, 1), (15.0, 0), (0.05, 2), (0.01, 2)] {
            for multiple in -2000..=2000 {
                let value = step(f64::from(multiple) * size + size * 0.3, size);
                let short: f32 = format!("{:.decimals$}", f64::from(multiple) * size)
                    .parse()
                    .unwrap();
                assert_eq!(value, short);
                assert!(value != 0.0 || value.is_sign_positive());
            }
        }
        let place = Snap::default().place(Vec3::new(0.3, -0.1, 7.9));
        assert_eq!(place, Vec3::new(0.25, 0.0, 8.0));
    }

    #[test]
    fn angles_stay_within_half_a_turn() {
        for (angle, expected) in [
            (180.0, 180.0),
            (-180.0, 180.0),
            (195.0, -165.0),
            (-195.0, 165.0),
            (540.0, 180.0),
            (360.0, 0.0),
        ] {
            assert_eq!(half_turn(angle), expected, "{angle}");
        }
    }

    #[test]
    fn cameras_and_walkers_only_turn_as_validation_accepts() {
        let entity = |components| EntityRecord {
            id: "a".to_owned(),
            name: "a".to_owned(),
            parent: None,
            components,
        };
        let axes = |tool, record: &EntityRecord| {
            let turns = Turns::of(record);
            let start = Transform::default();
            Gizmo::new(tool, &start, Mat4::IDENTITY, turns, &view(), SIZE)
                .unwrap()
                .handles()
                .into_iter()
                .map(|(handle, _)| handle)
                .collect::<Vec<_>>()
        };
        let (x, y, z) = (Handle::Axis(0), Handle::Axis(1), Handle::Axis(2));
        let plain = entity(Vec::new());
        assert_eq!(axes(Tool::Turn, &plain), [x, y, z]);
        let camera = entity(vec![ComponentKind::Camera.default_data()]);
        assert_eq!(axes(Tool::Turn, &camera), [x, y]);
        let walker = entity(vec![ComponentKind::Walker.default_data()]);
        assert_eq!(axes(Tool::Turn, &walker), [y]);
        assert_eq!(axes(Tool::Move, &walker).len(), 6);

        // A camera does not go over the top.
        let mut view = view();
        view.camera = Camera::default().look_at(Vec3::ZERO);
        let start = Transform {
            rotation: [80.0, 0.0, 0.0],
            ..Transform::default()
        };
        let turns = Turns::of(&camera);
        let gizmo = Gizmo::new(Tool::Turn, &start, Mat4::IDENTITY, turns, &view, SIZE).unwrap();
        let ray = |y: f32| view.ray(Vec2::new(640.0, 360.0 + y), SIZE);
        let mut drag = gizmo.grab(x, ray(0.0)).unwrap();
        let ends = [-400.0, 400.0].map(|y| drag.update(ray(y), None).unwrap().rotation[0]);
        assert!(ends.contains(&90.0), "{ends:?}");
        assert!(ends.iter().all(|end| (-90.0..=90.0).contains(end)));
    }

    #[test]
    fn the_mouse_takes_the_handle_it_is_over() {
        let view = view();
        for tool in [Tool::Move, Tool::Turn, Tool::Scale] {
            let gizmo = gizmo(tool, &transform(), parents()[1]);
            for (handle, lines) in gizmo.handles() {
                let middle = match handle {
                    Handle::Axis(_) if tool == Tool::Turn => continue,
                    Handle::Axis(_) => lines[0][0].lerp(lines[0][1], 0.9),
                    _ => (lines[0][0] + lines[2][0]) * 0.5,
                };
                let cursor = view.project(middle, SIZE).unwrap();
                assert_eq!(gizmo.handle_at(&view, SIZE, cursor), Some(handle));
                assert!(gizmo.grab(handle, view.ray(cursor, SIZE)).is_some());
            }
            assert_eq!(gizmo.handle_at(&view, SIZE, Vec2::ZERO), None);
        }
    }

    #[test]
    fn a_handle_that_points_at_the_camera_is_not_offered() {
        let mut view = view();
        view.camera = Camera {
            position: Vec3::new(0.0, 0.0, 5.0),
            ..Camera::default()
        };
        let start = Transform::default();
        let gizmo = Gizmo::new(Tool::Move, &start, Mat4::IDENTITY, ANY, &view, SIZE).unwrap();
        let handles: Vec<_> = gizmo.handles().into_iter().map(|(h, _)| h).collect();
        // Only the plane that faces the camera, and the axes across the view.
        assert_eq!(
            handles,
            [Handle::Plane(2), Handle::Axis(0), Handle::Axis(1)]
        );
        view.camera.position.z = -5.0;
        assert!(Gizmo::new(Tool::Move, &start, Mat4::IDENTITY, ANY, &view, SIZE).is_none());
    }
}
