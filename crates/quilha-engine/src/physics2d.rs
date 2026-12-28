//! What is solid in 2D, in the XY plane, and how it moves.
//!
//! The same rules as [`Physics`](crate::Physics), over a world of its own: the
//! two never touch each other.

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Mat3, Mat4, Vec2, Vec3};
use quilha_core::FIXED_DT;
use rapier2d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier2d::dynamics::{
    CoefficientCombineRule, ImpulseJointHandle, RevoluteJointBuilder, RigidBody, RigidBodyBuilder,
    RigidBodyHandle, RigidBodySet, RigidBodyType,
};
use rapier2d::geometry::{
    Collider, ColliderBuilder, ColliderHandle, Group, InteractionGroups, InteractionTestMode, Ray,
    Shape,
};
use rapier2d::math::{Pose, Vector};
use rapier2d::parry::bounding_volume::BoundingVolume;
use rapier2d::parry::query::{ShapeCastOptions, contact};
use rapier2d::pipeline::{PhysicsWorld, QueryFilter, QueryFilterFlags, QueryPipeline};

use crate::Walker2dState;
use crate::physics::{GRAVITY, matrix_above};
use crate::scene::{
    BallCollider2d, Body2d, BoxCollider2d, Hinge2d, Motion, Transform, Walker2d, descend,
};

/// Everything solid, and the bodies of walkers.
const WORLD: Group = Group::GROUP_1;
const WALKER: Group = Group::GROUP_2;

/// Kilograms of a walker: what it weighs on what it stands on, and pushes with.
const WALKER_MASS: f32 = 70.0;
/// Kilograms a walker pushes at its full speed. Something heavier moves as much
/// slower as it is heavier.
const PUSH_MASS: f32 = 16.0;
/// Part of a unit normal that is sideways for a touch to push, not to stand on.
const SIDE: f32 = 0.35;
/// Meters a walker keeps from what is around it.
const WALKER_GAP: f32 = 0.01;
/// Part of the movement asked for below which a walker is held by something.
const STUCK: f32 = 0.1;
/// Meters deeper into something loose that do not matter.
const GRAZE: f32 = 1e-3;
/// Meters down that a walker without ground is tried: held if it goes less than
/// a tenth of them.
const PROBE: f32 = 0.01;
/// Meters per second a speed changes by at once that count as an [`Impact2d`].
const IMPACT_SPEED: f32 = 0.8;
/// Meters in one step. What goes farther was put there, and hits nothing on
/// its way.
const LEAP: f32 = 1.0;
/// Meters. Limits hold for scene files, but a game can write anything.
const SIZES: (f32, f32) = (1e-4, 1e6);

/// Where a ray first hits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit2d {
    pub entity: Entity,
    /// Meters from the start of the ray.
    pub distance: f32,
    pub point: Vec2,
    /// Away from the surface, of unit length.
    pub normal: Vec2,
}

/// Something dynamic that was hit in the last step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impact2d {
    pub entity: Entity,
    pub point: Vec2,
    /// Meters per second its speed changed by.
    pub speed: f32,
}

/// The bodies and colliders of a scene, in 2D. Angles are in radians and turn
/// from `+X` to `+Y`. An entity it returns is the one with the [`Body2d`] or
/// [`Walker2d`] of what was found, or with the collider itself if there is none
/// above it.
pub struct Physics2d {
    rapier: PhysicsWorld,
    // Never a `HashMap`: the order of its elements changes between runs.
    bodies: BTreeMap<Entity, BodyRecord>,
    colliders: BTreeMap<(Entity, Kind), ColliderRecord>,
    impacts: Vec<Impact2d>,
    /// Counts calls to `sync`, to tell what is gone.
    tick: u64,
}

/// What a walker did in one step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Walked2d {
    /// From where it was, in world meters.
    pub moved: Vec2,
    pub grounded: bool,
    /// Only because the ground is near: what it touches is an edge or too steep.
    pub leaning: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mover {
    Dynamic,
    Kinematic,
    Walker,
}

struct BodyRecord {
    handle: RigidBodyHandle,
    mover: Mover,
    /// World matrix of the parent.
    above: Mat4,
    /// The `Transform` as this module last read or wrote it.
    known: Transform,
    /// From the entity to its body, which has no scale: that and any shear.
    stretch: Mat4,
    /// Where the body was when `known` was last read: while it does not move,
    /// nothing is written over what the scene says.
    rest: Pose,
    hinge: Option<Hinge>,
    /// Meters per second a walker gave it since the last step, by pushing it or
    /// standing on it: that is no hit.
    given: Vector,
    seen: u64,
}

/// What holds a body by its center.
#[derive(Clone, Copy)]
struct Hinge {
    /// A fixed body without colliders.
    anchor: RigidBodyHandle,
    joint: ImpulseJointHandle,
    /// Degrees.
    limit: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Box,
    Ball,
    Walker,
}

/// What a collider was made from: when it changes, so does the collider.
#[derive(Clone, PartialEq)]
enum Form {
    Box(BoxCollider2d),
    Ball(BallCollider2d),
    Walker { height: f32, radius: f32 },
}

struct ColliderRecord {
    handle: ColliderHandle,
    form: Form,
    /// To its body, or to the world.
    place: Mat4,
    parent: Option<RigidBodyHandle>,
    /// The entity it is known by outside.
    owner: Entity,
    /// Position in the scene.
    order: usize,
    seen: u64,
}

/// Where an entity is, for those below it.
#[derive(Clone)]
struct Branch {
    matrix: Mat4,
    /// The nearest with a `Body2d` or `Walker2d`.
    owner: Option<Entity>,
    /// If that one moves, the matrix from here to its body.
    to_body: Option<Mat4>,
}

struct WantedBody {
    entity: Entity,
    mover: Mover,
    above: Mat4,
    matrix: Mat4,
    stretch: Mat4,
}

struct WantedCollider {
    entity: Entity,
    kind: Kind,
    /// Its entity, if it belongs to a body.
    body: Option<Entity>,
    place: Mat4,
    owner: Entity,
}

impl Physics2d {
    pub(crate) fn new() -> Self {
        let mut rapier = PhysicsWorld::new();
        rapier.gravity = Vector::NEG_Y * GRAVITY;
        rapier.integration_parameters.dt = FIXED_DT;
        Self {
            rapier,
            bodies: BTreeMap::new(),
            colliders: BTreeMap::new(),
            impacts: Vec::new(),
            tick: 0,
        }
    }

    /// The first solid thing on the way, up to `reach` meters. Skips sensors and
    /// what belongs to `skip`.
    pub fn cast_ray(
        &self,
        from: Vec2,
        direction: Vec2,
        reach: f32,
        skip: Option<Entity>,
    ) -> Option<RayHit2d> {
        let direction = direction.try_normalize()?;
        let others = |_: ColliderHandle, collider: &Collider| Some(owner(collider)) != skip;
        let filter = QueryFilter::new().exclude_sensors().predicate(&others);
        let ray = Ray::new(inward(from), inward(direction));
        let (handle, hit) = self
            .rapier
            .cast_ray_and_get_normal(&ray, reach, true, filter)?;
        Some(RayHit2d {
            entity: owner(self.rapier.colliders.get(handle)?),
            distance: hit.time_of_impact,
            point: outward(ray.point_at(hit.time_of_impact)),
            normal: outward(hit.normal),
        })
    }

