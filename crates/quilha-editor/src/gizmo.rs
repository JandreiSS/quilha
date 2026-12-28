//! Moving, turning and sizing with the mouse, as math on a [`Transform`].
//!
//! Everything is worked out from where a [`Drag`] started, never from the last
//! frame, so nothing adds up and going back gives the same numbers again. A
//! number that does not have to change is not touched, not even by rounding.

use std::array;
use std::f64::consts::TAU;

use quilha_engine::glam::{DMat4, DQuat, DVec2, DVec3, EulerRot, Mat4, Vec2, Vec3};
use quilha_engine::scene::{ComponentKind, EntityRecord, Ray, Transform, schema};

use crate::view::View;

/// How far from the center the cubes that size are, in points.
const LENGTH: f32 = 90.0;
/// How close to a handle the mouse takes it, in points.
const REACH: f32 = 8.0;
/// Half the side of the cubes, in points.
const CUBE: f32 = 6.0;
/// The arrow that moves starts and ends here, in handle lengths, as the rest.
const ARROW: [f64; 2] = [0.18, 0.8];
/// Where the squares that move along two axes start and end.
const SQUARE: [f64; 2] = [0.26, 0.5];
/// The arcs that turn, between the arrows. With the axes of the world, the cubes
/// may be anywhere, so the arcs go around them.
const ARC: f64 = 0.95;
const WIDE_ARC: f64 = 1.25;
/// Radians to each side of the middle of an arc.
const ARC_REACH: f64 = 0.5;
const ARC_PARTS: usize = 24;
const RING_PARTS: usize = 96;
/// Farther from the center than this, in ring radii, a turn does not snap.
const AWAY: f64 = 1.6;
/// Seen more from the end than this, an arrow is too short to be pulled.
const END_ON: f64 = 0.95;
/// Seen more from the edge than this, what is flat lies over the arrows.
const EDGE_ON: f64 = 0.18;
/// Below it, a ring is pulled along the picture instead of followed.
const EDGE: f64 = 0.3;
/// Two ends closer than this on the screen, in points, cannot be told apart.
const APART: f32 = 14.0;
/// Farther than this from the start, in meters, the mouse is near the horizon.
const FARTHEST: f64 = 10_000.0;
/// What a person may type, in meters or in degrees.
const MOST: f64 = 1e6;
/// Meters: nothing is made smaller than this, or one would not find it again.
const SMALLEST: f64 = 1e-3;
/// Meters: what is written in the file is rounded to it, or to less when it is
/// seen from so close that it would show.
const DETAIL: f64 = 1e-4;

/// What the arrows and the arcs follow. The cubes always follow the object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Axes {
    #[default]
    Object,
    World,
}

/// What the mouse takes. The numbers are axes: 0 is X, 1 is Y and 2 is Z.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    /// Moves along one axis.
    Move(usize),
    /// Moves along the two other axes.
    Plane(usize),
    /// Moves one face, and leaves the opposite one where it is.
    Size(usize),
    Turn(usize),
    /// Sizes everything at once.
    All,
}

impl Handle {
    /// Stable, for the names of controls.
    pub fn name(self) -> &'static str {
        match self {
            Self::Move(axis) => ["x", "y", "z"][axis],
            Self::Plane(axis) => ["yz", "xz", "xy"][axis],
            Self::Size(axis) => ["size-x", "size-y", "size-z"][axis],
            Self::Turn(axis) => ["turn-x", "turn-y", "turn-z"][axis],
            Self::All => "all",
        }
    }

    /// How many numbers say how much it was pulled.
    pub fn amounts(self) -> usize {
        if matches!(self, Self::Plane(_)) { 2 } else { 1 }
    }
}

/// The steps that values are rounded to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Snap {
    /// Of places and of sizes.
    pub meters: f64,
    pub degrees: f64,
}

impl Snap {
    pub const METERS: [f64; 6] = [0.001, 0.01, 0.05, 0.1, 0.25, 1.0];
    pub const DEGREES: [f64; 5] = [1.0, 5.0, 15.0, 22.5, 45.0];

    /// Rounds a position to the grid.
    pub fn place(&self, point: Vec3) -> Vec3 {
        let round = |v: f32| short(step(f64::from(v), self.meters));
        Vec3::from_array(point.to_array().map(round))
    }
}

impl Default for Snap {
    fn default() -> Self {
        Self {
            meters: 0.1,
            degrees: 15.0,
        }
    }
}

/// What the keys change in a drag.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Manner {
    pub snap: Option<Snap>,
    /// Sizes the other sides by the same factor.
    pub even: bool,
    /// Sizes both ways from the center.
    pub centered: bool,
}

/// Which angles an entity can have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turns {
    /// Around X, Y and Z.
    axes: [bool; 3],
    /// Up to straight up and down.
    level: bool,
    /// Of a 2D scene, where nothing leaves the XY plane.
    flat: bool,
}

impl Turns {
    /// Only what validation accepts for `entity`.
    pub fn of(entity: &EntityRecord) -> Self {
        let camera = entity.component(ComponentKind::Camera).is_some();
        let walker = entity.component(ComponentKind::Walker).is_some();
        let has = |kinds: &[ComponentKind]| {
            let mut kinds = kinds.iter();
            kinds.any(|&kind| entity.component(kind).is_some())
        };
        // Neither of these turns at all.
        let upright = has(&[ComponentKind::Camera2d, ComponentKind::Walker2d]);
        // What 2D physics moves or touches only turns around Z.
        let of_2d = upright
            || has(&[
                ComponentKind::Body2d,
                ComponentKind::BoxCollider2d,
                ComponentKind::BallCollider2d,
                ComponentKind::Hinge2d,
            ]);
        Self {
            axes: [!walker && !of_2d, !of_2d, !walker && !camera && !upright],
            level: camera,
            flat: false,
        }
    }

    /// In a 2D scene: moved and sized in X and Y, and turned around Z only.
    pub fn flat(self) -> Self {
        let [_, _, roll] = self.axes;
        Self {
            axes: [false, false, roll],
            flat: true,
            ..self
        }
    }

    fn are_free(&self) -> bool {
        self.axes == [true; 3] && !self.level
    }
}

/// An entity to be moved, turned or sized.
#[derive(Debug, Clone)]
pub struct Subject {
    pub transform: Transform,
    /// From the parent to the world.
    pub parent: Mat4,
    pub turns: Turns,
    /// Smallest and largest corner before `transform`. `None` if a size would
    /// mean nothing.
    pub bounds: Option<(Vec3, Vec3)>,
    pub axes: Axes,
}

/// What an angle turns around, inside of the parent.
struct Spin {
    around: DVec3,
    /// The only number of `rotation` that changes, if there is one.
    number: Option<usize>,
}

/// The math of a [`Subject`], without a camera.
#[derive(Debug, Clone)]
pub struct Frame {
    subject: Subject,
    parent: DMat4,
    /// From the world to the parent.
    inverse: DMat4,
    /// Meters that rounding may be off by.
    detail: f64,
}

/// How a number of the file becomes another one.
#[derive(Clone, Copy, PartialEq)]
enum Rounding {
    /// Pulled freely: one that is as good as the last one stays as it was, however
    /// it is written.
    Free,
    /// Asked for, by a person or by the steps.
    Exact,
}

impl Rounding {
    fn of(manner: Manner) -> Self {
        if manner.snap.is_some() {
            Self::Exact
        } else {
            Self::Free
        }
    }

    /// To a multiple of `size`.
    fn round(self, from: f64, to: f64, size: f64) -> f64 {
        let near = match self {
            Self::Free => size * 0.5,
            Self::Exact => from.abs() * 1e-12,
        };
        if (to - from).abs() <= near {
            from
        } else {
            step(to, size)
        }
    }
}

impl Frame {
    /// `None` if the parent flattens everything.
    pub fn new(subject: Subject) -> Option<Self> {
        let parent = subject.parent.as_dmat4();
        let inverse = parent.inverse();
        inverse.is_finite().then_some(Self {
            subject,
            parent,
            inverse,
            detail: DETAIL,
        })
    }

    pub fn transform(&self) -> &Transform {
        &self.subject.transform
    }

    /// Of the same entity, somewhere else.
    pub fn with(&self, transform: &Transform) -> Self {
        let mut frame = self.clone();
        frame.subject.transform = transform.clone();
        frame
    }

    fn center(&self) -> DVec3 {
        let place = wide(self.subject.transform.position);
        self.parent.transform_point3(place)
    }

    /// Where the axes of the object go in the world. The length is how many
    /// meters one unit is.
    fn own(&self, axis: usize) -> DVec3 {
        let inside = orientation(&self.subject.transform) * DVec3::AXES[axis];
        self.parent.transform_vector3(inside)
    }

    /// Where an arrow points, in the world.
    fn way(&self, axis: usize) -> DVec3 {
        match self.subject.axes {
            Axes::Object => self.own(axis).normalize_or_zero(),
            Axes::World => DVec3::AXES[axis],
        }
    }

    /// Meters that each side has per unit of `scale`. Zero if it is flat, or
    /// without a size.
    fn sides(&self) -> [f64; 3] {
        let Some((low, high)) = self.subject.bounds else {
            return [0.0; 3];
        };
        let size = (high - low).as_dvec3().to_array();
        array::from_fn(|axis| {
            let side = size[axis] * self.own(axis).length();
            if side > 1e-9 { side } else { 0.0 }
        })
    }

    fn spin(&self, axis: usize) -> Spin {
        let turned = &self.subject.transform;
        let [pitch, yaw, roll] = turned.rotation;
        // Yaw comes first, and takes the axes of the others with it.
        if !self.subject.turns.are_free() {
            let mut before = Transform::default();
            match axis {
                0 => before.rotation = [0.0, yaw, 0.0],
                1 => {}
                _ => before.rotation = [pitch, yaw, 0.0],
            }
            return Spin {
                around: orientation(&before) * DVec3::AXES[axis],
                number: Some(axis),
            };
        }
        let (around, own) = match self.subject.axes {
            Axes::Object => {
                let own = [
                    roll == 0.0,
                    roll == 0.0 && pitch == 0.0,
                    // The first to be applied.
                    true,
                ];
                (orientation(turned) * DVec3::AXES[axis], own[axis])
            }
            Axes::World => {
                let inside = self.inverse.transform_vector3(DVec3::AXES[axis]);
                let around = clean(inside.normalize_or_zero());
                let own = [yaw == 0.0, true, yaw == 0.0 && pitch == 0.0];
                (around, own[axis] && around == DVec3::AXES[axis])
            }
        };
        Spin {
            around,
            number: own.then_some(axis),
        }
    }

    /// Moved by meters of the world.
    pub fn moved(&self, by: DVec3) -> Transform {
        let mut moved = self.subject.transform.clone();
        let by = clean(self.inverse.transform_vector3(by));
        self.shift(&mut moved, by, Rounding::Exact);
        moved
    }

    /// Turned by degrees, around what the arc of an axis shows. Also returns how
    /// many they were, since some angles have limits.
    pub fn turned(&self, axis: usize, degrees: f64) -> (Transform, f64) {
        self.turn(axis, degrees, None, Rounding::Exact)
    }

    /// Whether it stays in the XY plane, as in a 2D scene.
    pub fn is_flat(&self) -> bool {
        self.subject.turns.flat
    }

    /// The axes that a size for everything changes.
    fn sized_axes(&self) -> std::ops::Range<usize> {
        0..if self.is_flat() { 2 } else { 3 }
    }

    /// Whether an entity can be turned that way at all.
    pub fn turns(&self, axis: usize) -> bool {
        self.subject.turns.axes[axis]
    }

    /// Adds to the position, in units of the parent.
    fn shift(&self, transform: &mut Transform, by: DVec3, rounding: Rounding) {
        for (axis, by) in by.to_array().into_iter().enumerate() {
            let unit = self.parent.col(axis).truncate().length();
            if by.abs() * unit > 1e-9 {
                let from = f64::from(transform.position[axis]);
                let to = rounding.round(from, from + by, self.fine(unit));
                transform.position[axis] = short(to);
            }
        }
    }

    /// What to round a number to that is worth so many meters, as a decimal.
    fn fine(&self, meters: f64) -> f64 {
        let digits = (self.detail / meters.max(1e-9)).log10() + 1e-6;
        10_f64.powi(digits.floor().clamp(-12.0, -4.0) as i32)
    }

    /// Also returns by how much it turned.
    fn turn(
        &self,
        axis: usize,
        degrees: f64,
        snap: Option<f64>,
        rounding: Rounding,
    ) -> (Transform, f64) {
        let start = &self.subject.transform;
        let mut turned = start.clone();
        let Spin { around, number } = self.spin(axis);
        if let Some(number) = number {
            let from = f64::from(start.rotation[number]);
            let mut angle = match snap {
                Some(snap) => step(from + degrees, snap),
                None => rounding.round(from, from + degrees, 1e-4),
            };
            if number == 0 && self.subject.turns.level {
                angle = angle.clamp(-90.0, 90.0);
            }
            if angle != from {
                turned.rotation[number] = half_turn(angle);
            }
            return (turned, angle - from);
        }
        let degrees = snap.map_or(degrees, |snap| step(degrees, snap));
        if degrees == 0.0 {
            return (turned, 0.0);
        }
        let spin = DQuat::from_axis_angle(around, degrees.to_radians());
        turned.rotation = angles(spin * orientation(start), start.rotation);
        (turned, degrees)
    }

    /// Moves by meters along some of the arrows. Also returns how many they were.
    fn slide<const N: usize>(
        &self,
        ways: [(usize, f64); N],
        snap: Option<Snap>,
        rounding: Rounding,
    ) -> (Transform, [f64; N]) {
        let start = wide(self.subject.transform.position).to_array();
        let mut by = DVec3::ZERO;
        let amounts = ways.map(|(axis, amount)| {
            let inside = clean(self.inverse.transform_vector3(self.way(axis)));
            let amount = match snap {
                None => amount,
                // To the grid, if there is one number that has meters.
                Some(snap) => match (0..3).find(|&k| inside.abs() == DVec3::AXES[k]) {
                    Some(k) => {
                        let place = step(start[k] + inside[k] * amount, snap.meters);
                        (place - start[k]) * inside[k]
                    }
                    None => step(amount, snap.meters),
                },
            };
            by += inside * amount;
            amount
        });
        let mut moved = self.subject.transform.clone();
        self.shift(&mut moved, by, rounding);
        (moved, amounts)
    }

    /// Gives a side a size in meters, which is also returned as it became.
    fn stretch(
        &self,
        axis: usize,
        size: f64,
        manner: Manner,
        rounding: Rounding,
    ) -> (Transform, f64) {
        let start = wide(self.subject.transform.scale);
        let sides = self.sides();
        let [min, max] = scale_limits();
        let size = manner.snap.map_or(size, |snap| {
            step(size, snap.meters).max(step(snap.meters, snap.meters))
        });
        let size = size.max(SMALLEST.min(sides[axis] * start[axis]));
        let round = |axis: usize, scale: f64| {
            let scale = rounding.round(start[axis], scale, self.fine(sides[axis]));
            scale.clamp(min, max)
        };
        let mut scale = start;
        if manner.even {
            // One factor for all, or the proportions would change.
            let factor = size / (sides[axis] * start[axis]);
            let factor = factor.max(min / start.min_element());
            let factor = factor.min(max / start.max_element());
            for other in self.sized_axes() {
                scale[other] = round(other, start[other] * factor);
            }
        } else {
            scale[axis] = round(axis, size / sides[axis]);
        }
        let mut sized = self.subject.transform.clone();
        sized.scale = scale.to_array().map(short);
        if let Some((low, high)) = self.subject.bounds {
            // What stays where it is.
            let mut still = (low + high).as_dvec3() * 0.5;
            if !manner.centered {
                still[axis] = f64::from(low[axis]);
            }
            let by = (start - scale) * still;
            let turned = orientation(&sized);
            // Without what is only there because the angles are rounded.
            let by = turned * by;
            let least = by.length() * 1e-9;
            let by = by.to_array().map(|v| if v.abs() < least { 0.0 } else { v });
            self.shift(&mut sized, DVec3::from_array(by), rounding);
        }
        (sized, sides[axis] * scale[axis])
    }