    /// What is inside of the colliders of `entity`, in the order of the scene.
    /// It counts what does not move, but not sensors.
    pub fn overlaps(&self, entity: Entity) -> Vec<Entity> {
        let mut found = Vec::new();
        let others = |_: ColliderHandle, collider: &Collider| owner(collider) != entity;
        let filter = QueryFilter::new().exclude_sensors().predicate(&others);
        for ((own, _), record) in &self.colliders {
            if *own != entity && record.owner != entity {
                continue;
            }
            let Some(collider) = self.rapier.colliders.get(record.handle) else {
                continue;
            };
            let inside =
                self.rapier
                    .intersect_shape(*collider.position(), collider.shape(), filter);
            found.extend(inside.map(|(handle, other)| (self.order(handle), owner(other))));
        }
        found.sort_unstable();
        let mut distinct = Vec::new();
        for (_, entity) in found {
            if !distinct.contains(&entity) {
                distinct.push(entity);
            }
        }
        distinct
    }

    /// Meters per second of its center of mass, and radians per second.
    pub fn velocity(&self, body: Entity) -> Option<(Vec2, f32)> {
        let body = self.rapier.bodies.get(self.bodies.get(&body)?.handle)?;
        Some((outward(body.linvel()), body.angvel()))
    }

    /// Of a dynamic body: the others go where the game puts them. See
    /// [`Self::velocity`] for the units.
    pub fn set_velocity(&mut self, body: Entity, linear: Vec2, angular: f32) {
        if linear.is_finite()
            && angular.is_finite()
            && let Some(body) = self.dynamic_mut(body)
        {
            body.set_linvel(inward(linear), true);
            body.set_angvel(angular, true);
        }
    }

    /// Kilograms, or `None` if the body is not dynamic.
    pub fn mass(&self, body: Entity) -> Option<f32> {
        let record = self.bodies.get(&body)?;
        let body = self.rapier.bodies.get(record.handle)?;
        (record.mover == Mover::Dynamic).then(|| body.mass())
    }

    /// The hits of the last step.
    pub fn impacts(&self) -> &[Impact2d] {
        &self.impacts
    }

    /// Without a step there are no hits, and the old ones do not count twice.
    pub(crate) fn forget_impacts(&mut self) {
        self.impacts.clear();
    }

    /// Puts a body or a walker elsewhere, at rest, with no trail between the two
    /// places. `position` and `angle` are in the world; a walker stays upright.
    /// Also moves what has no body, which the next step finds there.
    pub fn place(&mut self, world: &mut World, entity: Entity, position: Vec2, angle: f32) {
        if !position.is_finite() || !angle.is_finite() {
            return;
        }
        let Some(mut transform) = world.get::<Transform>(entity).cloned() else {
            return;
        };
        let above = matrix_above(world, entity);
        let z = (above * transform.matrix()).w_axis.z;
        let local = above.inverse().transform_point3(position.extend(z));
        if !local.is_finite() {
            return;
        }
        transform.position[0] = local.x;
        transform.position[1] = local.y;
        let walks = world.get::<Walker2d>(entity).is_some();
        if walks {
            // What it was doing stayed where it was.
            world.entity_mut(entity).remove::<Walker2dState>();
        } else {
            transform.rotation[2] = local_angle(above, angle).to_degrees();
        }
        if let Some(mut place) = world.get_mut::<Transform>(entity) {
            *place = transform.clone();
        }
        stop_motion(world, entity);

        let Some(record) = self.bodies.get_mut(&entity) else {
            return;
        };
        let matrix = above * transform.matrix();
        let pose = rigid(matrix);
        record.known = transform;
        record.above = above;
        record.rest = pose;
        let handle = record.handle;
        let Some(body) = self.rapier.bodies.get_mut(handle) else {
            return;
        };
        jump(body, pose);
        self.hinge_again(entity);
        for collider in self.colliders_of(handle) {
            self.show(collider);
        }
    }

    /// Makes the bodies and colliders match `world`. After it, rays and the other
    /// queries see what was created or put elsewhere.
    pub(crate) fn sync(&mut self, world: &mut World) {
        // A 3D scene pays nothing for this.
        let empty = self.bodies.is_empty() && self.colliders.is_empty();
        if empty
            && !any::<BoxCollider2d>(world)
            && !any::<BallCollider2d>(world)
            && !any::<Body2d>(world)
            && !any::<Walker2d>(world)
        {
            return;
        }
        self.tick += 1;
        let (bodies, colliders) = self.wanted(world);
        for body in bodies {
            self.sync_body(world, body);
        }
        for (order, collider) in colliders.into_iter().enumerate() {
            self.sync_collider(world, collider, order);
        }
        self.remove_gone(world);
    }

    /// Advances one fixed step: what is dynamic moves and its `Transform` follows.
    pub(crate) fn step(&mut self, world: &mut World) {
        self.sync(world);
        self.impacts.clear();
        if self.bodies.is_empty() {
            return;
        }
        let before: Vec<(Entity, RigidBodyHandle, Vector, Vector)> = self
            .bodies
            .iter_mut()
            .filter(|(_, record)| record.mover == Mover::Dynamic)
            .filter_map(|(&entity, record)| {
                let given = std::mem::take(&mut record.given);
                let body = self.rapier.bodies.get(record.handle)?;
                Some((entity, record.handle, body.linvel(), given))
            })
            .collect();
        self.rapier.step();

        for (entity, handle, before, given) in before {
            let Some(body) = self.rapier.bodies.get(handle) else {
                continue;
            };
            let falling = self.rapier.gravity * FIXED_DT;
            // With a free push it goes on at the speed it was given, and held by
            // something it goes back to the one it had: neither is a hit, nor is
            // anything in between.
            let after = body.linvel() - falling;
            let speed = distance_to_segment(after, before - given, before);
            if speed > IMPACT_SPEED {
                let point = self
                    .touching(body)
                    .unwrap_or(outward(body.center_of_mass()));
                self.impacts.push(Impact2d {
                    entity,
                    point,
                    speed,
                });
            }
            if let Some(record) = self.bodies.get_mut(&entity) {
                write_back(world, entity, record, *body.position());
            }
        }
    }