    /// Sizes everything by a factor, which is also returned as it became.
    fn grow(&self, factor: f64, snap: Option<Snap>, rounding: Rounding) -> (Transform, f64) {
        let start = self.subject.transform.scale.map(f64::from);
        let sides = self.sides();
        let largest = (0..3).map(|axis| sides[axis] * start[axis]);
        let largest = largest.fold(0.0, f64::max);
        let factor = match snap {
            Some(snap) if largest > 0.0 => {
                let size = step(largest * factor, snap.meters);
                size.max(step(snap.meters, snap.meters)) / largest
            }
            _ => factor,
        };
        let [min, max] = scale_limits();
        let factor = factor
            .max((SMALLEST / largest.max(1e-9)).min(1.0))
            .max(min / start.into_iter().fold(f64::INFINITY, f64::min))
            .min(max / start.into_iter().fold(0.0, f64::max));
        let mut grown = self.subject.transform.clone();
        for axis in self.sized_axes() {
            let scale = start[axis] * factor;
            let scale = rounding.round(start[axis], scale, self.fine(sides[axis]));
            grown.scale[axis] = short(scale.clamp(min, max));
        }
        (grown, factor)
    }
}

/// How a [`Frame`] is seen.
#[derive(Debug, Clone, Copy)]
struct Sight {
    view: View,
    viewport: Vec2,
    /// Length of the handles in meters.
    size: f64,
    right: DVec3,
    up: DVec3,
    /// From the camera to the entity.
    look: DVec3,
    /// To which side of each arrow the flat handles are: the closest one.
    sides: [f64; 3],
}

impl Sight {
    /// `None` if the entity is behind the camera.
    fn new(frame: &Frame, view: &View, viewport: Vec2) -> Option<Self> {
        let center = frame.center();
        let meters = view.meters_per_point(center.as_vec3(), viewport)?;
        let camera = &view.camera;
        // Without perspective, all is seen along the same way.
        let look = if view.is_flat() {
            camera.forward().as_dvec3()
        } else {
            (center - camera.position.as_dvec3()).normalize_or_zero()
        };
        Some(Self {
            view: *view,
            viewport,
            size: f64::from(meters * LENGTH),
            right: camera.right().as_dvec3(),
            up: camera.right().cross(camera.forward()).as_dvec3(),
            look,
            sides: array::from_fn(|axis| {
                if frame.way(axis).dot(look) > 1e-6 {
                    -1.0
                } else {
                    1.0
                }
            }),
        })
    }

    fn project(&self, point: DVec3) -> Option<Vec2> {
        self.view.project(point.as_vec3(), self.viewport)
    }
}

/// How a handle looks, in points of the picture.
#[derive(Debug, Clone, PartialEq)]
pub enum Form {
    /// From its start to its head.
    Arrow([Vec2; 2]),
    /// The outline, and the faces that are seen with how light each of them is.
    Cube(Vec<Vec2>, Vec<([Vec2; 4], f32)>),
    Square([Vec2; 4]),
    Arc(Vec<Vec2>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub handle: Handle,
    pub form: Form,
    /// The best place to take it.
    pub at: Vec2,
}

impl Part {
    /// How far it is from a point of the picture. What is close to the middle of
    /// a line is on it.
    fn distance(&self, cursor: Vec2) -> f32 {
        let along = |line: &[Vec2]| {
            let parts = line.windows(2);
            parts
                .map(|ends| distance_to([ends[0], ends[1]], cursor) - 3.0)
                .fold(f32::INFINITY, f32::min)
        };
        let distance = match &self.form {
            Form::Arrow(ends) => along(ends),
            Form::Arc(points) => along(points),
            Form::Cube(..) => self.at.distance(cursor) - CUBE - 2.0,
            Form::Square(corners) if is_inside(corners, cursor) => 0.0,
            Form::Square(corners) => {
                let [a, b, c, d] = *corners;
                along(&[a, b, c, d, a]) + 3.0
            }
        };
        distance.max(0.0)
    }
}

/// The handles of an entity, as seen now.
#[derive(Debug, Clone)]
pub struct Gizmo {
    frame: Frame,
    sight: Sight,
    /// What comes first is over the others.
    parts: Vec<Part>,
}

impl Gizmo {
    /// `None` if the entity is behind the camera, or its parent flattens
    /// everything.
    pub fn new(subject: Subject, view: &View, viewport: Vec2) -> Option<Self> {
        let mut frame = Frame::new(subject)?;
        let sight = Sight::new(&frame, view, viewport)?;
        // A quarter of a point.
        frame.detail = DETAIL.min(sight.size / f64::from(LENGTH) * 0.25);
        let mut gizmo = Self {
            frame,
            sight,
            parts: Vec::new(),
        };
        gizmo.parts = gizmo.visible();
        Some(gizmo)
    }

    /// Those that can be pulled from here, the ones over the others first.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// Where the entity is in the picture.
    pub fn center(&self) -> Option<Vec2> {
        self.sight.project(self.frame.center())
    }

    fn visible(&self) -> Vec<Part> {
        let (frame, sight) = (&self.frame, &self.sight);
        let mut handles = Vec::new();
        let sides = frame.sides();
        if sides != [0.0; 3] {
            handles.push(Handle::All);
        }
        // The closest first: another one at the same place is behind it.
        let near = |way: &dyn Fn(usize) -> DVec3| {
            let mut axes = [0, 1, 2];
            axes.sort_by(|&a, &b| way(a).dot(sight.look).total_cmp(&way(b).dot(sight.look)));
            axes.into_iter()
                .filter(|&axis| way(axis).dot(sight.look).abs() < END_ON)
                .collect::<Vec<_>>()
        };
        let flat = frame.is_flat();
        let own = |axis| frame.own(axis).normalize_or_zero();
        let sized = near(&own).into_iter().filter(|&axis| sides[axis] > 0.0);
        handles.extend(sized.map(Handle::Size));
        handles.extend(near(&|axis| frame.way(axis)).into_iter().map(Handle::Move));
        let faces = |normal: DVec3| normal.normalize_or_zero().dot(sight.look).abs() > EDGE_ON;
        handles.extend((0..3).filter_map(|axis| {
            let around = frame.parent.transform_vector3(frame.spin(axis).around);
            (frame.turns(axis) && faces(around)).then_some(Handle::Turn(axis))
        }));
        handles.extend((0..3).filter_map(|axis| {
            let [u, v] = others(axis).map(|other| frame.way(other));
            faces(u.cross(v)).then_some(Handle::Plane(axis))
        }));

        // Nothing leaves the plane of a 2D scene.
        handles.retain(|handle| {
            !flat
                || matches!(
                    handle,
                    Handle::Move(0 | 1)
                        | Handle::Size(0 | 1)
                        | Handle::Plane(2)
                        | Handle::Turn(2)
                        | Handle::All
                )
        });

        let mut parts: Vec<Part> = Vec::new();
        for handle in handles {
            let Some(part) = part(frame, sight, handle) else {
                continue;
            };
            let end = |part: &Part| match (&part.form, part.handle) {
                (Form::Arrow([_, head]), _) => Some((0, *head)),
                (Form::Cube(..), Handle::Size(_)) => Some((1, part.at)),
                _ => None,
            };
            let hidden = end(&part).is_some_and(|(kind, at)| {
                let ends = parts.iter().filter_map(end);
                let mut ends = ends.filter(|(other, _)| *other == kind);
                ends.any(|(_, other)| other.distance(at) < APART)
            });
            if !hidden {
                parts.push(part);
            }
        }
        parts
    }

    /// The handle under the mouse.
    pub fn handle_at(&self, cursor: Vec2) -> Option<Handle> {
        let mut nearest: Option<(Handle, f32)> = None;
        for part in &self.parts {
            let distance = part.distance(cursor);
            if distance <= REACH && nearest.is_none_or(|(_, nearest)| distance < nearest) {
                nearest = Some((part.handle, distance));
            }
        }
        nearest.map(|(handle, _)| handle)
    }

    /// Starts to pull a handle with the mouse at `ray`.
    pub fn grab(&self, handle: Handle, ray: Ray) -> Option<Drag> {
        let (frame, sight) = (&self.frame, &self.sight);
        let line = Line::new(ray);
        let center = frame.center();
        let motion = match handle {
            Handle::Move(axis) => Motion::along(&line, center, frame.way(axis))?,
            Handle::Size(axis) => {
                if frame.sides()[axis] == 0.0 {
                    return None;
                }
                Motion::along(&line, center, frame.own(axis).normalize_or_zero())?
            }
            Handle::Plane(axis) => {
                let [u, v] = others(axis).map(|other| frame.way(other));
                let normal = u.cross(v).try_normalize()?;
                let from = line.cross(center, normal)?;
                Motion::Across {
                    ways: [u, v],
                    normal,
                    from,
                }
            }
            Handle::All => {
                if frame.sides() == [0.0; 3] {
                    return None;
                }
                let normal = sight.up.cross(sight.right);
                let pull = (sight.right + sight.up).normalize_or_zero() / sight.size;
                Motion::Pull {
                    center,
                    normal,
                    from: line.cross(center, normal)?,
                    pull,
                    across: pull,
                }
            }
            Handle::Turn(axis) => {
                if !frame.turns(axis) {
                    return None;
                }
                let line = line.within(frame.inverse);
                let center = wide(frame.subject.transform.position);
                let normal = frame.spin(axis).around;
                if normal.dot(line.direction).abs() >= EDGE {
                    let across = (line.cross(center, normal)? - center).try_normalize()?;
                    Motion::Follow {
                        center,
                        normal,
                        across,
                        last: 0.0,
                    }
                } else {
                    let along = line.direction.cross(normal).try_normalize()?;
                    Motion::Pull {
                        center,
                        normal: line.direction,
                        from: line.cross(center, line.direction)?,
                        pull: along / ring_radius(frame, sight),
                        // The side of the ring that is closest to the camera.
                        across: along.cross(normal),
                    }
                }
            }
        };
        Some(Drag {
            frame: frame.clone(),
            sight: *sight,
            handle,
            motion,
            pulled: [0.0; 2],
            away: false,
        })
    }
}

/// In the units of the parent.
fn ring_radius(frame: &Frame, sight: &Sight) -> f64 {
    let lengths = (0..3).map(|axis| frame.parent.col(axis).truncate().length());
    let radius = match frame.subject.axes {
        Axes::Object => ARC,
        Axes::World => WIDE_ARC,
    };
    sight.size * radius * 3.0 / lengths.sum::<f64>()
}

/// Draws a handle, even one that is hard to pull from here. `None` if a part of it
/// is behind the camera.
fn part(frame: &Frame, sight: &Sight, handle: Handle) -> Option<Part> {
    let center = frame.center();
    let at = |by: DVec3| sight.project(center + by * sight.size);
    let (form, at) = match handle {
        Handle::Move(axis) => {
            let way = frame.way(axis);
            let [start, head] = ARROW;
            let form = Form::Arrow([at(way * start)?, at(way * head)?]);
            (form, at(way * (start + head) * 0.5)?)
        }
        Handle::Size(axis) => {
            let end = center + frame.own(axis).normalize_or_zero() * sight.size;
            (cube(frame, sight, end, 1.0)?, sight.project(end)?)
        }
        Handle::All => (cube(frame, sight, center, 1.25)?, at(DVec3::ZERO)?),
        Handle::Plane(axis) => {
            let [u, v] = others(axis).map(|other| frame.way(other) * sight.sides[other]);
            let [near, far] = SQUARE;
            let form = Form::Square([
                at(u * near + v * near)?,
                at(u * far + v * near)?,
                at(u * far + v * far)?,
                at(u * near + v * far)?,
            ]);
            (form, at((u + v) * (near + far) * 0.5)?)
        }
        Handle::Turn(axis) => {
            let around = frame.spin(axis).around;
            let place = wide(frame.subject.transform.position);
            let radius = ring_radius(frame, sight);
            // The middle of the arc is between the two other arrows.
            let middle = others(axis)
                .map(|other| frame.way(other) * sight.sides[other])
                .into_iter()
                .sum::<DVec3>();
            let middle = frame.inverse.transform_vector3(middle);
            let middle = middle.reject_from(around).try_normalize();
            let middle = middle.unwrap_or_else(|| around.any_orthonormal_vector());
            let point = |angle: f64| {
                let arm = DQuat::from_axis_angle(around, angle) * middle;
                sight.project(frame.parent.transform_point3(place + arm * radius))
            };
            let points = (0..=ARC_PARTS)
                .map(|part| point((part as f64 / ARC_PARTS as f64 * 2.0 - 1.0) * ARC_REACH))
                .collect::<Option<Vec<_>>>()?;
            (Form::Arc(points), point(0.0)?)
        }
    };
    Some(Part { handle, form, at })
}

/// A cube along the axes of the object, larger than [`CUBE`] by `larger`.
fn cube(frame: &Frame, sight: &Sight, center: DVec3, larger: f64) -> Option<Form> {
    let half = sight.size * f64::from(CUBE / LENGTH) * larger;
    let axes: [DVec3; 3] = array::from_fn(|axis| frame.own(axis).normalize_or_zero() * half);
    let eye = sight.view.camera.position.as_dvec3();
    let mut faces = Vec::new();
    for axis in 0..3 {
        for side in [-1.0, 1.0] {
            let out = axes[axis] * side;
            let [u, v] = others(axis).map(|other| axes[other]);
            let middle = center + out;
            let toward = if sight.view.is_flat() {
                -sight.look
            } else {
                eye - middle
            };
            if out.dot(toward) <= 0.0 {
                continue;
            }
            let corner = |a: f64, b: f64| sight.project(middle + u * a + v * b);
            let corners = [
                corner(-1.0, -1.0)?,
                corner(1.0, -1.0)?,
                corner(1.0, 1.0)?,
                corner(-1.0, 1.0)?,
            ];
            let light = DVec3::new(0.35, 0.85, 0.4).normalize().dot(out / half);
            faces.push((corners, 0.8 + 0.2 * light as f32));
        }
    }
    let corners = faces.iter().flat_map(|(corners, _)| *corners).collect();
    Some(Form::Cube(hull(corners), faces))
}

/// What a drag gave so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Pulled {
    pub transform: Transform,
    /// Meters moved, the size in meters, degrees turned or the factor of
    /// everything, as [`Handle::amounts`] tells how many.
    pub amounts: [f64; 2],
}

/// A handle being pulled.
#[derive(Debug, Clone)]
pub struct Drag {
    /// As it was when the handle was taken.
    frame: Frame,
    sight: Sight,
    handle: Handle,
    motion: Motion,
    /// By the mouse so far, before any rounding.
    pulled: [f64; 2],
    /// Too far from the ring to snap.
    away: bool,
}

#[derive(Debug, Clone)]
enum Motion {
    Along {
        origin: DVec3,
        direction: DVec3,
        from: f64,
    },
    Across {
        ways: [DVec3; 2],
        normal: DVec3,
        from: DVec3,
    },
    /// The mouse goes around the center, inside of the parent.
    Follow {
        center: DVec3,
        normal: DVec3,
        /// Where it was taken, seen from the center.
        across: DVec3,
        /// Radians so far, to count more than half a turn.
        last: f64,
    },
    /// The mouse goes along the picture: with a ring seen from its edge, inside
    /// of the parent, or to size everything.
    Pull {
        center: DVec3,
        normal: DVec3,
        from: DVec3,
        pull: DVec3,
        /// As in `Follow`.
        across: DVec3,
    },
}

impl Motion {
    fn along(line: &Line, origin: DVec3, direction: DVec3) -> Option<Self> {
        Some(Self::Along {
            origin,
            direction,
            from: line.along(origin, direction)?,
        })
    }
}

impl Drag {
    pub fn handle(&self) -> Handle {
        self.handle
    }

    /// Follows the mouse. `None` where it says nothing, such as above the
    /// horizon: keep the last one.
    pub fn update(&mut self, ray: Ray, manner: Manner) -> Option<Pulled> {
        self.pulled = self.measure(ray)?;
        Some(self.again(manner))
    }

    /// With the mouse where it was the last time.
    pub fn again(&self, manner: Manner) -> Pulled {
        self.with(self.pulled, manner, Rounding::of(manner))
    }

    fn with(&self, [a, b]: [f64; 2], manner: Manner, rounding: Rounding) -> Pulled {
        let (transform, amounts) = match self.handle {
            Handle::Move(axis) => {
                let (moved, [a]) = self.frame.slide([(axis, a)], manner.snap, rounding);
                (moved, [a, 0.0])
            }
            Handle::Plane(axis) => {
                let [u, v] = others(axis);
                self.frame.slide([(u, a), (v, b)], manner.snap, rounding)
            }
            Handle::Size(axis) => {
                let both = if manner.centered { 2.0 } else { 1.0 };
                let size = self.size(axis) + a * both;
                let (sized, size) = self.frame.stretch(axis, size, manner, rounding);
                (sized, [size, 0.0])
            }
            Handle::Turn(axis) => {
                let snap = manner.snap.filter(|_| !self.away);
                let snap = snap.map(|snap| snap.degrees);
                let (turned, degrees) = self.frame.turn(axis, a, snap, rounding);
                (turned, [degrees, 0.0])
            }
            Handle::All => {
                let (grown, factor) = self.frame.grow(a.exp2(), manner.snap, rounding);
                (grown, [factor, 0.0])
            }
        };
        Pulled { transform, amounts }
    }