    /// Moves the capsule of `walker` by `desired`, in world meters, from `feet`:
    /// it slides along walls, climbs steps and ramps, follows the ground down,
    /// pushes what is dynamic and weighs on what it stands on. The caller writes
    /// the result to its `Transform`.
    ///
    /// With no `desired` movement, it only leaves what it is inside of. Steps and
    /// the way down count only if it was `on_ground`: in the air it just falls.
    pub(crate) fn walk(
        &mut self,
        entity: Entity,
        walker: &Walker2d,
        feet: Vec2,
        desired: Vec2,
        on_ground: bool,
    ) -> Option<Walked2d> {
        let body = self.bodies.get(&entity)?.handle;
        let capsule = self.colliders.get(&(entity, Kind::Walker))?;
        // Shared, not copied.
        let shape = self
            .rapier
            .colliders
            .get(capsule.handle)?
            .shared_shape()
            .clone();
        let slope = walker.slope.to_radians();
        let controller = KinematicCharacterController {
            offset: CharacterLength::Absolute(WALKER_GAP),
            autostep: (on_ground && walker.step > 0.0).then_some(CharacterAutostep {
                max_height: CharacterLength::Absolute(walker.step),
                min_width: CharacterLength::Absolute(0.2),
                include_dynamic_bodies: false,
            }),
            snap_to_ground: on_ground.then_some(CharacterLength::Absolute(walker.step)),
            max_slope_climb_angle: slope,
            min_slope_slide_angle: slope,
            ..Default::default()
        };
        let filter = QueryFilter::new()
            .exclude_sensors()
            .exclude_rigid_body(body)
            .groups(groups(WALKER, Group::ALL));
        let start = Pose::from_translation(inward(feet) + Vector::Y * (walker.height / 2.0));
        let mut hits = Vec::new();
        let desired = inward(desired);

        let still;
        let mut queries = self.rapier.query_pipeline_with_filter(filter);
        let reach = desired.length() + walker.step + walker.radius;
        let around = shape.compute_aabb(&start).loosened(reach);
        let kinematic = |collider: &Collider| {
            let body = collider.parent();
            body.is_some_and(|body| self.rapier.bodies[body].is_kinematic())
        };
        let beside = queries
            .intersect_aabb_conservative(around)
            .any(|(_, collider)| kinematic(collider));
        // The controller leaves what it is inside of only without a movement.
        let leave = |queries: &QueryPipeline, pose: Pose| {
            let free = KinematicCharacterController {
                snap_to_ground: None,
                ..controller
            };
            let out = free.move_shape(FIXED_DT, queries, &*shape, &pose, Vector::ZERO, |_| {});
            Pose::from_translation(out.translation) * pose
        };
        let mut pose = start;
        if beside {
            // As in `Physics::walk`: kinematic bodies would carry it along, so
            // it sees them as fixed, after leaving those that moved into it.
            let mut solid = queries;
            solid.filter.flags |=
                QueryFilterFlags::EXCLUDE_DYNAMIC | QueryFilterFlags::EXCLUDE_FIXED;
            pose = leave(&solid, start);
            still = with_kinematic_fixed(&self.rapier.bodies);
            queries.bodies = &still;
        }
        let mut go = |controller: KinematicCharacterController| {
            hits.clear();
            let done = controller.move_shape(FIXED_DT, &queries, &*shape, &pose, desired, |hit| {
                hits.push(hit);
            });
            let end = Pose::from_translation(done.translation) * pose;
            (end, done.grounded)
        };
        let (mut end, mut grounded) = go(controller);
        // Now and then the controller does not see a wall that it touches, and
        // ends centimeters inside of it.
        let mut solid = queries;
        solid.filter.flags |= QueryFilterFlags::EXCLUDE_DYNAMIC;
        let inside = |pose: Pose| {
            solid.intersect_shape(pose, &*shape).any(|(_, other)| {
                let hit = contact(&pose, &*shape, other.position(), other.shape(), 0.0);
                hit.is_ok_and(|hit| hit.is_some_and(|hit| hit.dist < 0.0))
            })
        };
        if inside(end) && !inside(pose) {
            if end.translation.y - pose.translation.y < WALKER_GAP {
                (end, grounded) = go(KinematicCharacterController {
                    autostep: None,
                    ..controller
                });
            }
            if inside(end) {
                end = leave(&solid, end);
            }
            if inside(end) {
                end = pose;
            }
        }
        let flat = |way: Vector| way.x.abs();
        if flat(end.translation - pose.translation) < flat(desired) * STUCK {
            // Between two loose things that both touch it, such as a plank and a
            // crate on it, the controller goes from one to the other without
            // moving. Along them there may be room.
            let touched = |pose: &Pose| {
                let near = shape.compute_aabb(pose).loosened(WALKER_GAP);
                let near = queries.intersect_aabb_conservative(near);
                let loose = near.filter(|(_, other)| {
                    let body = other.parent();
                    body.is_some_and(|body| self.rapier.bodies[body].is_dynamic())
                });
                let hits = loose.filter_map(|(handle, other)| {
                    let (at, other) = (other.position(), other.shape());
                    let hit = contact(pose, &*shape, at, other, WALKER_GAP);
                    Some((handle, hit.ok()??))
                });
                hits.collect::<Vec<_>>()
            };
            let before = touched(&pose);
            let along = before.iter().fold(desired, |way, (_, hit)| {
                way - hit.normal1 * way.dot(hit.normal1).max(0.0)
            });
            if before.len() > 1 && flat(along) > flat(desired) * STUCK {
                let done = controller.move_shape(FIXED_DT, &solid, &*shape, &pose, along, |_| {});
                let there = Pose::from_translation(done.translation) * pose;
                let deeper = touched(&there).iter().any(|(handle, hit)| {
                    let old = before.iter().find(|(other, _)| other == handle);
                    hit.dist < old.map_or(0.0, |(_, old)| old.dist.min(0.0)) - GRAZE
                });
                if !deeper && !inside(there) {
                    (end, grounded) = (there, done.grounded);
                }
            }
        }
        let (footing, under) = footing(&queries, &*shape, &end, walker);
        // Wedged between what is too steep to stand on, as in the notch between a
        // wall and the corner of a tilted box, it cannot fall: it stands there,
        // or it would hang in the air, unable to jump.
        let still = end.translation.y - start.translation.y > -PROBE / 10.0;
        let held = footing == Footing::None && desired.y <= 0.0 && still && {
            let fall = KinematicCharacterController {
                autostep: None,
                snap_to_ground: None,
                ..controller
            };
            let down = Vector::NEG_Y * PROBE;
            let done = fall.move_shape(FIXED_DT, &queries, &*shape, &end, down, |_| {});
            done.translation.y > -PROBE / 10.0
        };
        let grounded = held || (grounded && footing != Footing::None);
        // What it walks into, once each.
        let mut pushed: Vec<(RigidBodyHandle, f32)> = Vec::new();
        for hit in &hits {
            let Some(other) = self.rapier.colliders.get(hit.handle) else {
                continue;
            };
            let Some(handle) = other.parent() else {
                continue;
            };
            // Out of what was hit, toward the walker.
            let away = hit.hit.normal1.x;
            if away * desired.x < 0.0
                && away.abs() > SIDE
                && self.rapier.bodies[handle].is_dynamic()
                && !pushed.iter().any(|&(known, _)| known == handle)
            {
                pushed.push((handle, -away.signum()));
            }
        }
        for (handle, way) in pushed {
            let body = &mut self.rapier.bodies[handle];
            let had = body.linvel();
            let mass = body.mass();
            let speed = desired.x.abs() / FIXED_DT * (PUSH_MASS / mass).min(1.0);
            let short = (speed - body.linvel().x * way).max(0.0);
            let impulse = short * mass * WALKER_MASS / (mass + WALKER_MASS);
            if impulse > 0.0 {
                // At its center, so that a crate slides and does not tip.
                body.apply_impulse(Vector::X * way * impulse, true);
                let given = body.linvel() - had;
                self.note_given(handle, given);
            }
        }
        if grounded
            && desired.y <= 0.0
            && let Some((under, point)) = under
            && let Some(handle) = self.rapier.colliders.get(under).and_then(Collider::parent)
            && let Some(body) = self.rapier.bodies.get_mut(handle)
            && body.is_dynamic()
        {
            let weight = Vector::NEG_Y * WALKER_MASS * GRAVITY * FIXED_DT;
            let had = body.linvel();
            body.apply_impulse_at_point(weight, point, true);
            let given = body.linvel() - had;
            self.note_given(handle, given);
        }
        Some(Walked2d {
            moved: outward(end.translation - start.translation),
            grounded,
            leaning: footing == Footing::Leaning,
        })
    }

    fn note_given(&mut self, handle: RigidBodyHandle, given: Vector) {
        let mut records = self.bodies.values_mut();
        if let Some(record) = records.find(|record| record.handle == handle) {
            record.given += given;
        }
    }