    /// What was typed instead, in the units of [`Pulled::amounts`]. What is left
    /// out is as if it was not pulled. `None` if it cannot be.
    pub fn exactly(&self, amounts: &[f64], manner: Manner) -> Option<Pulled> {
        let positive = matches!(self.handle, Handle::Size(_) | Handle::All);
        let fits = |v: &f64| v.is_finite() && v.abs() <= MOST && (!positive || *v > 0.0);
        if amounts.is_empty() || amounts.len() > self.handle.amounts() {
            return None;
        }
        if !amounts.iter().all(fits) {
            return None;
        }
        let a = amounts[0];
        let b = amounts.get(1).copied().unwrap_or(0.0);
        let manner = Manner {
            snap: None,
            ..manner
        };
        let (transform, amounts) = match self.handle {
            Handle::Size(axis) => {
                let (sized, size) = self.frame.stretch(axis, a, manner, Rounding::Exact);
                (sized, [size, 0.0])
            }
            Handle::All => {
                let (grown, factor) = self.frame.grow(a, None, Rounding::Exact);
                (grown, [factor, 0.0])
            }
            _ => return Some(self.with([a, b], manner, Rounding::Exact)),
        };
        Some(Pulled { transform, amounts })
    }

    /// The handle in the hand, for an entity that is now at `pulled`.
    pub fn part(&self, pulled: &Pulled, view: &View, viewport: Vec2) -> Option<Part> {
        let frame = self.frame.with(&pulled.transform);
        let mut sight = Sight::new(&frame, view, viewport)?;
        sight.sides = self.sight.sides;
        let Handle::Size(axis) = self.handle else {
            return part(&frame, &sight, self.handle);
        };
        // It goes with the face, which the center does not do.
        let before = self.frame.transform();
        let moved = wide(pulled.transform.position) - wide(before.position);
        let grown = f64::from(pulled.transform.scale[axis]) - f64::from(before.scale[axis]);
        let (_, high) = self.frame.subject.bounds?;
        let own = self.frame.own(axis);
        let way = own.normalize_or_zero();
        let by = self.frame.parent.transform_vector3(moved).dot(way)
            + grown * f64::from(high[axis]) * own.length();
        let end = self.frame.center() + way * (self.sight.size + by);
        Some(Part {
            handle: self.handle,
            form: cube(&frame, &sight, end, 1.0)?,
            at: sight.project(end)?,
        })
    }

    /// The whole ring of a turn, and the arms where it started and where it is.
    /// `None` for the other handles.
    pub fn ring(&self, degrees: f64, view: &View, viewport: Vec2) -> Option<Ring> {
        let (Motion::Follow { across, .. } | Motion::Pull { across, .. }) = &self.motion else {
            return None;
        };
        let Handle::Turn(axis) = self.handle else {
            return None;
        };
        let sight = Sight::new(&self.frame, view, viewport)?;
        let around = self.frame.spin(axis).around;
        let place = wide(self.frame.transform().position);
        let radius = ring_radius(&self.frame, &sight);
        let point = |degrees: f64, far: f64| {
            let arm = DQuat::from_axis_angle(around, degrees.to_radians()) * *across;
            let point = place + arm * radius * far;
            sight.project(self.frame.parent.transform_point3(point))
        };
        let turn = |part: usize| 360.0 * part as f64 / RING_PARTS as f64;
        let line = (0..=RING_PARTS).map(|part| point(turn(part), 1.0));
        // More than a whole turn covers it all.
        let swept = degrees.clamp(-360.0, 360.0);
        let parts = (swept.abs() / 4.0).ceil().max(1.0) as usize;
        let sweep = (0..=parts).map(|part| point(swept * part as f64 / parts as f64, 1.0));
        Some(Ring {
            center: sight.project(self.frame.center())?,
            line: line.collect::<Option<_>>()?,
            sweep: sweep.collect::<Option<_>>()?,
        })
    }

    /// Two far points on the line that an arrow follows.
    pub fn guide(&self) -> Option<[Vec3; 2]> {
        let Motion::Along {
            origin, direction, ..
        } = self.motion
        else {
            return None;
        };
        let reach = direction * self.sight.size * 40.0;
        Some([origin - reach, origin + reach].map(|point| point.as_vec3()))
    }

    /// Of a side, when it was taken.
    fn size(&self, axis: usize) -> f64 {
        self.frame.sides()[axis] * f64::from(self.frame.transform().scale[axis])
    }

    fn measure(&mut self, ray: Ray) -> Option<[f64; 2]> {
        let mut line = Line::new(ray);
        if matches!(self.handle, Handle::Turn(_)) {
            line = line.within(self.frame.inverse);
        }
        let near = |meters: f64| (meters.abs() <= FARTHEST).then_some(meters);
        match &mut self.motion {
            Motion::Along {
                origin,
                direction,
                from,
            } => Some([near(line.along(*origin, *direction)? - *from)?, 0.0]),
            Motion::Across { ways, normal, from } => {
                let moved = line.cross(*from, *normal)? - *from;
                // They may not be at a right angle, below an uneven parent.
                let [u, v] = *ways;
                let mixed = u.dot(v);
                let by = DVec2::new(moved.dot(u), moved.dot(v));
                let apart = 1.0 - mixed * mixed;
                Some([
                    near((by.x - mixed * by.y) / apart)?,
                    near((by.y - mixed * by.x) / apart)?,
                ])
            }
            Motion::Follow {
                center,
                normal,
                across,
                last,
            } => {
                let at = line.cross(*center, *normal)? - *center;
                let angle = normal.cross(*across).dot(at).atan2(across.dot(at));
                // The same direction, in the turn closest to the last one.
                *last = angle + ((*last - angle) / TAU).round() * TAU;
                self.away = at.length() > ring_radius(&self.frame, &self.sight) * AWAY;
                Some([last.to_degrees(), 0.0])
            }
            Motion::Pull {
                center,
                normal,
                from,
                pull,
                ..
            } => {
                let pulled = (line.cross(*center, *normal)? - *from).dot(*pull);
                let turn = matches!(self.handle, Handle::Turn(_));
                Some([if turn { pulled.to_degrees() } else { pulled }, 0.0])
            }
        }
    }
}

/// What to draw during a turn, in points of the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    pub center: Vec2,
    pub line: Vec<Vec2>,
    /// From where it started to where it is.
    pub sweep: Vec<Vec2>,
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

/// The closest multiple of `size`.
fn step(value: f64, size: f64) -> f64 {
    (value / size).round() * size
}

/// As the file has it: the shortest decimal there is, and never -0.
fn short(value: f64) -> f32 {
    value as f32 + 0.0
}

/// Without what is only there because the numbers of the parent are rounded.
fn clean(way: DVec3) -> DVec3 {
    let length = way.length();
    let kept = way
        .to_array()
        .map(|v| if v.abs() < length * 1e-6 { 0.0 } else { v });
    let kept = DVec3::from_array(kept);
    let whole = kept.round();
    if whole.length_squared() == 1.0 && kept.abs_diff_eq(whole, 1e-6) {
        whole
    } else {
        kept
    }
}

/// Of each number of `Transform.scale`, as validation has them.
fn scale_limits() -> [f64; 2] {
    let schema = schema(ComponentKind::Transform);
    let field = schema.fields.iter().find(|field| field.name == "scale");
    let limits = field.and_then(|field| Some([field.min?, field.max?]));
    limits.unwrap_or([1e-4, 1e5]).map(f64::from)
}

/// The same angle, above -180 and up to 180.
fn half_turn(degrees: f64) -> f32 {
    if degrees > -180.0 && degrees <= 180.0 {
        return short(degrees);
    }
    let turns = ((degrees - 180.0) / 360.0).ceil();
    short(step(degrees - turns * 360.0, 1e-4))
}

/// The numbers of a rotation. There are always two ways to write it: the one
/// closest to `near` is what a person would expect.
fn angles(rotation: DQuat, near: [f32; 3]) -> [f32; 3] {
    let (yaw, pitch, roll) = rotation.to_euler(EulerRot::YXZ);
    let one = [pitch, yaw, roll].map(f64::to_degrees);
    let other = [180.0 - one[0], one[1] + 180.0, one[2] + 180.0];
    let apart = |axis: usize, angle: f64| {
        f64::from(half_turn(step(angle - f64::from(near[axis]), 1e-4))).abs()
    };
    let far = |angles: &[f64; 3]| (0..3).map(|axis| apart(axis, angles[axis])).sum::<f64>();
    let closest = if far(&other) < far(&one) { other } else { one };
    array::from_fn(|axis| {
        if apart(axis, closest[axis]) == 0.0 {
            near[axis]
        } else {
            half_turn(step(closest[axis], 1e-4))
        }
    })
}

/// In order.
fn others(axis: usize) -> [usize; 2] {
    [[1, 2], [0, 2], [0, 1]][axis]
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

/// Whether a point is inside of a convex shape.
fn is_inside(corners: &[Vec2], point: Vec2) -> bool {
    let next = corners.iter().cycle().skip(1);
    let sides = corners
        .iter()
        .zip(next)
        .map(|(&a, &b)| (b - a).perp_dot(point - a));
    let sides: Vec<f32> = sides.collect();
    sides.iter().all(|&side| side >= 0.0) || sides.iter().all(|&side| side <= 0.0)
}

/// The convex outline of some points.
fn hull(mut points: Vec<Vec2>) -> Vec<Vec2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup();
    let half = |points: &mut dyn Iterator<Item = Vec2>| {
        let mut line: Vec<Vec2> = Vec::new();
        for point in points {
            while let [.., a, b] = line[..]
                && (b - a).perp_dot(point - a) <= 0.0
            {
                line.pop();
            }
            line.push(point);
        }
        line.pop();
        line
    };
    let mut around = half(&mut points.iter().copied());
    around.extend(half(&mut points.iter().rev().copied()));
    around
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
        flat: false,
    };
    const PLAIN: Manner = Manner {
        snap: None,
        even: false,
        centered: false,
    };
    const BOTH: [Axes; 2] = [Axes::Object, Axes::World];

    fn view() -> View {
        from(Vec3::new(4.0, 5.0, 9.0), Vec3::new(0.5, 0.5, 0.0))
    }

    fn from(position: Vec3, to: Vec3) -> View {
        let camera = Camera {
            position,
            ..Camera::default()
        };
        View {
            camera: camera.look_at(to),
            ..View::default()
        }
    }

    /// Turned and scaled, evenly or not.
    fn parents() -> [Mat4; 3] {
        let turned = Quat::from_euler(EulerRot::YXZ, 0.7, 0.3, -0.4);
        [
            Mat4::IDENTITY,
            Mat4::from_scale_rotation_translation(Vec3::splat(2.0), turned, Vec3::X),
            Mat4::from_scale_rotation_translation(Vec3::new(0.5, 3.0, 1.5), turned, Vec3::Y),
        ]
    }

    fn turned() -> Transform {
        Transform {
            position: [0.3, 0.4, -0.2],
            rotation: [20.0, 50.0, -10.0],
            scale: [1.0, 2.0, 0.5],
        }
    }

    fn subject(transform: &Transform, parent: Mat4, axes: Axes) -> Subject {
        Subject {
            transform: transform.clone(),
            parent,
            turns: ANY,
            // Not around the origin, as in many models.
            bounds: Some((Vec3::new(-0.5, 0.0, -0.25), Vec3::new(0.5, 1.0, 0.75))),
            axes,
        }
    }

    fn gizmo(transform: &Transform, parent: Mat4, axes: Axes) -> Gizmo {
        Gizmo::new(subject(transform, parent, axes), &view(), SIZE).unwrap()
    }

    /// A ray to a point of the world.
    fn to(point: DVec3) -> Ray {
        let origin = view().camera.position;
        Ray {
            origin,
            direction: point.as_vec3() - origin,
        }
    }

    fn snapping(meters: f64, degrees: f64) -> Manner {
        Manner {
            snap: Some(Snap { meters, degrees }),
            ..PLAIN
        }
    }

    /// From what an entity has inside to the world.
    fn world(parent: Mat4, transform: &Transform, point: Vec3) -> Vec3 {
        (parent * transform.matrix()).transform_point3(point)
    }

    fn handles(gizmo: &Gizmo) -> Vec<Handle> {
        gizmo.parts().iter().map(|part| part.handle).collect()
    }

    #[test]
    fn an_arrow_moves_as_much_as_the_mouse_and_only_that_way() {
        for (parent, axes) in parents().into_iter().flat_map(|p| BOTH.map(|a| (p, a))) {
            for axis in 0..3 {
                let start = turned();
                let gizmo = gizmo(&start, parent, axes);
                let way = gizmo.frame.way(axis);
                let from = gizmo.frame.center() + way * 0.4;
                let mut drag = gizmo.grab(Handle::Move(axis), to(from)).unwrap();
                let still = drag.update(to(from), PLAIN).unwrap();
                assert_eq!(still.transform, start);

                let end = to(from + way * 0.7);
                let moved = drag.update(end, PLAIN).unwrap();
                let place = |t: &Transform| world(parent, t, Vec3::ZERO).as_dvec3();
                let by = place(&moved.transform) - place(&start);
                assert!(by.abs_diff_eq(way * 0.7, 1e-3), "{parent} {axis}: {by}");
                assert!((moved.amounts[0] - 0.7).abs() < 1e-3);
                assert_eq!(moved.transform.rotation, start.rotation);
                assert_eq!(moved.transform.scale, start.scale);

                let snapped = drag.update(end, snapping(0.25, 15.0)).unwrap();
                let by = place(&snapped.transform) - place(&start);
                let alone = parent == Mat4::IDENTITY && axes == Axes::World;
                if alone {
                    // To the grid, and not by a step from where it was.
                    let value = snapped.transform.position[axis];
                    assert_eq!(value % 0.25, 0.0);
                } else {
                    assert!(by.abs_diff_eq(way * 0.75, 1e-3), "{parent} {axis}: {by}");
                }
                if alone {
                    for other in others(axis) {
                        let kept = moved.transform.position[other];
                        assert_eq!(kept, start.position[other]);
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_changes_while_nothing_is_pulled() {
        let start = Transform {
            position: [0.123_456_7, 1.0 / 3.0, -7.654_321],
            rotation: [20.0 / 3.0, 50.0 / 7.0, -10.0 / 3.0],
            scale: [1.0 / 3.0, 2.0 / 3.0, 1.0 / 7.0],
        };
        for (parent, axes) in parents().into_iter().flat_map(|p| BOTH.map(|a| (p, a))) {
            let gizmo = gizmo(&start, parent, axes);
            for part in gizmo.parts() {
                let ray = view().ray(part.at, SIZE);
                let mut drag = gizmo.grab(part.handle, ray).unwrap();
                for (even, centered) in [(false, false), (true, false), (false, true)] {
                    let manner = Manner {
                        snap: None,
                        even,
                        centered,
                    };
                    let still = drag.update(ray, manner).unwrap();
                    assert_eq!(still.transform, start, "{:?}", part.handle);
                }
            }
        }
    }

    #[test]
    fn a_square_moves_along_two_axes() {
        for (parent, axes) in parents().into_iter().flat_map(|p| BOTH.map(|a| (p, a))) {
            for axis in 0..3 {
                let start = turned();
                let gizmo = gizmo(&start, parent, axes);
                let [u, v] = others(axis).map(|other| gizmo.frame.way(other));
                let from = gizmo.frame.center() + (u + v) * 0.3;
                let mut drag = gizmo.grab(Handle::Plane(axis), to(from)).unwrap();
                let by = u * 0.5 - v * 0.2;
                let moved = drag.update(to(from + by), PLAIN).unwrap();
                let place = |t: &Transform| world(parent, t, Vec3::ZERO);
                let found = (place(&moved.transform) - place(&start)).as_dvec3();
                assert!(found.abs_diff_eq(by, 2e-3), "{axis}: {found} {by}");
                let [a, b] = moved.amounts;
                assert!((a - 0.5).abs() < 2e-3 && (b + 0.2).abs() < 2e-3);
                let typed = drag.exactly(&[0.5, -0.2], PLAIN).unwrap();
                let found = (place(&typed.transform) - place(&start)).as_dvec3();
                assert!(found.abs_diff_eq(by, 2e-3));
            }
        }
    }

    #[test]
    fn a_cube_moves_its_face_and_the_opposite_one_stays() {
        for (parent, axes) in parents().into_iter().flat_map(|p| BOTH.map(|a| (p, a))) {
            for axis in 0..3 {
                let start = turned();
                let gizmo = gizmo(&start, parent, axes);
                let (low, high) = gizmo.frame.subject.bounds.unwrap();
                let middle = (low + high) * 0.5;
                let face = |t: &Transform, corner: Vec3| {
                    let mut point = middle;
                    point[axis] = corner[axis];
                    world(parent, t, point)
                };
                let way = gizmo.frame.own(axis).normalize();
                let tip = gizmo.frame.center() + way * gizmo.sight.size;
                let mut drag = gizmo.grab(Handle::Size(axis), to(tip)).unwrap();
                let end = to(tip + way * 0.3);
                let sized = drag.update(end, PLAIN).unwrap();
                let shift = |t: &Transform, corner| face(t, corner) - face(&start, corner);
                let error = shift(&sized.transform, low).length();
                assert!(error < 2e-4, "{axis}: the other face moved {error}");
                let moved = shift(&sized.transform, high).as_dvec3();
                assert!(moved.abs_diff_eq(way * 0.3, 1e-3), "{axis}: {moved}");
                let side = |t| f64::from(face(t, high).distance(face(t, low)));
                assert!((sized.amounts[0] - side(&sized.transform)).abs() < 1e-3);
                for other in others(axis) {
                    assert_eq!(sized.transform.scale[other], start.scale[other]);
                }

                // Alt: both faces, and the middle stays.
                let centered = Manner {
                    centered: true,
                    ..PLAIN
                };
                let both = drag.update(end, centered).unwrap().transform;
                let moved = shift(&both, high).as_dvec3();
                assert!(moved.abs_diff_eq(way * 0.3, 1e-3), "{axis}: {moved}");
                assert!((shift(&both, high) + shift(&both, low)).length() < 3e-4);

                // Shift: the others by the same factor, from the same face.
                let even = Manner {
                    even: true,
                    ..PLAIN
                };
                let whole = drag.update(end, even).unwrap().transform;
                let factor = whole.scale[axis] / start.scale[axis];
                for other in 0..3 {
                    let own = whole.scale[other] / start.scale[other];
                    assert!((own - factor).abs() < 1e-3, "{axis}: {own} {factor}");
                }
                assert!(shift(&whole, low).length() < 3e-4);

                // The steps are of the size and not of the scale.
                let snapped = drag.update(end, snapping(0.25, 15.0)).unwrap();
                let steps = side(&snapped.transform) / 0.25;
                assert!((steps - steps.round()).abs() < 2e-3, "{axis}: {steps}");
                let typed = drag.exactly(&[1.2], PLAIN).unwrap();
                assert!((side(&typed.transform) - 1.2).abs() < 1e-3);
                assert!(shift(&typed.transform, low).length() < 2e-4);
            }
        }
    }

    #[test]
    fn a_size_never_gets_to_nothing_nor_past_the_limits() {
        let start = Transform::default();
        let gizmo = gizmo(&start, Mat4::IDENTITY, Axes::Object);
        for axis in 0..3 {
            let way = DVec3::AXES[axis];
            let tip = way * gizmo.sight.size;
            let mut drag = gizmo.grab(Handle::Size(axis), to(tip)).unwrap();
            let least = drag.update(to(tip - way * 3.0), PLAIN).unwrap();
            assert_eq!(least.transform.scale[axis], 0.001);
            let least = drag
                .update(to(tip - way * 3.0), snapping(0.25, 15.0))
                .unwrap();
            assert_eq!(least.transform.scale[axis], 0.25);
            let most = drag.exactly(&[900_000.0], PLAIN).unwrap();
            assert_eq!(most.transform.scale[axis], 100_000.0);
            assert_eq!(most.amounts[0], 100_000.0);
            for wrong in [0.0, -1.0, f64::NAN, 1e9] {
                assert_eq!(drag.exactly(&[wrong], PLAIN), None, "{wrong}");
            }
            assert_eq!(drag.exactly(&[1.0, 2.0], PLAIN), None);
            assert_eq!(drag.exactly(&[], PLAIN), None);
        }

        let edge = Transform {
            scale: [100_000.0, 0.0001, 1.0],
            ..Transform::default()
        };
        let gizmo = self::gizmo(&edge, Mat4::IDENTITY, Axes::Object);
        let drag = gizmo.grab(Handle::All, to(DVec3::ZERO)).unwrap();
        for factor in [2.0, 0.5] {
            let grown = drag.exactly(&[factor], PLAIN).unwrap().transform;
            assert_eq!(grown.scale, edge.scale, "one of them is at its limit");
        }
    }

    #[test]
    fn the_middle_cube_sizes_everything_in_proportion() {
        let start = turned();
        let gizmo = gizmo(&start, Mat4::IDENTITY, Axes::Object);
        let center = gizmo.frame.center();
        let pull = (gizmo.sight.right + gizmo.sight.up).normalize() * gizmo.sight.size;
        let mut drag = gizmo.grab(Handle::All, to(center)).unwrap();
        let doubled = drag.update(to(center + pull), PLAIN).unwrap();
        for axis in 0..3 {
            let factor = doubled.transform.scale[axis] / start.scale[axis];
            assert!((factor - 2.0).abs() < 1e-3, "{doubled:?}");
        }
        assert_eq!(doubled.transform.position, start.position);
        // The longest side, of 2 meters, goes to the grid.
        let snapped = drag.update(to(center + pull * 0.2), snapping(0.25, 15.0));
        assert_eq!(snapped.unwrap().transform.scale, [1.125, 2.25, 0.5625]);
    }

    #[test]
    fn an_arc_turns_by_the_angle_of_the_mouse() {
        let start = turned();
        for (parent, axes) in parents().into_iter().flat_map(|p| BOTH.map(|a| (p, a))) {
            for axis in 0..3 {
                let gizmo = gizmo(&start, parent, axes);
                let normal = gizmo.frame.spin(axis).around;
                let u = normal.any_orthonormal_vector();
                let place = wide(start.position);
                let radius = ring_radius(&gizmo.frame, &gizmo.sight);
                let at = |degrees: f64, far: f64| {
                    let arm = DQuat::from_axis_angle(normal, degrees.to_radians()) * u;
                    to(gizmo
                        .frame
                        .parent
                        .transform_point3(place + arm * radius * far))
                };
                let mut drag = gizmo.grab(Handle::Turn(axis), at(0.0, 1.0)).unwrap();
                if !matches!(drag.motion, Motion::Follow { .. }) {
                    continue;
                }
                let still = drag.update(at(0.0, 1.0), PLAIN).unwrap();
                assert_eq!(still.transform, start);
                let spun = |degrees: f64| {
                    DQuat::from_axis_angle(normal, degrees.to_radians()) * orientation(&start)
                };
                let apart = |t: &Transform, degrees: f64| {
                    let turned = orientation(t);
                    turned.angle_between(spun(degrees)).to_degrees()
                };
                let now = drag.update(at(40.0, 1.0), PLAIN).unwrap();
                assert!(apart(&now.transform, 40.0) < 0.01, "{axis} {axes:?}");
                assert!((now.amounts[0] - 40.0).abs() < 0.01);
                assert_eq!(now.transform.position, start.position);

                // Near the ring it snaps, and away from it it is free.
                let snapped = drag.update(at(40.0, 1.0), snapping(0.1, 15.0)).unwrap();
                if gizmo.frame.spin(axis).number.is_none() {
                    assert!(apart(&snapped.transform, 45.0) < 0.01);
                }
                let free = drag.update(at(40.0, 2.0), snapping(0.1, 15.0)).unwrap();
                assert!(apart(&free.transform, 40.0) < 0.01);

                // Past half a turn, without jumping back.
                for degrees in [120.0, 200.0, 280.0, 350.0, 370.0] {
                    let now = drag.update(at(degrees, 1.0), PLAIN).unwrap();
                    assert!((now.amounts[0] - degrees).abs() < 0.02);
                    assert!(apart(&now.transform, degrees) < 0.02);
                }
                let typed = drag.exactly(&[-90.0], PLAIN).unwrap();
                assert!(apart(&typed.transform, -90.0) < 0.01);
            }
        }
    }

    #[test]
    fn a_plain_turn_changes_only_its_own_number() {
        for axes in BOTH {
            for axis in 0..3 {
                let start = Transform::default();
                let gizmo = gizmo(&start, Mat4::IDENTITY, axes);
                let turned = gizmo.frame.turned(axis, 130.0).0;
                let mut expected = [0.0; 3];
                expected[axis] = 130.0;
                assert_eq!(turned.rotation, expected, "{axes:?} {axis}");
            }
        }
        // To the closest multiple, whatever it was.
        let start = Transform {
            rotation: [0.0, 7.0, 0.0],
            ..Transform::default()
        };
        let frame = gizmo(&start, Mat4::IDENTITY, Axes::Object).frame;
        let (turned, by) = frame.turn(1, 10.0, Some(15.0), Rounding::Exact);
        assert_eq!((turned.rotation, by), ([0.0, 15.0, 0.0], 8.0));
    }

    #[test]
    fn the_numbers_of_a_turn_go_on_from_the_last_ones() {
        // Straight up and beyond, where the angles could be written in two ways.
        for (axes, axis) in BOTH.into_iter().flat_map(|a| (0..3).map(move |i| (a, i))) {
            let start = turned();
            let frame = gizmo(&start, Mat4::IDENTITY, axes).frame;
            let mut last = start.clone();
            for degrees in 1..=360 {
                let (now, _) = frame.turned(axis, f64::from(degrees));
                let near = angles(orientation(&now), last.rotation);
                let same = orientation(&Transform {
                    rotation: near,
                    ..now.clone()
                });
                assert!(same.angle_between(orientation(&now)).abs() < 1e-5);
                last = now;
            }
            assert_eq!(last.rotation, start.rotation, "{axes:?} {axis}: all around");
        }
    }

    #[test]
    fn a_ring_seen_from_its_edge_is_pulled_sideways() {
        let view = from(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
        let start = Transform::default();
        let subject = subject(&start, Mat4::IDENTITY, Axes::Object);
        let gizmo = Gizmo::new(subject, &view, SIZE).unwrap();
        let ray = |x: f32| view.ray(Vec2::new(640.0 + x, 360.0), SIZE);
        let mut drag = gizmo.grab(Handle::Turn(1), ray(0.0)).unwrap();
        // The near side goes right with the mouse, one ring radius per radian.
        let turned = drag.update(ray(LENGTH * ARC as f32), PLAIN).unwrap();
        let yaw = turned.transform.rotation[1];
        assert!((yaw - 57.3).abs() < 0.1, "{turned:?}");
        let near = turned.transform.matrix().transform_point3(Vec3::Z);
        assert!(near.x > 0.5);
        // What is drawn turns the same way, from the near side.
        let ring = drag.ring(20.0, &view, SIZE).unwrap();
        assert!(ring.sweep[ring.sweep.len() - 1].x > ring.sweep[0].x + 10.0);
    }

    #[test]
    fn snapped_values_are_the_shortest_decimals() {
        for (size, decimals) in [(0.25, 2), (0.1, 1), (15.0, 0), (0.05, 2), (0.001, 3)] {
            for multiple in -2000..=2000 {
                let value = short(step(f64::from(multiple) * size + size * 0.3, size));
                let expected: f32 = format!("{:.decimals$}", f64::from(multiple) * size)
                    .parse()
                    .unwrap();
                assert_eq!(value, expected);
                assert!(value != 0.0 || value.is_sign_positive());
            }
        }
        let snap = Snap {
            meters: 0.25,
            degrees: 15.0,
        };
        let place = snap.place(Vec3::new(0.3, -0.1, 7.9));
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
        let of = |record: &EntityRecord, transform: &Transform, axes| {
            let subject = Subject {
                turns: Turns::of(record),
                bounds: None,
                ..subject(transform, Mat4::IDENTITY, axes)
            };
            Gizmo::new(subject, &view(), SIZE).unwrap()
        };
        let plain = entity(Vec::new());
        let camera = entity(vec![ComponentKind::Camera.default_data()]);
        let walker = entity(vec![ComponentKind::Walker.default_data()]);
        let start = Transform {
            rotation: [80.0, 30.0, 0.0],
            ..Transform::default()
        };
        for axes in BOTH {
            let turns = |record| -> Vec<usize> {
                let axis = |handle| match handle {
                    Handle::Turn(axis) => Some(axis),
                    _ => None,
                };
                let found = handles(&of(record, &Transform::default(), axes));
                found.into_iter().filter_map(axis).collect()
            };
            assert_eq!(turns(&plain), [0, 1, 2]);
            assert_eq!(turns(&camera), [0, 1]);
            assert_eq!(turns(&walker), [1]);

            // One number at a time, or a camera would roll. It stops straight up.
            let frame = of(&camera, &start, axes).frame;
            assert_eq!(frame.turned(1, 20.0).0.rotation, [80.0, 50.0, 0.0]);
            let (up, by) = frame.turned(0, 50.0);
            assert_eq!((up.rotation, by), ([90.0, 30.0, 0.0], 10.0));
            assert!(!frame.turns(2));
        }
    }

    #[test]
    fn what_has_no_size_has_no_cubes() {
        let mut lamp = subject(&turned(), Mat4::IDENTITY, Axes::Object);
        lamp.bounds = None;
        let gizmo = Gizmo::new(lamp.clone(), &view(), SIZE).unwrap();
        let sizes = |gizmo: &Gizmo| {
            let found = handles(gizmo).into_iter();
            found
                .filter(|handle| matches!(handle, Handle::Size(_) | Handle::All))
                .count()
        };
        assert_eq!(sizes(&gizmo), 0);
        for handle in [Handle::Size(0), Handle::All] {
            assert!(gizmo.grab(handle, to(DVec3::ZERO)).is_none());
        }
        // A floor has no height.
        lamp.bounds = Some((Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, 0.0, 0.5)));
        let floor = Gizmo::new(lamp, &view(), SIZE).unwrap();
        assert!(!handles(&floor).contains(&Handle::Size(1)));
        assert_eq!(sizes(&floor), 3);
    }

    #[test]
    fn the_mouse_takes_the_handle_it_is_over() {
        let mut count = 0;
        for (parent, axes) in parents().into_iter().flat_map(|p| BOTH.map(|a| (p, a))) {
            for eye in [
                Vec3::new(4.0, 5.0, 9.0),
                Vec3::new(-6.0, 3.0, 5.0),
                Vec3::new(3.0, -4.0, -6.0),
                Vec3::new(0.4, 0.6, 5.0),
                Vec3::new(0.5, 9.0, 0.6),
            ] {
                let view = from(eye, Vec3::new(0.5, 0.5, 0.0));
                let subject = subject(&turned(), parent, axes);
                let gizmo = Gizmo::new(subject, &view, SIZE).unwrap();
                for part in gizmo.parts() {
                    let found = gizmo.handle_at(part.at);
                    if found == Some(part.handle) {
                        count += 1;
                    } else {
                        // Something else may be over it, but then there is more of
                        // it to take.
                        assert!(
                            !matches!(part.handle, Handle::Size(_) | Handle::All),
                            "{found:?} is over {:?} from {eye}",
                            part.handle
                        );
                    }
                    assert!(gizmo.grab(part.handle, view.ray(part.at, SIZE)).is_some());
                }
                assert_eq!(gizmo.handle_at(Vec2::ZERO), None);
            }
        }
        assert!(count > 200, "{count}");
    }

    #[test]
    fn a_handle_that_is_hard_to_pull_from_here_is_not_offered() {
        let view = from(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
        let start = Transform::default();
        let subject = subject(&start, Mat4::IDENTITY, Axes::Object);
        let gizmo = Gizmo::new(subject.clone(), &view, SIZE).unwrap();
        let mut found = handles(&gizmo);
        found.sort_by_key(|handle| handle.name());
        // Only what is across the view, or flat to it.
        let (x, y, z) = (0, 1, 2);
        let expected = [
            Handle::All,
            Handle::Size(x),
            Handle::Size(y),
            Handle::Turn(z),
            Handle::Move(x),
            Handle::Plane(z),
            Handle::Move(y),
        ];
        assert_eq!(found, expected);
        let behind = from(Vec3::new(0.0, 0.0, -5.0), Vec3::new(0.0, 0.0, -9.0));
        assert!(Gizmo::new(subject, &behind, SIZE).is_none());
    }

    #[test]
    fn it_is_the_same_size_from_any_distance() {
        for far in [1.0, 5.0, 60.0] {
            let view = from(Vec3::new(0.4, 0.5, 0.8).normalize() * far, Vec3::ZERO);
            let start = Transform::default();
            let gizmo =
                Gizmo::new(subject(&start, Mat4::IDENTITY, Axes::Object), &view, SIZE).unwrap();
            let center = gizmo.center().unwrap();
            for part in gizmo.parts() {
                let distance = part.at.distance(center);
                assert!(distance < LENGTH * 1.3, "{far}: {part:?}");
            }
        }
    }
}