    /// What `world` asks for, in the order of the scene.
    fn wanted(&self, world: &mut World) -> (Vec<WantedBody>, Vec<WantedCollider>) {
        let (mut bodies, mut colliders) = (Vec::new(), Vec::new());
        let start = Branch {
            matrix: Mat4::IDENTITY,
            owner: None,
            to_body: None,
        };
        descend(world, start, |world, entity, above| {
            let Some(transform) = world.get::<Transform>(entity) else {
                return above.clone();
            };
            let local = transform.matrix();
            let mut own = Branch {
                matrix: above.matrix * local,
                owner: above.owner,
                to_body: above.to_body.map(|to_body| to_body * local),
            };
            if !own.matrix.is_finite() {
                // A game wrote it. Left out until it is a place again.
                return own;
            }
            let body = world.get::<Body2d>(entity).copied();
            let walks = world.get::<Walker2d>(entity).is_some();
            let mover = match body {
                _ if walks => Some(Mover::Walker),
                Some(Body2d::Dynamic) => Some(Mover::Dynamic),
                Some(Body2d::Kinematic) => Some(Mover::Kinematic),
                Some(Body2d::Fixed) | None => None,
            };
            if let Some(mover) = mover {
                let stretch = self.stretch(entity, transform, above.matrix, own.matrix);
                bodies.push(WantedBody {
                    entity,
                    mover,
                    above: above.matrix,
                    matrix: own.matrix,
                    stretch,
                });
                own.owner = Some(entity);
                own.to_body = Some(stretch);
            } else if body.is_some() {
                own.owner = Some(entity);
                own.to_body = None;
            }
            let kinds = [
                (Kind::Box, world.get::<BoxCollider2d>(entity).is_some()),
                (Kind::Ball, world.get::<BallCollider2d>(entity).is_some()),
                (Kind::Walker, walks),
            ];
            for (kind, _) in kinds.into_iter().filter(|(_, present)| *present) {
                colliders.push(WantedCollider {
                    entity,
                    kind,
                    body: own.to_body.and(own.owner),
                    place: own.to_body.unwrap_or(own.matrix),
                    owner: own.owner.unwrap_or(entity),
                });
            }
            own
        });
        (bodies, colliders)
    }

    /// The scale and shear of an entity, which its body does not have. The same
    /// bits while only the body moves, or its colliders would be made again.
    fn stretch(&self, entity: Entity, transform: &Transform, above: Mat4, matrix: Mat4) -> Mat4 {
        let known = self.bodies.get(&entity);
        if let Some(known) = known
            && known.above == above
            && known.known.scale == transform.scale
        {
            return known.stretch;
        }
        let linear = Mat3::from_mat4(matrix);
        let stretch = Mat3::from_rotation_z(-angle_of(matrix)) * linear;
        let size = stretch.x_axis.length().max(stretch.y_axis.length());
        // Only noise: the parent moved.
        known
            .map(|known| known.stretch)
            .filter(|old| Mat3::from_mat4(*old).abs_diff_eq(stretch, size * 1e-4))
            .unwrap_or(Mat4::from_mat3(stretch))
    }

    fn sync_body(&mut self, world: &mut World, wanted: WantedBody) {
        let WantedBody { entity, .. } = wanted;
        let Some(transform) = world.get::<Transform>(entity).cloned() else {
            return;
        };
        let pose = rigid(wanted.matrix);
        let limit = world.get::<Hinge2d>(entity).map(|hinge| hinge.limit);
        let limit = limit.filter(|_| wanted.mover == Mover::Dynamic);
        if let Some(record) = self.bodies.get_mut(&entity)
            && record.mover == wanted.mover
        {
            record.seen = self.tick;
            record.stretch = wanted.stretch;
            let hinged = record.hinge.map(|hinge| hinge.limit);
            let moved = record.known != transform || record.above != wanted.above;
            if !moved && hinged == limit {
                return;
            }
            record.known = transform;
            record.above = wanted.above;
            let handle = record.handle;
            if moved {
                record.rest = pose;
                let Some(body) = self.rapier.bodies.get_mut(handle) else {
                    return;
                };
                let leaps = (body.translation() - pose.translation).length() > LEAP;
                if wanted.mover != Mover::Dynamic && !leaps {
                    body.set_next_kinematic_position(pose);
                    return;
                }
                jump(body, pose);
                stop_motion(world, entity);
            }
            self.set_hinge(entity, limit);
            for collider in self.colliders_of(handle) {
                self.show(collider);
            }
            return;
        }

        // New, or it moves in another way now.
        self.remove_body(entity);
        let builder = match wanted.mover {
            Mover::Dynamic => RigidBodyBuilder::dynamic().ccd_enabled(true),
            Mover::Kinematic => RigidBodyBuilder::kinematic_position_based(),
            Mover::Walker => RigidBodyBuilder::kinematic_position_based().lock_rotations(),
        };
        let record = BodyRecord {
            handle: self.rapier.insert_body(builder.pose(pose)),
            mover: wanted.mover,
            above: wanted.above,
            known: transform,
            stretch: wanted.stretch,
            rest: pose,
            hinge: None,
            given: Vector::ZERO,
            seen: self.tick,
        };
        self.bodies.insert(entity, record);
        self.set_hinge(entity, limit);
        stop_motion(world, entity);
    }

    /// Holds the body by where its center is now, or lets it go. The limit is to
    /// each side of the rotation 0 of its `Transform`.
    fn set_hinge(&mut self, entity: Entity, limit: Option<f32>) {
        let Some(record) = self.bodies.get_mut(&entity) else {
            return;
        };
        if let Some(old) = record.hinge.take() {
            // Its joint goes with it.
            self.rapier.remove_body(old.anchor);
        }
        let Some(limit) = limit else {
            return;
        };
        let Some(body) = self.rapier.bodies.get(record.handle) else {
            return;
        };
        let level = Pose::new(body.translation(), angle_of(record.above));
        let handle = record.handle;
        let anchor = self
            .rapier
            .insert_body(RigidBodyBuilder::fixed().pose(level));
        let mut joint = RevoluteJointBuilder::new().contacts_enabled(false);
        if limit < 180.0 {
            let limit = limit.max(0.0).to_radians();
            joint = joint.limits([-limit, limit]);
        }
        let joint = self.rapier.insert_impulse_joint(anchor, handle, joint);
        record.hinge = Some(Hinge {
            anchor,
            joint,
            limit,
        });
    }

    /// Moves the hinge of a body that was put elsewhere.
    fn hinge_again(&mut self, entity: Entity) {
        let limit = self.bodies.get(&entity).and_then(|record| record.hinge);
        if let Some(Hinge { joint, limit, .. }) = limit {
            // What it remembered of the last step would pull the body back.
            self.rapier.remove_impulse_joint(joint);
            self.set_hinge(entity, Some(limit));
        }
    }

    fn sync_collider(&mut self, world: &World, wanted: WantedCollider, order: usize) {
        let WantedCollider { entity, kind, .. } = wanted;
        let body = wanted.body.and_then(|body| self.bodies.get(&body));
        let parent = body.map(|body| body.handle);
        // A capsule stands upright and its sizes are the ones written.
        let place = if kind == Kind::Walker {
            Mat4::IDENTITY
        } else {
            wanted.place
        };
        if let Some(record) = self.colliders.get_mut(&(entity, kind)) {
            record.seen = self.tick;
            record.order = order;
            if record.parent == parent
                && record.owner == wanted.owner
                && record.place == place
                && is_current(&record.form, world, entity)
            {
                return;
            }
            self.rapier.remove_collider(record.handle);
        }
        let Some(form) = form(world, entity, kind) else {
            return;
        };
        let walks = body.is_some_and(|body| body.mover == Mover::Walker);
        let groups = if walks {
            groups(WALKER, Group::ALL)
        } else {
            groups(WORLD, WORLD | WALKER)
        };
        if let Form::Ball(ball) = &form
            && !ball.sensor
            && let Some(body) = parent.and_then(|body| self.rapier.bodies.get_mut(body))
        {
            body.set_angular_damping(ball.rolling);
        }
        let builder = build(&form, place)
            .collision_groups(groups)
            .user_data(u128::from(wanted.owner.to_bits()));
        let handle = self.rapier.insert_collider(builder, parent);
        let record = ColliderRecord {
            handle,
            form,
            place,
            parent,
            owner: wanted.owner,
            order,
            seen: self.tick,
        };
        self.colliders.insert((entity, kind), record);
        self.show(handle);
    }

    fn remove_body(&mut self, entity: Entity) {
        if let Some(old) = self.bodies.remove(&entity) {
            if let Some(hinge) = old.hinge {
                self.rapier.remove_body(hinge.anchor);
            }
            self.rapier.remove_body(old.handle);
        }
    }

    fn remove_gone(&mut self, world: &mut World) {
        let (tick, rapier) = (self.tick, &mut self.rapier);
        self.colliders.retain(|_, record| {
            if record.seen != tick {
                rapier.remove_collider(record.handle);
            }
            record.seen == tick
        });
        let gone: Vec<Entity> = self
            .bodies
            .iter()
            .filter(|(_, record)| record.seen != tick)
            .map(|(&entity, _)| entity)
            .collect();
        for entity in gone {
            self.remove_body(entity);
            if let Ok(mut entity) = world.get_entity_mut(entity) {
                entity.remove::<Motion>();
            }
        }
    }

    /// Lets queries find a collider that is new or was put elsewhere, as
    /// `Physics` does: they read a tree that a step would only update later.
    fn show(&mut self, handle: ColliderHandle) {
        let rapier = &mut self.rapier;
        let Some(collider) = rapier.colliders.get_mut(handle) else {
            return;
        };
        if let Some(body) = collider.parent().and_then(|body| rapier.bodies.get(body))
            && let Some(&offset) = collider.position_wrt_parent()
        {
            collider.set_position(*body.position() * offset);
        }
        let bounds = collider.compute_aabb();
        if bounds.mins.is_finite() && bounds.maxs.is_finite() {
            let parameters = &rapier.integration_parameters;
            rapier.broad_phase.set_aabb(parameters, handle, bounds);
        }
    }

    /// Where a body that hit something is deepest in it.
    fn touching(&self, body: &RigidBody) -> Option<Vec2> {
        let mut deepest: Option<(f32, Vec2)> = None;
        for &handle in body.colliders() {
            let place = self.rapier.colliders.get(handle)?.position();
            for pair in self.rapier.contact_pairs_with(handle) {
                let Some((_, contact)) = pair.find_deepest_contact() else {
                    continue;
                };
                // Boxes and balls have no parts, so this is all there is to it.
                let local = if pair.collider1 == handle {
                    contact.local_p1
                } else {
                    contact.local_p2
                };
                if deepest.is_none_or(|(distance, _)| contact.dist < distance) {
                    deepest = Some((contact.dist, outward(*place * local)));
                }
            }
        }
        deepest.map(|(_, point)| point)
    }

    fn colliders_of(&self, body: RigidBodyHandle) -> Vec<ColliderHandle> {
        let body = self.rapier.bodies.get(body);
        body.map_or_else(Vec::new, |body| body.colliders().to_vec())
    }

    fn dynamic_mut(&mut self, body: Entity) -> Option<&mut RigidBody> {
        let record = self.bodies.get(&body)?;
        let dynamic = record.mover == Mover::Dynamic;
        self.rapier
            .bodies
            .get_mut(record.handle)
            .filter(|_| dynamic)
    }

    /// The position in the scene of a collider that was found.
    fn order(&self, handle: ColliderHandle) -> usize {
        self.colliders
            .values()
            .find(|record| record.handle == handle)
            .map_or(usize::MAX, |record| record.order)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Footing {
    None,
    /// The round end of the capsule is on an edge, as on its way up a step, and
    /// there is ground close below its middle.
    Leaning,
    Firm,
}

fn with_kinematic_fixed(bodies: &RigidBodySet) -> RigidBodySet {
    let mut bodies = bodies.clone();
    for (_, body) in bodies.iter_mut() {
        if body.is_kinematic() {
            body.set_body_type(RigidBodyType::Fixed, false);
        }
    }
    bodies
}

/// Whether what is under a walker is level enough to stand on, and what and
/// where it is. The controller also calls ground what is too steep.
fn footing(
    queries: &QueryPipeline,
    shape: &dyn Shape,
    pose: &Pose,
    walker: &Walker2d,
) -> (Footing, Option<(ColliderHandle, Vector)>) {
    let level = walker.slope.to_radians().cos() - 1e-3;
    let options = ShapeCastOptions {
        target_distance: WALKER_GAP,
        max_time_of_impact: 0.1,
        stop_at_penetration: false,
        compute_impact_geometry_on_penetration: true,
    };
    let below = queries.cast_shape(pose, Vector::NEG_Y, shape, options);
    if let Some((handle, hit)) = below
        && hit.normal1.y >= level
    {
        return (Footing::Firm, Some((handle, hit.witness1)));
    }
    let ray = Ray::new(pose.translation, Vector::NEG_Y);
    let reach = walker.height / 2.0 + walker.step + 2.0 * WALKER_GAP;
    match queries.cast_ray_and_get_normal(&ray, reach, true) {
        Some((handle, hit)) if hit.normal.y >= level => {
            let point = ray.point_at(hit.time_of_impact);
            (Footing::Leaning, Some((handle, point)))
        }
        _ => (Footing::None, None),
    }
}

/// From `point` to the nearest of the line from `from` to `to`.
fn distance_to_segment(point: Vector, from: Vector, to: Vector) -> f32 {
    let along = to - from;
    let length = along.length_squared();
    let part = if length > 0.0 {
        ((point - from).dot(along) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point - (from + along * part)).length()
}

/// Puts a body somewhere, at rest.
fn jump(body: &mut RigidBody, pose: Pose) {
    body.set_linvel(Vector::ZERO, true);
    body.set_angvel(0.0, true);
    body.reset_forces(true);
    body.reset_torques(true);
    body.set_position(pose, true);
}

/// Whether anything has a `C`.
fn any<C: Component>(world: &mut World) -> bool {
    world.query::<&C>().iter(world).next().is_some()
}

const fn groups(memberships: Group, filter: Group) -> InteractionGroups {
    InteractionGroups::new(memberships, filter, InteractionTestMode::And)
}

/// The entity a collider is known by outside.
fn owner(collider: &Collider) -> Entity {
    Entity::from_bits(collider.user_data as u64)
}

/// How much the X axis of a matrix is turned in the plane, in radians.
fn angle_of(matrix: Mat4) -> f32 {
    matrix.x_axis.y.atan2(matrix.x_axis.x)
}

/// The turn inside of a parent with `above` that gives `angle` in the world.
fn local_angle(above: Mat4, angle: f32) -> f32 {
    let linear = Mat3::from_mat4(above);
    if linear == Mat3::IDENTITY {
        // Not even a rounding.
        return angle;
    }
    let (sin, cos) = angle.sin_cos();
    let local = linear.inverse() * Vec3::new(cos, sin, 0.0);
    local.y.atan2(local.x)
}

fn rigid(matrix: Mat4) -> Pose {
    let center = matrix.w_axis.truncate().truncate();
    Pose::new(inward(center), angle_of(matrix))
}

// Rapier uses another version of glam.
fn inward(vector: Vec2) -> Vector {
    Vector::from_array(vector.to_array())
}

fn outward(vector: Vector) -> Vec2 {
    Vec2::from_array(vector.to_array())
}

fn size(value: f32) -> f32 {
    // `max` also replaces what is not a number.
    value.max(SIZES.0).min(SIZES.1)
}

/// A sensor only notices: it does not make its body heavier.
fn weight(mass: f32, sensor: bool) -> f32 {
    if sensor { 0.0 } else { mass }
}

/// The component of `entity` a collider is made from.
fn form(world: &World, entity: Entity, kind: Kind) -> Option<Form> {
    Some(match kind {
        Kind::Box => Form::Box(world.get::<BoxCollider2d>(entity)?.clone()),
        Kind::Ball => Form::Ball(world.get::<BallCollider2d>(entity)?.clone()),
        Kind::Walker => {
            let &Walker2d { height, radius, .. } = world.get::<Walker2d>(entity)?;
            Form::Walker { height, radius }
        }
    })
}

/// Whether [`form`] would give the same. Copies nothing: it runs in every step.
fn is_current(form: &Form, world: &World, entity: Entity) -> bool {
    match form {
        Form::Box(form) => world.get::<BoxCollider2d>(entity) == Some(form),
        Form::Ball(form) => world.get::<BallCollider2d>(entity) == Some(form),
        Form::Walker { height, radius } => world
            .get::<Walker2d>(entity)
            .is_some_and(|walker| walker.height == *height && walker.radius == *radius),
    }
}

/// `place` goes from the entity to the body, or to the world.
fn build(form: &Form, place: Mat4) -> ColliderBuilder {
    let pose = || rigid(place);
    let scale = [place.x_axis, place.y_axis].map(|axis| axis.truncate().length());
    match form {
        Form::Box(form) => {
            let half = Vec2::new(form.width, form.height) * Vec2::from_array(scale) / 2.0;
            ColliderBuilder::cuboid(size(half.x), size(half.y))
                .position(pose())
                .friction(form.friction)
                .restitution(form.bounce)
                .restitution_combine_rule(CoefficientCombineRule::Max)
                .mass(weight(form.mass, form.sensor))
                .sensor(form.sensor)
        }
        Form::Ball(form) => ColliderBuilder::ball(size(form.radius * scale[0].max(scale[1])))
            .position(pose())
            .friction(form.friction)
            .restitution(form.bounce)
            .restitution_combine_rule(CoefficientCombineRule::Max)
            .mass(weight(form.mass, form.sensor))
            .sensor(form.sensor),
        Form::Walker { height, radius } => {
            let radius = size(*radius);
            let straight = size(height / 2.0 - radius);
            ColliderBuilder::capsule_y(straight, radius)
                .position(Pose::from_translation(Vector::Y * (height / 2.0)))
                .friction(0.0)
                .friction_combine_rule(CoefficientCombineRule::Min)
        }
    }
}

/// It is where it is: nothing to draw in between.
fn stop_motion(world: &mut World, entity: Entity) {
    if let Some(before) = world.get::<Transform>(entity).cloned() {
        world.entity_mut(entity).insert(Motion { before });
    }
}

/// Writes where a dynamic body went: X, Y and the turn around Z.
fn write_back(world: &mut World, entity: Entity, record: &mut BodyRecord, pose: Pose) {
    if pose == record.rest {
        return;
    }
    let Some(mut transform) = world.get_mut::<Transform>(entity) else {
        return;
    };
    let z = record
        .above
        .transform_point3(Vec3::from_array(record.known.position))
        .z;
    let center = outward(pose.translation).extend(z);
    let position = record.above.inverse().transform_point3(center);
    let turn = local_angle(record.above, pose.rotation.angle());
    if !position.is_finite() || !turn.is_finite() {
        // A parent without size has no inside to be in.
        return;
    }
    let mut place = record.known.clone();
    place.position[0] = position.x;
    place.position[1] = position.y;
    place.rotation[2] = turn.to_degrees();
    record.rest = pose;
    if place != record.known {
        *transform = place.clone();
        record.known = place;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Document, remember_places, spawn};

    /// A world made from the entities of a scene file.
    struct Stage {
        world: World,
        ids: BTreeMap<String, Entity>,
        physics: Physics2d,
    }

    const FLOOR: &str = r#"(id: "floor", components: [
        Transform(position: (0.0, -0.5, 0.0)), BoxCollider2d(width: 40.0, height: 1.0),
    ]),"#;

    impl Stage {
        fn new(entities: &str) -> Self {
            let text = format!("(version: 1, entities: [{entities}])");
            let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
            let mut world = World::new();
            let ids = spawn(&mut world, document.entities());
            let ids = ids.into_iter().collect();
            let mut physics = Physics2d::new();
            physics.sync(&mut world);
            Self {
                world,
                ids,
                physics,
            }
        }

        fn id(&self, id: &str) -> Entity {
            self.ids[id]
        }

        fn run(&mut self, steps: usize) {
            for _ in 0..steps {
                remember_places(&mut self.world);
                self.physics.step(&mut self.world);
            }
        }

        fn transform(&self, id: &str) -> Transform {
            self.world.get::<Transform>(self.id(id)).unwrap().clone()
        }

        fn at(&self, id: &str) -> Vec2 {
            let position = self.transform(id).position;
            Vec2::new(position[0], position[1])
        }

        fn turn(&self, id: &str) -> f32 {
            self.transform(id).rotation[2]
        }
    }

    fn entity(id: &str, [x, y]: [f32; 2], rest: &str) -> String {
        format!("(id: \"{id}\", components: [Transform(position: ({x:?}, {y:?}, 0.0)), {rest}]),")
    }

    fn crate_at(id: &str, at: [f32; 2], more: &str) -> String {
        let form = format!("Body2d(Dynamic), BoxCollider2d({more})");
        entity(id, at, &form)
    }

    fn ball_at(id: &str, at: [f32; 2], more: &str) -> String {
        let form = format!("Body2d(Dynamic), BallCollider2d({more})");
        entity(id, at, &form)
    }

    #[test]
    fn what_is_dynamic_falls_and_rests_on_what_is_not() {
        let mut stage = Stage::new(&format!("{FLOOR}{}", crate_at("box", [0.0, 3.0], "")));
        stage.run(30);
        let fallen = 3.0 - stage.at("box").y;
        assert!((fallen - GRAVITY / 8.0).abs() < 0.1, "{fallen}");
        stage.run(150);
        assert!(
            (stage.at("box").y - 0.5).abs() < 0.01,
            "{}",
            stage.at("box")
        );
        assert_eq!(stage.at("floor"), Vec2::new(0.0, -0.5));
    }

    #[test]
    fn a_stack_of_crates_stays() {
        let crates: String = (0..6)
            .map(|level| crate_at(&format!("c{level}"), [0.0, 0.5 + level as f32], ""))
            .collect();
        let mut stage = Stage::new(&format!("{FLOOR}{crates}"));
        stage.run(600);
        for level in 0..6 {
            let at = stage.at(&format!("c{level}"));
            let away = at.distance(Vec2::new(0.0, 0.5 + level as f32));
            assert!(away < 0.05, "{level}: {at}");
        }
    }

    #[test]
    fn friction_stops_a_slide_and_ice_does_not() {
        let slid = |friction: f32| {
            let form = format!("friction: {friction:?}");
            let floor = entity(
                "floor",
                [0.0, -0.5],
                &format!("BoxCollider2d(width: 80.0, height: 1.0, friction: {friction:?})"),
            );
            let mut stage = Stage::new(&format!("{floor}{}", crate_at("box", [0.0, 0.5], &form)));
            stage.run(5);
            let pushed = stage.id("box");
            stage.physics.set_velocity(pushed, Vec2::new(5.0, 0.0), 0.0);
            stage.run(120);
            stage.at("box").x
        };
        let (ice, rough) = (slid(0.0), slid(0.5));
        assert!(ice > 9.0, "{ice}");
        // v² / (2 µ g). With much more, the box would tip over.
        assert!((rough - 2.55).abs() < 0.3, "{rough}");
    }

    #[test]
    fn a_bouncy_ball_comes_back_up_and_a_dull_one_stays_down() {
        let highest = |bounce: f32| {
            let form = format!("radius: 0.25, bounce: {bounce:?}");
            let mut stage = Stage::new(&format!("{FLOOR}{}", ball_at("ball", [0.0, 2.0], &form)));
            stage.run(40);
            let mut top = 0.0_f32;
            for _ in 0..60 {
                stage.run(1);
                top = top.max(stage.at("ball").y);
            }
            top
        };
        assert!(highest(0.8) > 1.0, "{}", highest(0.8));
        assert!(highest(0.0) < 0.3, "{}", highest(0.0));
    }

    #[test]
    fn the_mass_is_the_one_written_whatever_the_size() {
        let parent = crate_at("a", [0.0, 1.0], "width: 3.0, height: 2.0, mass: 7.0");
        let child = "(id: \"part\", parent: \"a\", components: [\
             Transform(position: (2.0, 0.0, 0.0)), BallCollider2d(mass: 5.0)]),\
             (id: \"feel\", parent: \"a\", components: [BoxCollider2d(sensor: true, mass: 90.0)]),";
        let small = ball_at("b", [9.0, 1.0], "radius: 0.01, mass: 7.0");
        let stage = Stage::new(&format!("{FLOOR}{parent}{child}{small}"));
        let mass = |id| stage.physics.mass(stage.id(id));
        assert!((mass("a").unwrap() - 12.0).abs() < 1e-3, "{:?}", mass("a"));
        assert!((mass("b").unwrap() - 7.0).abs() < 1e-3, "{:?}", mass("b"));
        assert_eq!(mass("floor"), None);
    }

    #[test]
    fn rolling_stops_a_ball() {
        let rolled = |rolling: f32| {
            let form = format!("radius: 0.4, rolling: {rolling:?}");
            let mut stage = Stage::new(&format!("{FLOOR}{}", ball_at("ball", [-15.0, 0.4], &form)));
            let ball = stage.id("ball");
            stage.run(5);
            stage.physics.set_velocity(ball, Vec2::new(4.0, 0.0), -10.0);
            stage.run(240);
            stage.at("ball").x + 15.0
        };
        let (free, braked) = (rolled(0.0), rolled(2.0));
        assert!(free > 12.0 && braked < free / 2.0, "{free} {braked}");
    }

    #[test]
    fn a_hinge_holds_the_center_and_the_limit_is_to_each_side_of_zero() {
        let plank = "Body2d(Dynamic), BoxCollider2d(width: 4.0, height: 0.2), \
                     Hinge2d(limit: 20.0)";
        // A weight falls on the right end.
        let weight = ball_at("weight", [1.8, 4.0], "radius: 0.3, mass: 20.0");
        let scene = format!("{FLOOR}{}{weight}", entity("plank", [0.0, 2.0], plank));
        let mut stage = Stage::new(&scene);
        stage.run(20);
        assert_eq!(stage.turn("plank"), 0.0);
        let mut least = 0.0_f32;
        for _ in 0..200 {
            stage.run(1);
            least = least.min(stage.turn("plank"));
        }
        assert!((-21.0..-19.0).contains(&least), "{least}");
        assert!(stage.at("plank").distance(Vec2::new(0.0, 2.0)) < 0.01);

        // Turned from the start, it may go as far to the other side.
        let turned = entity("plank", [0.0, 2.0], plank)
            .replace("0.0)), Body2d", "0.0), rotation: (0.0, 0.0, 15.0)), Body2d");
        let mut stage = Stage::new(&format!("{FLOOR}{turned}"));
        stage.run(60);
        assert!((stage.turn("plank") - 15.0).abs() < 0.1);
        let plank = stage.id("plank");
        stage.physics.set_velocity(plank, Vec2::ZERO, -5.0);
        stage.run(60);
        let end = stage.turn("plank");
        assert!((-21.0..-19.0).contains(&end), "{end}");

        // Put elsewhere, it is held there.
        stage
            .physics
            .place(&mut stage.world, plank, Vec2::new(5.0, 3.0), 0.0);
        stage.run(120);
        assert!(stage.at("plank").distance(Vec2::new(5.0, 3.0)) < 0.01);
        assert!(stage.turn("plank").abs() < 0.1);
    }

    #[test]
    fn a_ray_finds_the_first_solid_thing_but_not_sensors_or_what_it_skips() {
        let near = entity("eye", [1.0, 1.0], "BoxCollider2d(sensor: true)");
        let first = crate_at("first", [3.0, 0.5], "");
        let second = entity("second", [6.0, 0.5], "BallCollider2d()");
        let stage = Stage::new(&format!("{FLOOR}{near}{first}{second}"));
        let from = Vec2::new(0.0, 0.5);
        let hit = stage.physics.cast_ray(from, Vec2::X * 3.0, 20.0, None);
        let hit = hit.unwrap();
        assert_eq!(hit.entity, stage.id("first"));
        assert!((hit.distance - 2.5).abs() < 1e-4);
        assert!(hit.point.distance(Vec2::new(2.5, 0.5)) < 1e-4);
        assert!(hit.normal.distance(Vec2::NEG_X) < 1e-4);
        let skip = Some(stage.id("first"));
        let hit = stage.physics.cast_ray(from, Vec2::X, 20.0, skip).unwrap();
        assert_eq!(hit.entity, stage.id("second"));
        assert!(stage.physics.cast_ray(from, Vec2::X, 2.0, None).is_none());
        assert!(
            stage
                .physics
                .cast_ray(from, Vec2::ZERO, 9.0, None)
                .is_none()
        );
    }

    #[test]
    fn a_sensor_tells_what_is_inside_of_it_in_the_order_of_the_scene() {
        let plate = entity(
            "plate",
            [0.0, 0.1],
            "BoxCollider2d(width: 3.0, sensor: true)",
        );
        let far = crate_at("far", [8.0, 0.5], "");
        let b = crate_at("b", [0.8, 0.5], "");
        let a = crate_at("a", [-0.8, 0.5], "");
        let mut stage = Stage::new(&format!("{FLOOR}{plate}{b}{far}{a}"));
        stage.run(30);
        let inside = stage.physics.overlaps(stage.id("plate"));
        assert_eq!(inside, ["floor", "b", "a"].map(|id| stage.id(id)));
        // A sensor blocks nothing.
        assert!((stage.at("b").y - 0.5).abs() < 0.01);
    }

    #[test]
    fn a_hard_landing_is_an_impact_and_resting_is_not() {
        let mut stage = Stage::new(&format!("{FLOOR}{}", crate_at("box", [0.0, 3.0], "")));
        let mut hits = Vec::new();
        for _ in 0..240 {
            stage.run(1);
            hits.extend_from_slice(stage.physics.impacts());
        }
        assert_eq!(hits.len(), 1, "{hits:?}");
        let hit = hits[0];
        assert_eq!(hit.entity, stage.id("box"));
        // sqrt(2 g 2.5)
        assert!((hit.speed - 7.0).abs() < 0.5, "{}", hit.speed);
        assert!(
            hit.point.y.abs() < 0.2 && hit.point.x.abs() <= 0.51,
            "{}",
            hit.point
        );
    }

    #[test]
    fn what_is_removed_in_the_middle_is_gone_and_the_rest_goes_on() {
        let low = crate_at("low", [0.0, 0.5], "");
        let high = crate_at("high", [0.0, 1.5], "");
        let held = entity(
            "held",
            [5.0, 2.0],
            "Body2d(Dynamic), BoxCollider2d(), Hinge2d()",
        );
        let mut stage = Stage::new(&format!("{FLOOR}{low}{high}{held}"));
        stage.run(30);
        let (low, held) = (stage.id("low"), stage.id("held"));
        stage.world.despawn(low);
        stage.world.despawn(held);
        stage.run(120);
        assert!((stage.at("high").y - 0.5).abs() < 0.01);
        assert_eq!(stage.physics.mass(low), None);
        assert!(stage.physics.velocity(held).is_none());
        // Its own body and the one that held it.
        assert_eq!(stage.physics.rapier.bodies.len(), 1);
    }

    #[test]
    fn scale_and_parents_size_and_place_the_colliders() {
        let scene = format!(
            "{FLOOR}(id: \"rig\", components: [Transform(position: (2.0, 1.0, 3.0), \
             scale: (2.0, 3.0, 1.0))]),\
             (id: \"box\", parent: \"rig\", components: [\
             Transform(position: (1.0, 1.0, 0.5)), Body2d(Dynamic), BoxCollider2d()]),"
        );
        let mut stage = Stage::new(&scene);
        stage.run(180);
        // 3 m tall on the floor, its center at 1.5 m in the world.
        let at = stage.transform("box").position;
        assert!((at[1] * 3.0 + 1.0 - 1.5).abs() < 0.02, "{at:?}");
        assert!((at[0] - 1.0).abs() < 1e-3 && at[2] == 0.5, "{at:?}");
        let hit = stage
            .physics
            .cast_ray(Vec2::new(-5.0, 1.5), Vec2::X, 20.0, None)
            .unwrap();
        assert!((hit.point.x - 3.0).abs() < 0.01, "{}", hit.point);
    }

    #[test]
    fn what_the_game_moves_goes_there_and_keeps_z_and_the_other_turns() {
        let gate = entity(
            "gate",
            [0.0, 0.5],
            "Body2d(Kinematic), BoxCollider2d(width: 1.0)",
        );
        let mut stage = Stage::new(&format!("{FLOOR}{gate}{}", crate_at("box", [1.2, 0.5], "")));
        stage.run(5);
        // What a game may write, and a scene file may not.
        for id in ["gate", "box"] {
            let entity = stage.id(id);
            let mut place = stage.world.get_mut::<Transform>(entity).unwrap();
            place.position[2] = 7.0;
            (place.rotation[0], place.rotation[1]) = (10.0, 20.0);
        }
        let mut moved = 0.0;
        for _ in 0..60 {
            let gate = stage.id("gate");
            moved += 0.02;
            stage.world.get_mut::<Transform>(gate).unwrap().position[0] = moved;
            stage.run(1);
        }
        assert!(stage.at("box").x > 2.1, "{}", stage.at("box"));
        assert!(
            (stage.at("box").y - 0.5).abs() < 0.01,
            "{}",
            stage.at("box")
        );
        // The gate is where the game said, not where physics would put it.
        assert_eq!(stage.transform("gate").position, [moved, 0.5, 7.0]);
        for id in ["gate", "box"] {
            let place = stage.transform(id);
            assert_eq!(place.position[2], 7.0, "{id}");
            assert_eq!(place.rotation[..2], [10.0, 20.0], "{id}");
        }
        assert_eq!(stage.transform("gate").rotation[2], 0.0);
    }

    #[test]
    fn under_a_parent_without_size_nothing_that_is_not_a_number_is_written() {
        let scene = "(id: \"rig\", components: [Transform()]),\
                     (id: \"box\", parent: \"rig\", components: [\
                     Transform(position: (1.0, 2.0, 0.0)), Body2d(Dynamic), BoxCollider2d()]),";
        let mut stage = Stage::new(scene);
        stage.run(5);
        let rig = stage.id("rig");
        stage.world.get_mut::<Transform>(rig).unwrap().scale = [0.0; 3];
        let before = stage.transform("box");
        stage.run(30);
        assert_eq!(stage.transform("box"), before);
    }

    #[test]
    fn place_puts_at_rest_with_no_trail() {
        let mut stage = Stage::new(&format!("{FLOOR}{}", crate_at("box", [0.0, 3.0], "")));
        stage.run(30);
        let id = stage.id("box");
        stage.physics.place(
            &mut stage.world,
            id,
            Vec2::new(4.0, 2.0),
            30_f32.to_radians(),
        );
        assert_eq!(stage.at("box"), Vec2::new(4.0, 2.0));
        assert!((stage.turn("box") - 30.0).abs() < 1e-4);
        assert_eq!(stage.physics.velocity(id), Some((Vec2::ZERO, 0.0)));
        let motion = stage.world.get::<Motion>(id).unwrap();
        assert_eq!(motion.before, stage.transform("box"));
        // Queries see it there at once.
        let hit = stage
            .physics
            .cast_ray(Vec2::new(0.0, 2.0), Vec2::X, 9.0, None)
            .unwrap();
        assert!(hit.point.x > 3.0, "{}", hit.point);
        stage.run(1);
        assert!(stage.at("box").distance(Vec2::new(4.0, 2.0)) < 0.01);
    }

    #[test]
    fn what_only_falls_is_written_only_in_x_y_and_the_turn_around_z() {
        let scene = format!(
            "{FLOOR}(id: \"box\", components: [Transform(position: (0.3, 2.0, 7.0), \
             rotation: (0.0, 0.0, 40.0), scale: (1.0, 1.0, 5.0)), Body2d(Dynamic), \
             BoxCollider2d()]),"
        );
        let mut stage = Stage::new(&scene);
        stage.run(200);
        let end = stage.transform("box");
        assert_eq!(end.position[2], 7.0);
        assert_eq!(end.rotation[..2], [0.0, 0.0]);
        assert_eq!(end.scale, [1.0, 1.0, 5.0]);
        assert!(end.rotation[2].abs() < 1.0 || (end.rotation[2] - 90.0).abs() < 1.0);
    }

    #[test]
    fn a_scene_without_2d_has_nothing() {
        let stage = Stage::new("(id: \"a\", components: [BoxCollider()]),");
        assert!(stage.physics.rapier.bodies.is_empty());
        assert!(stage.physics.rapier.colliders.is_empty());
        assert_eq!(stage.world.get::<Motion>(stage.id("a")), None);
    }

    #[test]
    fn the_same_scene_moves_the_same_to_the_bit() {
        // Sixty of them, one over another, for twenty seconds.
        let things: String = (0..60)
            .map(|index| {
                let at = [(index % 7) as f32 * 0.4 - 1.2, 0.5 + index as f32 * 0.35];
                let id = format!("t{index}");
                if index % 3 == 0 {
                    ball_at(&id, at, "radius: 0.3, bounce: 0.4")
                } else {
                    crate_at(&id, at, "width: 0.5, height: 0.4")
                }
            })
            .collect();
        let plank = entity(
            "plank",
            [0.0, 0.6],
            "Body2d(Dynamic), BoxCollider2d(width: 4.0, height: 0.2), Hinge2d(limit: 15.0)",
        );
        let scene = format!("{FLOOR}{plank}{things}");
        let play = || {
            let mut stage = Stage::new(&scene);
            stage.run(1200);
            let bits = |id: &str| {
                let place = stage.transform(id);
                [place.position, place.rotation].map(|v| v.map(f32::to_bits))
            };
            stage.ids.keys().map(|id| bits(id)).collect::<Vec<_>>()
        };
        let first = play();
        assert_eq!(first, play());
    }
}
