//! Rigid bodies, behind an interface of our own.

use std::collections::BTreeMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::world::World;
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use quilha_assets as assets;
use quilha_core::FIXED_DT;
use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::dynamics::{CoefficientCombineRule, RigidBody};
use rapier3d::dynamics::{RigidBodyBuilder, RigidBodyHandle, RigidBodySet, RigidBodyType};
use rapier3d::geometry::{
    Collider, ColliderBuilder, ColliderHandle, Group, InteractionGroups, InteractionTestMode, Ray,
    Shape, SharedShape, TypedShape,
};
use rapier3d::math::{Pose, Rotation, Vector};
use rapier3d::parry::bounding_volume::BoundingVolume;
use rapier3d::parry::query::{ShapeCastOptions, contact};
use rapier3d::pipeline::{PhysicsWorld, QueryFilter, QueryFilterFlags, QueryPipeline};

use crate::scene::{
    BallCollider, Body, BoxCollider, CylinderCollider, MeshCollider, Model, ModelFiles, Motion,
    SceneId, Transform, Walker, descend,
};

/// Meters per second, each second.
pub(crate) const GRAVITY: f32 = 9.81;

/// Everything solid, and the bodies of walkers.
const WORLD: Group = Group::GROUP_1;
const WALKER: Group = Group::GROUP_2;

/// Kilograms a walker pushes with.
const WALKER_MASS: f32 = 70.0;
/// Meters a walker keeps from what is around it.
const WALKER_GAP: f32 = 0.01;
/// Part of the movement asked for below which a walker is held by something.
const STUCK: f32 = 0.1;
/// Meters deeper into something loose that do not matter.
const GRAZE: f32 = 1e-3;
/// Meters per second lost at once that count as an [`Impact`].
const IMPACT_SPEED: f32 = 0.8;
/// Meters in one step. What goes farther was put there, and hits nothing on
/// its way.
const LEAP: f32 = 1.0;
/// Meters from side to side that a blow takes.
const BLOW_WIDTH: f32 = 0.9;
/// Meters per second that a blow gives at most, or it would shoot small things
/// away.
const BLOW_SPEED: f32 = 9.0;
/// Meters. Limits hold for scene files, but a game can write anything.
const SIZES: (f32, f32) = (1e-4, 1e6);

/// The solid things of a world. An entity it returns is the one with the
/// [`Body`] or [`Walker`] of what was found, or with the collider itself if
/// there is none above it.
pub struct Physics {
    rapier: PhysicsWorld,
    // Never a `HashMap`: the order of its elements changes between runs.
    bodies: BTreeMap<Entity, BodyRecord>,
    colliders: BTreeMap<(Entity, Kind), ColliderRecord>,
    impacts: Vec<Impact>,
    /// Counts calls to `sync`, to tell what is gone.
    tick: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    pub entity: Entity,
    /// Meters.
    pub distance: f32,
    pub point: Vec3,
    /// Points out of the surface.
    pub normal: Vec3,
}

/// A moving body that hit something in the last step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impact {
    pub entity: Entity,
    pub point: Vec3,
    /// Meters per second lost at once.
    pub speed: f32,
}

/// The hit of a character. See [`Physics::strike`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Blow {
    pub feet: Vec3,
    /// Horizontal and of unit length.
    pub ahead: Vec3,
    /// Meters from the feet to the top of the head, and ahead.
    pub height: f32,
    pub reach: f32,
    /// Kilograms times meters per second.
    pub push: f32,
}

/// What a walker did in one step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Walked {
    /// From where it was, in world meters.
    pub moved: Vec3,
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
    carry: Carry,
    seen: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Carry {
    No,
    Carried,
    /// Let go inside of a walker, which it would throw away.
    Leaving,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Box,
    Ball,
    Cylinder,
    Mesh,
    Walker,
}

/// What a collider was made from: when it changes, so does the collider.
#[derive(Clone, PartialEq)]
enum Form {
    Box(BoxCollider),
    Ball(BallCollider),
    Cylinder(CylinderCollider),
    Mesh { form: MeshCollider, path: String },
    Walker { height: f32, radius: f32 },
}

struct ColliderRecord {
    /// `None` if it could not be made.
    handle: Option<ColliderHandle>,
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
    /// The nearest with a `Body` or `Walker`.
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

impl Physics {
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
    /// what belongs to `ignore`.
    pub fn cast_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        reach: f32,
        ignore: Option<Entity>,
    ) -> Option<RayHit> {
        let direction = direction.try_normalize()?;
        let others = |_: ColliderHandle, collider: &Collider| Some(owner(collider)) != ignore;
        let filter = QueryFilter::new().exclude_sensors().predicate(&others);
        let ray = Ray::new(inward(origin), inward(direction));
        let (handle, hit) = self
            .rapier
            .cast_ray_and_get_normal(&ray, reach, true, filter)?;
        Some(RayHit {
            entity: owner(self.rapier.colliders.get(handle)?),
            distance: hit.time_of_impact,
            point: outward(ray.point_at(hit.time_of_impact)),
            normal: outward(hit.normal),
        })
    }

    /// How many meters a ball goes before it touches what is fixed or moved by the
    /// game, up to `reach`. `direction` is of unit length.
    pub(crate) fn room(&self, from: Vec3, direction: Vec3, reach: f32, radius: f32) -> f32 {
        let filter = QueryFilter::exclude_dynamic()
            .exclude_sensors()
            // No walker is in this one.
            .groups(groups(WALKER, WORLD));
        let options = ShapeCastOptions {
            max_time_of_impact: reach,
            // Let it leave what it starts in.
            stop_at_penetration: false,
            ..Default::default()
        };
        if !(from.is_finite() && direction.is_finite()) {
            return 0.0;
        }
        let ball = SharedShape::ball(radius);
        let start = Pose::from_translation(inward(from));
        let hit = self
            .rapier
            .cast_shape(&start, inward(direction), &*ball, options, filter);
        hit.map_or(reach, |(_, hit)| hit.time_of_impact.clamp(0.0, reach))
    }

    /// Hits what moves ahead of `walker` and is not behind a wall or a door, and
    /// pushes what is dynamic. Returns what was hit, in the order of the scene.
    pub(crate) fn strike(&mut self, walker: Entity, blow: &Blow) -> Vec<Entity> {
        let &Blow {
            feet,
            ahead,
            height,
            reach,
            push,
        } = blow;
        if !(feet.is_finite() && ahead.is_finite() && reach > 0.0) {
            return Vec::new();
        }
        let half = Vec3::new(BLOW_WIDTH, height, reach) / 2.0;
        let middle = feet + Vec3::Y * half.y + ahead * half.z;
        let place = pose(middle, Quat::from_rotation_arc(Vec3::NEG_Z, ahead));
        let shape = SharedShape::cuboid(size(half.x), size(half.y), size(half.z));
        let others = |_: ColliderHandle, collider: &Collider| owner(collider) != walker;
        let filter = QueryFilter::exclude_fixed()
            .exclude_sensors()
            .predicate(&others);
        let chest = feet + Vec3::Y * (height * 0.7);
        let mut found: Vec<(usize, Entity)> = self
            .rapier
            .intersect_shape(place, &*shape, filter)
            .filter(|(_, other)| {
                let target = outward(other.compute_aabb().center());
                let way = target - chest;
                let between = |_: ColliderHandle, wall: &Collider| {
                    ![walker, owner(other)].contains(&owner(wall))
                };
                // A door is a wall, too.
                let walls = QueryFilter::exclude_dynamic()
                    .exclude_sensors()
                    .predicate(&between);
                let ray = Ray::new(inward(chest), inward(way));
                self.rapier.cast_ray(&ray, 1.0, true, walls).is_none()
            })
            .map(|(handle, other)| (self.order(handle), owner(other)))
            .collect();
        found.sort_unstable();
        let hit = distinct(found.into_iter().map(|(_, entity)| entity));
        for &entity in &hit {
            let free = |record: &BodyRecord| record.carry == Carry::No;
            if !self.bodies.get(&entity).is_some_and(free) || !push.is_finite() {
                continue;
            }
            if let Some(body) = self.dynamic_mut(entity) {
                let push = push.min(body.mass() * BLOW_SPEED);
                if push > 0.0 {
                    body.apply_impulse(inward(ahead * push), true);
                }
            }
        }
        hit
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
            let Some(collider) = self.collider(record) else {
                continue;
            };
            let inside =
                self.rapier
                    .intersect_shape(*collider.position(), collider.shape(), filter);
            found.extend(inside.map(|(handle, other)| (self.order(handle), owner(other))));
        }
        found.sort_unstable();
        distinct(found.into_iter().map(|(_, entity)| entity))
    }

    /// What a kinematic body would enter at `pose`, and how deep, in meters. In
    /// the order of the scene, without what does not move.
    pub fn would_enter(&self, world: &World, body: Entity, pose: &Transform) -> Vec<(Entity, f32)> {
        let Some(record) = self.bodies.get(&body) else {
            return Vec::new();
        };
        let pose = rigid(matrix_above(world, body) * pose.matrix());
        let filter = QueryFilter::exclude_fixed()
            .exclude_sensors()
            .exclude_rigid_body(record.handle);
        let mut found: Vec<(usize, Entity, f32)> = Vec::new();
        let own = self.rapier.bodies.get(record.handle);
        for handle in own.map_or(&[][..], RigidBody::colliders) {
            let Some(collider) = self.rapier.colliders.get(*handle) else {
                continue;
            };
            let Some(offset) = collider
                .position_wrt_parent()
                .filter(|_| !collider.is_sensor())
            else {
                continue;
            };
            let (place, shape) = (pose * *offset, collider.shape());
            let near = shape.compute_aabb(&place);
            for (handle, other) in self.rapier.intersect_aabb_conservative(near, filter) {
                let Ok(Some(hit)) = contact(&place, shape, other.position(), other.shape(), 0.0)
                else {
                    continue;
                };
                if hit.dist < 0.0 {
                    found.push((self.order(handle), owner(other), -hit.dist));
                }
            }
        }
        found.sort_by_key(|&(order, ..)| order);
        distinct(found.iter().map(|&(_, entity, _)| entity))
            .into_iter()
            .map(|entity| {
                let depths = found.iter().filter(|hit| hit.1 == entity);
                (entity, depths.map(|hit| hit.2).fold(0.0, f32::max))
            })
            .collect()
    }

    /// Linear, in m/s, and angular, in rad/s.
    pub fn velocity(&self, body: Entity) -> Option<[Vec3; 2]> {
        let body = self.rapier.bodies.get(self.bodies.get(&body)?.handle)?;
        Some([body.linvel(), body.angvel()].map(outward))
    }

    /// Of a dynamic body: the others go where the game puts them. See
    /// [`Self::velocity`] for the units.
    pub fn set_velocity(&mut self, body: Entity, linear: Vec3, angular: Vec3) {
        if linear.is_finite()
            && angular.is_finite()
            && let Some(body) = self.dynamic_mut(body)
        {
            body.set_linvel(inward(linear), true);
            body.set_angvel(inward(angular), true);
        }
    }

    /// Kilograms, or `None` if the body is not dynamic.
    pub fn mass(&self, body: Entity) -> Option<f32> {
        let record = self.bodies.get(&body)?;
        let body = self.rapier.bodies.get(record.handle)?;
        (record.mover == Mover::Dynamic).then(|| body.mass())
    }

    /// While carried, a dynamic body does not touch walkers. Once let go, it
    /// touches them again as soon as it is not inside of one.
    pub fn set_carried(&mut self, body: Entity, carried: bool) {
        let Some(record) = self.bodies.get_mut(&body) else {
            return;
        };
        if record.mover != Mover::Dynamic {
            return;
        }
        match (record.carry, carried) {
            (Carry::Carried, false) => record.carry = Carry::Leaving,
            (_, true) => {
                record.carry = Carry::Carried;
                self.update_groups(body);
            }
            _ => {}
        }
    }

    /// The hits of the last step. A body that is carried against something can
    /// hit it in every step: the game chooses how often that is heard.
    pub fn impacts(&self) -> &[Impact] {
        &self.impacts
    }

    /// Without a step there are no hits, and the old ones do not count twice.
    pub(crate) fn forget_impacts(&mut self) {
        self.impacts.clear();
    }

    /// Makes the bodies and colliders match `world`. After it, rays and the other
    /// queries see what was created or put elsewhere.
    pub(crate) fn sync(&mut self, world: &mut World, models: &ModelFiles) {
        self.tick += 1;
        let (bodies, colliders) = self.wanted(world);
        for body in bodies {
            self.sync_body(world, body);
        }
        for (order, collider) in colliders.into_iter().enumerate() {
            self.sync_collider(world, models, collider, order);
        }
        self.remove_gone(world);
        self.let_go();
    }

    /// Advances [`FIXED_DT`]: what is dynamic moves and its `Transform` follows.
    pub(crate) fn step(&mut self, world: &mut World, models: &ModelFiles) {
        self.sync(world, models);
        let before: Vec<(Entity, RigidBodyHandle, Vector)> = self
            .bodies
            .iter()
            .filter(|(_, record)| record.mover == Mover::Dynamic)
            .filter_map(|(&entity, record)| {
                let body = self.rapier.bodies.get(record.handle)?;
                Some((entity, record.handle, body.linvel()))
            })
            .collect();
        self.rapier.step();

        self.impacts.clear();
        for (entity, handle, before) in before {
            let Some(body) = self.rapier.bodies.get(handle) else {
                continue;
            };
            let falling = self.rapier.gravity * FIXED_DT;
            let speed = (body.linvel() - before - falling).length();
            if speed > IMPACT_SPEED {
                let point = self
                    .touching(body)
                    .unwrap_or(outward(body.center_of_mass()));
                self.impacts.push(Impact {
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
    /// it slides along walls, climbs steps and ramps, follows the ground down and
    /// pushes what is dynamic. The caller writes the result to its `Transform`.
    ///
    /// With no `desired` movement, it only leaves what it is inside of. Steps and
    /// the way down count only if it was `on_ground`: in the air it just falls.
    pub(crate) fn walk(
        &mut self,
        entity: Entity,
        walker: &Walker,
        feet: Vec3,
        desired: Vec3,
        on_ground: bool,
    ) -> Option<Walked> {
        let body = self.bodies.get(&entity)?.handle;
        let capsule = self.colliders.get(&(entity, Kind::Walker))?;
        // Shared, not copied.
        let shape = self.collider(capsule)?.shared_shape().clone();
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
        // The groups leave out what is carried.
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
            // Next to a kinematic body the controller changes the movement to
            // follow it, and sticks to it, even in the air. As fixed ones, they
            // only block.
            //
            // They go where the game says, also into a walker: it leaves first.
            // Not from what is fixed: from a large triangle it can be pushed
            // without touching it.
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
        // Each of the two tests is wrong at times: the first less than a
        // millimeter from something, the second near a large triangle.
        let inside = |pose: Pose| {
            solid.intersect_shape(pose, &*shape).any(|(_, other)| {
                let hit = contact(&pose, &*shape, other.position(), other.shape(), 0.0);
                hit.is_ok_and(|hit| hit.is_some_and(|hit| hit.dist < 0.0))
            })
        };
        if inside(end) && !inside(pose) {
            if end.translation.y - pose.translation.y < WALKER_GAP {
                // It may have taken the wall for a step of no height.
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
        let flat = |way: Vector| way.x.hypot(way.z);
        if flat(end.translation - pose.translation) < flat(desired) * STUCK {
            // Between two loose things that both touch it, the controller goes
            // from one to the other without moving. Along them there may be room.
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
        let footing = footing(&queries, &*shape, &end, walker);
        let rapier = &mut self.rapier;
        let mut queries = rapier.broad_phase.as_query_pipeline_mut(
            rapier.narrow_phase.query_dispatcher(),
            &mut rapier.bodies,
            &mut rapier.colliders,
            filter,
        );
        controller.solve_character_collision_impulses(
            FIXED_DT,
            &mut queries,
            &*shape,
            WALKER_MASS,
            &hits,
        );
        Some(Walked {
            moved: outward(end.translation - start.translation),
            grounded: grounded && footing != Footing::None,
            leaning: footing == Footing::Leaning,
        })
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
            let body = world.get::<Body>(entity).copied();
            let walker = world.get::<Walker>(entity);
            let mover = match body {
                _ if walker.is_some() => Some(Mover::Walker),
                Some(Body::Dynamic) => Some(Mover::Dynamic),
                Some(Body::Kinematic) => Some(Mover::Kinematic),
                Some(Body::Fixed) | None => None,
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
                (Kind::Box, world.get::<BoxCollider>(entity).is_some()),
                (Kind::Ball, world.get::<BallCollider>(entity).is_some()),
                (
                    Kind::Cylinder,
                    world.get::<CylinderCollider>(entity).is_some(),
                ),
                (Kind::Mesh, world.get::<MeshCollider>(entity).is_some()),
                (Kind::Walker, walker.is_some()),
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
        let turn = Mat3::from_quat(orientation(matrix)).transpose();
        let stretch = turn * Mat3::from_mat4(matrix);
        let size = stretch.x_axis.length().max(stretch.y_axis.length());
        let size = size.max(stretch.z_axis.length());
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
        if let Some(record) = self.bodies.get_mut(&entity)
            && record.mover == wanted.mover
        {
            record.seen = self.tick;
            record.stretch = wanted.stretch;
            let moved = record.known != transform || record.above != wanted.above;
            if !moved {
                return;
            }
            record.known = transform;
            record.above = wanted.above;
            let handle = record.handle;
            let Some(body) = self.rapier.bodies.get_mut(handle) else {
                return;
            };
            let leaps = body.translation().distance(pose.translation) > LEAP;
            if wanted.mover != Mover::Dynamic && !leaps {
                body.set_next_kinematic_position(pose);
                return;
            }
            body.set_linvel(Vector::ZERO, true);
            body.set_angvel(Vector::ZERO, true);
            body.set_position(pose, true);
            stop_motion(world, entity);
            for collider in self.colliders_of(handle) {
                self.show(collider);
            }
            return;
        }

        // New, or it moves in another way now.
        if let Some(old) = self.bodies.remove(&entity) {
            self.rapier.remove_body(old.handle);
        }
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
            carry: Carry::No,
            seen: self.tick,
        };
        self.bodies.insert(entity, record);
        stop_motion(world, entity);
    }

    fn sync_collider(
        &mut self,
        world: &World,
        models: &ModelFiles,
        wanted: WantedCollider,
        order: usize,
    ) {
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
            if let Some(old) = record.handle {
                self.rapier.remove_collider(old);
            }
        }
        let Some(form) = form(world, entity, kind) else {
            return;
        };
        let groups = body.map_or(groups(WORLD, WORLD | WALKER), body_groups);
        let rolling = match &form {
            Form::Ball(ball) if !ball.sensor => Some(ball.rolling),
            Form::Cylinder(cylinder) if !cylinder.sensor => Some(cylinder.rolling),
            _ => None,
        };
        if let Some(rolling) = rolling
            && let Some(body) = parent.and_then(|body| self.rapier.bodies.get_mut(body))
        {
            body.set_angular_damping(rolling);
        }
        let handle = match build(&form, place, models) {
            Ok(builder) => {
                let builder = builder
                    .collision_groups(groups)
                    .user_data(u128::from(wanted.owner.to_bits()));
                Some(self.rapier.insert_collider(builder, parent))
            }
            Err(cause) => {
                let name = name(world, entity);
                tracing::warn!("the MeshCollider of {name} blocks nothing: {cause}");
                None
            }
        };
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
        if let Some(handle) = handle {
            self.show(handle);
        }
    }

    fn remove_gone(&mut self, world: &mut World) {
        let (tick, rapier) = (self.tick, &mut self.rapier);
        self.colliders.retain(|_, record| {
            if record.seen != tick
                && let Some(handle) = record.handle
            {
                rapier.remove_collider(handle);
            }
            record.seen == tick
        });
        self.bodies.retain(|&entity, record| {
            if record.seen != tick {
                rapier.remove_body(record.handle);
                if let Ok(mut entity) = world.get_entity_mut(entity) {
                    entity.remove::<Motion>();
                }
            }
            record.seen == tick
        });
    }

    /// Gives back to walkers what was let go and is not inside of one anymore.
    fn let_go(&mut self) {
        let leaving = self.bodies.iter();
        let leaving: Vec<(Entity, RigidBodyHandle)> = leaving
            .filter(|(_, record)| record.carry == Carry::Leaving)
            .map(|(&entity, record)| (entity, record.handle))
            .collect();
        for (entity, handle) in leaving {
            let filter = QueryFilter::new().groups(groups(WORLD, WALKER));
            let stuck = self.colliders_of(handle).into_iter().any(|collider| {
                self.rapier.colliders.get(collider).is_some_and(|own| {
                    let inside = self
                        .rapier
                        .intersect_shape(*own.position(), own.shape(), filter);
                    !own.is_sensor() && inside.into_iter().any(|(_, other)| !other.is_sensor())
                })
            });
            if !stuck {
                if let Some(record) = self.bodies.get_mut(&entity) {
                    record.carry = Carry::No;
                }
                self.update_groups(entity);
            }
        }
    }

    fn update_groups(&mut self, entity: Entity) {
        let Some(record) = self.bodies.get(&entity) else {
            return;
        };
        let groups = body_groups(record);
        for handle in self.colliders_of(record.handle) {
            if let Some(collider) = self.rapier.colliders.get_mut(handle) {
                collider.set_collision_groups(groups);
            }
        }
    }

    /// Lets queries find a collider that is new or was put elsewhere: they read a
    /// tree that a step would only update later. `PhysicsWorld::detect_collisions`
    /// does it too, but then the next step does not notice new bodies and they
    /// never move.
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
    fn touching(&self, body: &RigidBody) -> Option<Vec3> {
        let mut deepest: Option<(f32, Vec3)> = None;
        for &handle in body.colliders() {
            let place = self.rapier.colliders.get(handle)?.position();
            for pair in self.rapier.contact_pairs_with(handle) {
                let Some((_, contact)) = pair.find_deepest_contact() else {
                    continue;
                };
                // Boxes, balls and cylinders have no parts, so this is all there is to it.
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

    fn collider(&self, record: &ColliderRecord) -> Option<&Collider> {
        self.rapier.colliders.get(record.handle?)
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
            .find(|record| record.handle == Some(handle))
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

/// Whether what is under a walker is level enough to stand on. The controller
/// also calls ground what is too steep.
fn footing(queries: &QueryPipeline, shape: &dyn Shape, pose: &Pose, walker: &Walker) -> Footing {
    let level = walker.slope.to_radians().cos() - 1e-3;
    let options = ShapeCastOptions {
        target_distance: WALKER_GAP,
        max_time_of_impact: 0.1,
        stop_at_penetration: false,
        compute_impact_geometry_on_penetration: true,
    };
    let below = queries.cast_shape(pose, Vector::NEG_Y, shape, options);
    if below.is_some_and(|(_, hit)| hit.normal1.y >= level) {
        return Footing::Firm;
    }
    let ray = Ray::new(pose.translation, Vector::NEG_Y);
    let reach = walker.height / 2.0 + walker.step + 2.0 * WALKER_GAP;
    let below = queries.cast_ray_and_get_normal(&ray, reach, true);
    if below.is_some_and(|(_, hit)| hit.normal.y >= level) {
        Footing::Leaning
    } else {
        Footing::None
    }
}

/// World matrix of the parent of `entity`.
pub(crate) fn matrix_above(world: &World, entity: Entity) -> Mat4 {
    let mut matrix = Mat4::IDENTITY;
    let mut above = world.get::<ChildOf>(entity);
    while let Some(parent) = above.map(ChildOf::parent) {
        if let Some(local) = world.get::<Transform>(parent) {
            matrix = local.matrix() * matrix;
        }
        above = world.get::<ChildOf>(parent);
    }
    matrix
}

/// The first of each, in order.
fn distinct(entities: impl Iterator<Item = Entity>) -> Vec<Entity> {
    let mut distinct = Vec::new();
    for entity in entities {
        if !distinct.contains(&entity) {
            distinct.push(entity);
        }
    }
    distinct
}

const fn groups(memberships: Group, filter: Group) -> InteractionGroups {
    InteractionGroups::new(memberships, filter, InteractionTestMode::And)
}

fn body_groups(body: &BodyRecord) -> InteractionGroups {
    match (body.mover, body.carry) {
        (Mover::Walker, _) => groups(WALKER, Group::ALL),
        (_, Carry::No) => groups(WORLD, WORLD | WALKER),
        (_, Carry::Carried | Carry::Leaving) => groups(WORLD, WORLD),
    }
}

/// The entity a collider is known by outside.
fn owner(collider: &Collider) -> Entity {
    Entity::from_bits(collider.user_data as u64)
}

/// The rotation of a matrix with positive scales, even if it shears.
pub(crate) fn orientation(matrix: Mat4) -> Quat {
    let x = matrix.x_axis.truncate().normalize_or(Vec3::X);
    let y = matrix.y_axis.truncate();
    let y = (y - x * x.dot(y)).normalize_or(x.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize()
}

fn rigid(matrix: Mat4) -> Pose {
    pose(matrix.w_axis.truncate(), orientation(matrix))
}

// Rapier uses another version of glam.
fn inward(vector: Vec3) -> Vector {
    Vector::from_array(vector.to_array())
}

fn outward(vector: Vector) -> Vec3 {
    Vec3::from_array(vector.to_array())
}

fn pose(position: Vec3, orientation: Quat) -> Pose {
    Pose::from_parts(
        inward(position),
        Rotation::from_array(orientation.to_array()),
    )
}

fn size(value: f32) -> f32 {
    // `max` also replaces what is not a number.
    value.max(SIZES.0).min(SIZES.1)
}

/// What a person calls an entity: its id in the scene, if it came from one.
fn name(world: &World, entity: Entity) -> String {
    match world.get::<SceneId>(entity) {
        Some(SceneId(id)) => format!("{id:?}"),
        None => format!("entity {entity}, created by the game"),
    }
}

/// A sensor only notices: it does not make its body heavier.
fn weight(mass: f32, sensor: bool) -> f32 {
    if sensor { 0.0 } else { mass }
}

/// The component of `entity` a collider is made from.
fn form(world: &World, entity: Entity, kind: Kind) -> Option<Form> {
    Some(match kind {
        Kind::Box => Form::Box(world.get::<BoxCollider>(entity)?.clone()),
        Kind::Ball => Form::Ball(world.get::<BallCollider>(entity)?.clone()),
        Kind::Cylinder => Form::Cylinder(world.get::<CylinderCollider>(entity)?.clone()),
        Kind::Mesh => Form::Mesh {
            form: world.get::<MeshCollider>(entity)?.clone(),
            path: model_path(world, entity).to_owned(),
        },
        Kind::Walker => {
            let &Walker { height, radius, .. } = world.get::<Walker>(entity)?;
            Form::Walker { height, radius }
        }
    })
}

/// Whether [`form`] would give the same. Copies nothing: it runs in every step.
fn is_current(form: &Form, world: &World, entity: Entity) -> bool {
    match form {
        Form::Box(form) => world.get::<BoxCollider>(entity) == Some(form),
        Form::Ball(form) => world.get::<BallCollider>(entity) == Some(form),
        Form::Cylinder(form) => world.get::<CylinderCollider>(entity) == Some(form),
        Form::Mesh { form, path } => {
            world.get::<MeshCollider>(entity) == Some(form) && model_path(world, entity) == path
        }
        Form::Walker { height, radius } => world
            .get::<Walker>(entity)
            .is_some_and(|walker| walker.height == *height && walker.radius == *radius),
    }
}

fn model_path(world: &World, entity: Entity) -> &str {
    world.get::<Model>(entity).map_or("", |model| &model.path)
}

/// `place` goes from the entity to the body, or to the world.
fn build(form: &Form, place: Mat4, models: &ModelFiles) -> Result<ColliderBuilder, String> {
    let at = |offset: [f32; 3]| {
        let center = place.transform_point3(Vec3::from_array(offset));
        pose(center, orientation(place))
    };
    let scale = [place.x_axis, place.y_axis, place.z_axis].map(|axis| axis.truncate().length());
    Ok(match form {
        Form::Box(form) => {
            let half = Vec3::from_array(form.size) * Vec3::from_array(scale) / 2.0;
            ColliderBuilder::cuboid(size(half.x), size(half.y), size(half.z))
                .position(at(form.offset))
                .friction(form.friction)
                .restitution(form.bounce)
                .restitution_combine_rule(CoefficientCombineRule::Max)
                .mass(weight(form.mass, form.sensor))
                .sensor(form.sensor)
        }
        Form::Ball(form) => {
            let largest = scale.into_iter().fold(0.0, f32::max);
            ColliderBuilder::ball(size(form.radius * largest))
                .position(at(form.offset))
                .friction(form.friction)
                .restitution(form.bounce)
                .restitution_combine_rule(CoefficientCombineRule::Max)
                .mass(weight(form.mass, form.sensor))
                .sensor(form.sensor)
        }
        Form::Cylinder(form) => {
            let half = size(form.height * scale[1] / 2.0);
            ColliderBuilder::cylinder(half, size(form.radius * scale[0].max(scale[2])))
                .position(at(form.offset))
                .friction(form.friction)
                .restitution(form.bounce)
                .restitution_combine_rule(CoefficientCombineRule::Max)
                .mass(weight(form.mass, form.sensor))
                .sensor(form.sensor)
        }
        Form::Mesh { form, path } => {
            let model = models.get(path).ok_or_else(|| {
                format!("the model {path:?} was not loaded. Put it in the scene from the start")
            })?;
            let (vertices, indices) = triangles(model, place);
            ColliderBuilder::trimesh(vertices, indices)
                .map_err(|error| {
                    format!("the triangles of {path:?} cannot be used: {error}. Export it again")
                })?
                .friction(form.friction)
                .restitution(form.bounce)
                .restitution_combine_rule(CoefficientCombineRule::Max)
        }
        Form::Walker { height, radius } => {
            let radius = size(*radius);
            let straight = size(height / 2.0 - radius);
            ColliderBuilder::capsule_y(straight, radius)
                .position(Pose::from_translation(Vector::Y * (height / 2.0)))
                // Turning around would drag what it touches.
                .friction(0.0)
                .friction_combine_rule(CoefficientCombineRule::Min)
        }
    })
}

/// Everything the model draws, as a single mesh.
fn triangles(model: &assets::Model, place: Mat4) -> (Vec<Vector>, Vec<[u32; 3]>) {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for instance in &model.instances {
        let primitive = &model.primitives[instance.primitive];
        let matrix = place * instance.transform;
        let first = vertices.len() as u32;
        vertices.extend(
            primitive
                .positions
                .iter()
                .map(|&position| inward(matrix.transform_point3(position))),
        );
        let (corners, _) = primitive.indices.as_chunks::<3>();
        indices.extend(corners.iter().map(|corners| corners.map(|i| first + i)));
    }
    (vertices, indices)
}

/// Above this many edges, a mesh is outlined by its box.
const MAX_EDGES: usize = 4000;
/// Of a circle.
const SEGMENTS: usize = 32;

/// Lines in the world around everything that physics makes of `entity`, whose
/// matrix is `matrix`. Made from the very shapes of the simulation. A
/// `MeshCollider` whose model is not in `models` has none, and one with more than
/// [`MAX_EDGES`] only shows its box.
pub(crate) fn outline(
    world: &World,
    entity: Entity,
    matrix: Mat4,
    models: &ModelFiles,
) -> Vec<[Vec3; 2]> {
    let mut lines = Vec::new();
    if !matrix.is_finite() {
        return lines;
    }
    let kinds = [
        Kind::Box,
        Kind::Ball,
        Kind::Cylinder,
        Kind::Mesh,
        Kind::Walker,
    ];
    for form in kinds.map(|kind| form(world, entity, kind)) {
        let Some(form) = form else {
            continue;
        };
        if let Form::Mesh { path, .. } = &form
            && let Some(model) = models.get(path)
        {
            // Not even made: it would take long.
            let corners = model.instances.iter().map(|instance| {
                let primitive = &model.primitives[instance.primitive];
                primitive.indices.len()
            });
            if corners.sum::<usize>() / 3 > MAX_EDGES {
                lines.extend(model_box(model, matrix).into_iter().flatten());
                continue;
            }
        }
        // As in `sync_collider`: a capsule only takes the place of its body.
        let (place, body) = match form {
            Form::Walker { .. } => (Mat4::IDENTITY, rigid(matrix)),
            _ => (matrix, Pose::IDENTITY),
        };
        let Ok(collider) = build(&form, place, models) else {
            continue;
        };
        let pose = body * collider.position;
        let center = outward(pose.translation);
        let axes = [Vector::X, Vector::Y, Vector::Z].map(|axis| outward(pose.rotation * axis));
        let [x, y, z] = axes;
        match collider.shape.as_typed_shape() {
            TypedShape::Cuboid(cuboid) => {
                let half = outward(cuboid.half_extents);
                lines.extend(box_lines(|corner| {
                    let corner = corner * half;
                    center + x * corner.x + y * corner.y + z * corner.z
                }));
            }
            TypedShape::Ball(ball) => {
                let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| axis * ball.radius);
                for (a, b) in [(x, y), (y, z), (z, x)] {
                    arc(&mut lines, center, a, b, SEGMENTS);
                }
            }
            TypedShape::Cylinder(cylinder) => {
                let (x, z) = (x * cylinder.radius, z * cylinder.radius);
                tube(&mut lines, center, x, y * cylinder.half_height, z);
            }
            TypedShape::Capsule(capsule) => {
                let half = y * capsule.half_height();
                let [x, y, z] = axes.map(|axis| axis * capsule.radius);
                tube(&mut lines, center, x, half, z);
                for side in [x, z] {
                    arc(&mut lines, center + half, side, y, SEGMENTS / 2);
                    arc(&mut lines, center - half, side, -y, SEGMENTS / 2);
                }
            }
            TypedShape::TriMesh(mesh) => {
                let edges = mesh_edges(mesh.vertices(), mesh.indices());
                if edges.len() > MAX_EDGES {
                    if let Form::Mesh { path, .. } = &form {
                        let around = models.get(path).and_then(|model| model_box(model, matrix));
                        lines.extend(around.into_iter().flatten());
                    }
                } else {
                    lines.extend(edges);
                }
            }
            _ => {}
        }
    }
    lines
}

/// The 12 edges of a box. `place` takes corners with coordinates of -1 and 1.
fn box_lines(place: impl Fn(Vec3) -> Vec3) -> [[Vec3; 2]; 12] {
    std::array::from_fn(|edge| {
        let (axis, corner) = (edge / 4, edge % 4);
        let sign = |bit| if corner & bit == 0 { -1.0 } else { 1.0 };
        [-1.0, 1.0].map(|along| {
            let mut point = Vec3::ZERO;
            point[axis] = along;
            point[(axis + 1) % 3] = sign(1);
            point[(axis + 2) % 3] = sign(2);
            place(point)
        })
    })
}

/// `count` segments of the circle through `center + a` and `center + b`, starting
/// at `a` and passing by `b`.
fn arc(lines: &mut Vec<[Vec3; 2]>, center: Vec3, a: Vec3, b: Vec3, count: usize) {
    let point = |step: usize| {
        let turn = step as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        center + a * turn.cos() + b * turn.sin()
    };
    lines.extend((0..count).map(|step| [point(step), point(step + 1)]));
}

/// Two circles, `half` to each side of `center`, joined by four lines.
fn tube(lines: &mut Vec<[Vec3; 2]>, center: Vec3, x: Vec3, half: Vec3, z: Vec3) {
    arc(lines, center + half, x, z, SEGMENTS);
    arc(lines, center - half, x, z, SEGMENTS);
    lines.extend([x, -x, z, -z].map(|side| [center + side - half, center + side + half]));
}

/// The box around what [`triangles`] gives, aligned with the model.
fn model_box(model: &assets::Model, matrix: Mat4) -> Option<[[Vec3; 2]; 12]> {
    let (points, _) = triangles(model, Mat4::IDENTITY);
    let (low, high) = points
        .into_iter()
        .map(|point| (point, point))
        .reduce(|(low, high), (point, _)| (low.min(point), high.max(point)))?;
    let (center, half) = (outward((low + high) / 2.0), outward((high - low) / 2.0));
    Some(box_lines(|corner| {
        matrix.transform_point3(center + corner * half)
    }))
}

/// Each edge once. Triangles that meet often have vertices of their own at the
/// same place, so edges are compared by position.
fn mesh_edges(vertices: &[Vector], triangles: &[[u32; 3]]) -> Vec<[Vec3; 2]> {
    let mut edges: Vec<[[u32; 3]; 2]> = triangles
        .iter()
        .flat_map(|&[a, b, c]| [[a, b], [b, c], [c, a]])
        .map(|ends| {
            // Adding zero turns -0.0 into 0.0.
            let mut ends = ends.map(|end| {
                let point = vertices[end as usize].to_array();
                point.map(|value| (value + 0.0).to_bits())
            });
            ends.sort_unstable();
            ends
        })
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges
        .into_iter()
        .map(|ends| ends.map(|end| Vec3::from_array(end.map(f32::from_bits))))
        .collect()
}

/// It is where it is: nothing to draw in between.
fn stop_motion(world: &mut World, entity: Entity) {
    if let Some(before) = world.get::<Transform>(entity).cloned() {
        world.entity_mut(entity).insert(Motion { before });
    }
}

/// Puts the entity of a dynamic body where the body is. Its scale stays.
fn write_back(world: &mut World, entity: Entity, record: &mut BodyRecord, pose: Pose) {
    let turn = orientation(record.above).inverse() * Quat::from_array(pose.rotation.to_array());
    let (yaw, pitch, roll) = turn.to_euler(EulerRot::YXZ);
    let position = record
        .above
        .inverse()
        .transform_point3(outward(pose.translation));
    let place = Transform {
        position: position.to_array(),
        rotation: [pitch, yaw, roll].map(f32::to_degrees),
        scale: record.known.scale,
    };
    // At rest, not even a different rounding is written.
    if place != record.known
        && let Some(mut transform) = world.get_mut::<Transform>(entity)
    {
        *transform = place.clone();
        record.known = place;
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::name::Name;

    use super::*;
    use crate::scene::{Document, Material, remember_places, spawn};

    /// A world made from the entities of a scene file.
    struct Stage {
        world: World,
        ids: std::collections::HashMap<String, Entity>,
        physics: Physics,
        models: ModelFiles,
    }

    const FLOOR: &str = r#"(id: "floor", components: [
        Transform(position: (0.0, -0.5, 0.0), scale: (20.0, 1.0, 20.0)), BoxCollider(),
    ]),"#;

    impl Stage {
        fn new(entities: &str) -> Self {
            let text = format!("(version: 1, entities: [{entities}])");
            let document = Document::from_ron(&text, "test.ron".as_ref()).unwrap();
            let mut world = World::new();
            let ids = spawn(&mut world, document.entities());
            let mut stage = Self {
                world,
                ids,
                physics: Physics::new(),
                models: ModelFiles::from([("ground.glb".to_owned(), ground())]),
            };
            stage.sync();
            stage
        }

        fn sync(&mut self) {
            self.physics.sync(&mut self.world, &self.models);
        }

        fn step(&mut self, steps: usize) {
            for _ in 0..steps {
                remember_places(&mut self.world);
                self.physics.step(&mut self.world, &self.models);
            }
        }

        fn place(&self, id: &str) -> Transform {
            self.world.get::<Transform>(self.ids[id]).unwrap().clone()
        }

        fn position(&self, id: &str) -> Vec3 {
            Vec3::from_array(self.place(id).position)
        }

        fn put(&mut self, id: &str, position: [f32; 3]) {
            let mut place = self.world.get_mut::<Transform>(self.ids[id]).unwrap();
            place.position = position;
        }

        fn down(&self, x: f32) -> Option<RayHit> {
            let from = Vec3::new(x, 10.0, 0.0);
            self.physics.cast_ray(from, Vec3::NEG_Y, 100.0, None)
        }
    }

    /// Two triangles that share a diagonal, 10 m wide.
    fn ground() -> assets::Model {
        let corners = [(-5.0, -5.0), (-5.0, 5.0), (5.0, 5.0), (5.0, -5.0)];
        assets::Model {
            instances: vec![assets::Instance {
                name: None,
                primitive: 0,
                material: 0,
                transform: Mat4::from_translation(Vec3::Y),
                skin: None,
            }],
            primitives: vec![assets::Primitive {
                positions: corners.map(|(x, z)| Vec3::new(x, 0.0, z)).to_vec(),
                normals: vec![Vec3::Y; 4],
                uvs: vec![glam::Vec2::ZERO; 4],
                influences: Vec::new(),
                indices: vec![0, 1, 2, 0, 2, 3],
            }],
            ..Default::default()
        }
    }

    fn dynamic(id: &str, x: f32, y: f32) -> String {
        format!(
            "(id: \"{id}\", components: [Transform(position: ({x:?}, {y:?}, 0.0)), \
             Body(Dynamic), BoxCollider()]),"
        )
    }

    fn walker(x: f32) -> String {
        format!(
            "(id: \"walker\", components: [Transform(position: ({x:?}, 0.02, 0.0)), Walker()]),"
        )
    }

    #[test]
    fn a_box_falls_and_rests_on_the_floor() {
        let mut stage = Stage::new(&format!("{FLOOR}{}", dynamic("crate", 0.0, 3.0)));
        stage.step(30);
        // Half a second of free fall.
        let fallen = 3.0 - stage.position("crate").y;
        assert!((fallen - 1.23).abs() < 0.05, "{fallen}");
        stage.step(300);
        assert!((stage.position("crate") - Vec3::Y * 0.5).length() < 0.01);
        let rest = stage.place("crate");
        stage.step(60);
        assert_eq!(stage.place("crate"), rest);
    }

    #[test]
    fn a_child_of_a_turned_and_scaled_parent_falls_down() {
        let mut stage = Stage::new(&format!(
            r#"{FLOOR}
            (id: "rig", components: [
                Transform(position: (1.0, 0.0, 0.0), rotation: (0.0, 90.0, 90.0), scale: (2.0, 2.0, 2.0)),
            ]),
            (id: "crate", parent: "rig", components: [
                Transform(position: (1.5, 0.0, 0.0), scale: (0.5, 0.5, 0.5)), Body(Dynamic), BoxCollider(),
            ]),"#
        ));
        let rig = stage.place("rig").matrix();
        let center = |stage: &Stage| (rig * stage.place("crate").matrix()).w_axis.truncate();
        let start = center(&stage);
        assert!(start.y > 2.9, "{start}");
        stage.step(300);
        let end = center(&stage);
        assert!((end - start.with_y(0.5)).length() < 0.01, "{end}");
        assert_eq!(stage.place("crate").scale, [0.5; 3]);
    }

    #[test]
    fn colliders_come_and_go_with_their_entities() {
        let mut stage = Stage::new(FLOOR);
        assert_eq!(stage.down(0.0).unwrap().entity, stage.ids["floor"]);
        let place = Transform {
            position: [0.0, 3.0, 0.0],
            ..Default::default()
        };
        let new = (place, Body::Dynamic, BoxCollider::default());
        let new = stage.world.spawn(new).id();
        // Seen before any step, and it still falls.
        stage.sync();
        assert_eq!(stage.down(0.0).unwrap().entity, new);
        stage.step(200);
        assert!((stage.down(0.0).unwrap().distance - 9.0).abs() < 0.01);
        assert!(stage.world.get::<Motion>(new).is_some());

        stage.world.despawn(new);
        stage.sync();
        assert_eq!(stage.down(0.0).unwrap().entity, stage.ids["floor"]);
        stage.world.despawn(stage.ids["floor"]);
        stage.sync();
        assert_eq!(stage.down(0.0), None);
        assert!(stage.physics.rapier.colliders.is_empty());
        assert!(stage.physics.rapier.bodies.is_empty());
    }

    #[test]
    fn components_changed_while_running_count() {
        let mut stage = Stage::new(&format!("{FLOOR}{}", dynamic("crate", 0.0, 0.5)));
        let id = stage.ids["crate"];
        stage.world.get_mut::<BoxCollider>(id).unwrap().size = [1.0, 3.0, 1.0];
        stage.sync();
        assert!((stage.down(0.0).unwrap().point.y - 2.0).abs() < 1e-4);
        stage.world.get_mut::<Transform>(id).unwrap().scale = [1.0, 2.0, 1.0];
        stage.sync();
        assert!((stage.down(0.0).unwrap().point.y - 3.5).abs() < 1e-4);

        stage.world.entity_mut(id).insert(Body::Kinematic);
        stage.sync();
        assert_eq!(stage.physics.mass(id), None);
        stage.world.entity_mut(id).remove::<Body>();
        stage.sync();
        assert!(stage.world.get::<Motion>(id).is_none());
        assert!(stage.physics.velocity(id).is_none());
        assert_eq!(stage.down(0.0).unwrap().entity, id);

        // Not a place: it is left out, and comes back.
        stage.put("crate", [f32::NAN; 3]);
        stage.step(1);
        assert_eq!(stage.down(0.0).unwrap().entity, stage.ids["floor"]);
        stage.put("crate", [0.0; 3]);
        stage.step(1);
        assert_eq!(stage.down(0.0).unwrap().entity, id);
    }

    #[test]
    fn what_the_game_moves_stops_there_and_is_not_drawn_on_its_way() {
        let mut stage = Stage::new(&format!("{FLOOR}{}", dynamic("crate", 0.0, 9.0)));
        let id = stage.ids["crate"];
        stage.step(30);
        assert!(stage.physics.velocity(id).unwrap()[0].y < -4.0);
        remember_places(&mut stage.world);
        stage.put("crate", [5.0, 4.0, 0.0]);
        stage.sync();
        assert_eq!(stage.physics.velocity(id), Some([Vec3::ZERO; 2]));
        assert_eq!(
            stage.world.get::<Motion>(id).unwrap().before,
            stage.place("crate")
        );
        assert_eq!(stage.down(5.0).unwrap().entity, id);
        stage.step(1);
        let moved = stage.position("crate").distance(Vec3::new(5.0, 4.0, 0.0));
        assert!(moved > 0.0 && moved < 0.01, "{moved}");
    }

    #[test]
    fn a_mesh_holds_a_ball_that_rolls_over_its_edges() {
        let mut stage = Stage::new(
            r#"(id: "ground", components: [Model(path: "ground.glb"), MeshCollider()]),
            (id: "ball", components: [
                Transform(position: (-2.0, 2.0, 0.0)), Body(Dynamic), BallCollider(),
            ]),"#,
        );
        stage.step(120);
        assert!((stage.position("ball").y - 1.5).abs() < 0.01);
        // Across the diagonal.
        let ball = stage.ids["ball"];
        stage
            .physics
            .set_velocity(ball, Vec3::X * 2.0, Vec3::NEG_Z * 4.0);
        for _ in 0..90 {
            stage.step(1);
            assert!((stage.position("ball").y - 1.5).abs() < 0.02);
        }
        assert!(stage.position("ball").x > 0.5, "{}", stage.position("ball"));
    }

    #[test]
    fn a_mesh_without_its_model_is_left_out() {
        let mut stage = Stage::new(
            r#"(id: "ground", components: [Model(path: "other.glb"), MeshCollider()]),"#,
        );
        stage.step(2);
        assert_eq!(stage.down(0.0), None);
    }

    #[test]
    fn a_sensor_sees_the_walker_and_blocks_nothing() {
        let mut stage = Stage::new(&format!(
            r#"(id: "area", components: [
                Transform(position: (0.0, 2.0, 0.0)), BoxCollider(size: (2.0, 2.0, 2.0), sensor: true),
            ]),
            {}{}{FLOOR}"#,
            walker(0.0),
            dynamic("crate", 0.0, 4.0)
        ));
        let area = stage.ids["area"];
        assert_eq!(stage.physics.overlaps(area), [stage.ids["walker"]]);
        assert_eq!(stage.down(0.0).unwrap().entity, stage.ids["crate"]);
        stage.put("walker", [4.0, 0.0, 0.0]);
        stage.sync();
        assert_eq!(stage.physics.overlaps(area), []);
        stage.step(300);
        assert!((stage.position("crate").y - 0.5).abs() < 0.01);
    }

    #[test]
    fn rays_tell_what_they_hit() {
        let mut stage = Stage::new(&format!(
            r#"{FLOOR}(id: "cart", components: [Transform(position: (0.0, 1.0, 0.0)), Body(Kinematic)]),
            (id: "side", parent: "cart", components: [BoxCollider()]),"#
        ));
        let cart = stage.ids["cart"];
        let hit = stage.down(0.0).unwrap();
        // The one with the body, not the one with the collider.
        assert_eq!(hit.entity, cart);
        assert!((hit.distance - 8.5).abs() < 1e-4);
        assert!(hit.point.abs_diff_eq(Vec3::Y * 1.5, 1e-4));
        assert!(hit.normal.abs_diff_eq(Vec3::Y, 1e-4));
        let ray = |reach, ignore| {
            let from = Vec3::Y * 10.0;
            stage
                .physics
                .cast_ray(from, Vec3::NEG_Y * 7.0, reach, ignore)
                .map(|hit| hit.entity)
        };
        assert_eq!(ray(100.0, Some(cart)), Some(stage.ids["floor"]));
        assert_eq!(ray(8.0, None), None);
        assert_eq!(
            stage.physics.cast_ray(Vec3::ZERO, Vec3::ZERO, 1.0, None),
            None
        );

        // Moved a little at a time, as a door is.
        for step in 1..=60 {
            stage.put("cart", [step as f32 * 0.05, 1.0, 0.0]);
            stage.step(1);
        }
        assert_eq!(stage.down(3.0).unwrap().entity, cart);
        assert_eq!(stage.down(0.0).unwrap().entity, stage.ids["floor"]);
    }

    #[test]
    fn a_kinematic_body_knows_what_it_would_enter() {
        let stage = Stage::new(&format!(
            r#"{FLOOR}(id: "rig", components: [Transform(position: (0.0, 0.5, 0.0))]),
            (id: "door", parent: "rig", components: [Body(Kinematic), BoxCollider()]),
            {}{}"#,
            dynamic("crate", 2.0, 0.5),
            walker(-2.0)
        ));
        let door = stage.ids["door"];
        let enter = |x: f32| {
            let position = [x, 0.0, 0.0];
            let pose = Transform {
                position,
                ..Default::default()
            };
            stage.physics.would_enter(&stage.world, door, &pose)
        };
        // It touches the floor all along.
        assert_eq!(enter(0.0), []);
        assert_eq!(enter(0.9), []);
        let [(entity, depth)] = enter(1.2)[..] else {
            panic!("{:?}", enter(1.2));
        };
        assert_eq!(entity, stage.ids["crate"]);
        assert!((depth - 0.2).abs() < 1e-3, "{depth}");
        let [(entity, depth)] = enter(-1.3)[..] else {
            panic!("{:?}", enter(-1.3));
        };
        assert_eq!(entity, stage.ids["walker"]);
        assert!((depth - 0.1).abs() < 1e-3, "{depth}");
    }

    #[test]
    fn a_hit_is_an_impact_and_resting_is_not() {
        let mut stage = Stage::new(&format!("{FLOOR}{}", dynamic("crate", 0.0, 2.0)));
        let mut impacts = Vec::new();
        for _ in 0..240 {
            stage.step(1);
            impacts.extend_from_slice(stage.physics.impacts());
        }
        let first = impacts[0];
        assert_eq!(first.entity, stage.ids["crate"]);
        // From 1.5 m.
        assert!((first.speed - 5.4).abs() < 0.4, "{}", first.speed);
        assert!(first.point.y.abs() < 0.1, "{}", first.point);
        assert!(impacts.len() <= 3, "{impacts:?}");
        assert!(stage.physics.impacts().is_empty());
    }

    #[test]
    fn a_body_at_rest_can_be_thrown() {
        let mut stage = Stage::new(&format!("{FLOOR}{}", dynamic("crate", 0.0, 0.5)));
        let id = stage.ids["crate"];
        stage.step(300);
        assert_eq!(stage.physics.mass(id), Some(10.0));
        stage.physics.set_velocity(id, Vec3::Y * 5.0, Vec3::ZERO);
        // A query in between must not lose it.
        stage.sync();
        stage.step(10);
        assert!(stage.position("crate").y > 1.0);
        stage.physics.set_velocity(id, Vec3::NAN, Vec3::ZERO);
        assert!(stage.physics.velocity(id).unwrap()[0].is_finite());
    }

    fn walk(stage: &mut Stage, desired: Vec3) -> Walked {
        let id = stage.ids["walker"];
        let walker = stage.world.get::<Walker>(id).unwrap().clone();
        let feet = stage.position("walker");
        let done = stage
            .physics
            .walk(id, &walker, feet, desired, true)
            .unwrap();
        stage.put("walker", (feet + done.moved).to_array());
        stage.step(1);
        done
    }

    const PACE: Vec3 = Vec3::new(3.0 / 60.0, 0.0, 0.0);

    #[test]
    fn a_walker_climbs_low_steps_and_stops_at_walls() {
        let step = |id: &str, x: f32, height: f32| {
            format!(
                "(id: \"{id}\", components: [Transform(position: ({x:?}, {:?}, 0.0), \
                 scale: (2.0, {height:?}, 2.0)), BoxCollider()]),",
                height / 2.0
            )
        };
        let mut stage = Stage::new(&format!(
            r#"{FLOOR}{}{}{}
            (id: "area", components: [BoxCollider(size: (9.0, 9.0, 9.0), sensor: true)]),"#,
            walker(0.0),
            step("low", 2.0, 0.2),
            step("high", 4.0, 0.7)
        ));
        for _ in 0..120 {
            assert!(walk(&mut stage, PACE).grounded);
        }
        let end = stage.position("walker");
        assert!((end.y - 0.21).abs() < 0.02, "{end}");
        // The wall is at 3, and its radius is 0.3.
        assert!((end.x - 2.69).abs() < 0.02, "{end}");
        let still = walk(&mut stage, Vec3::ZERO);
        assert!(still.grounded && still.moved.length() < 1e-3, "{still:?}");
    }

    #[test]
    fn a_walker_pushes_what_it_does_not_carry() {
        let scene = format!("{FLOOR}{}{}", walker(0.0), dynamic("crate", 1.5, 0.5));
        let pushed = |carried| {
            let mut stage = Stage::new(&scene);
            stage.physics.set_carried(stage.ids["crate"], carried);
            for _ in 0..40 {
                walk(&mut stage, PACE);
            }
            [stage.position("walker").x, stage.position("crate").x]
        };
        let [_, box_x] = pushed(false);
        assert!(box_x > 1.55, "{box_x}");
        let [walker, box_x] = pushed(true);
        assert!((walker - 2.0).abs() < 0.01, "{walker}");
        assert!((box_x - 1.5).abs() < 0.01, "{box_x}");
    }

    #[test]
    fn what_is_let_go_inside_of_a_walker_waits_to_touch_it() {
        let scene = format!("{FLOOR}{}{}", walker(0.0), dynamic("crate", 3.0, 0.5));
        let mut stage = Stage::new(&scene);
        let id = stage.ids["crate"];
        stage.physics.set_carried(id, true);
        stage.put("crate", [0.5, 0.5, 0.0]);
        stage.physics.set_carried(id, false);
        stage.step(30);
        assert!((stage.position("crate").x - 0.5).abs() < 0.01);
        stage.put("crate", [1.5, 0.5, 0.0]);
        stage.step(1);
        for _ in 0..40 {
            walk(&mut stage, PACE);
        }
        assert!(stage.position("crate").x > 1.55);
    }

    fn pile() -> Stage {
        let mut scene = FLOOR.to_owned();
        for i in 0..20 {
            let (x, y) = ((i % 3) as f32 * 0.4, 1.0 + i as f32 * 1.1);
            scene += &dynamic(&format!("crate-{i}"), x, y);
        }
        Stage::new(&scene)
    }

    fn bits(stage: &Stage) -> Vec<[[u32; 3]; 2]> {
        (0..20)
            .map(|i| stage.place(&format!("crate-{i}")))
            .map(|place| [place.position, place.rotation].map(|v| v.map(f32::to_bits)))
            .collect()
    }

    #[test]
    fn the_same_steps_give_the_same_bits() {
        let (mut first, mut second) = (pile(), pile());
        // Components that physics does not read change nothing.
        for i in [3, 11] {
            let entity = second.ids[&format!("crate-{i}")];
            let extra = (Material::default(), Name::new("other"));
            second.world.entity_mut(entity).insert(extra);
        }
        let handles = |stage: &Stage| -> Vec<_> {
            let colliders = stage.physics.colliders.values();
            colliders.map(|record| record.handle).collect()
        };
        let made = handles(&first);
        first.step(600);
        second.step(600);
        assert_eq!(bits(&first), bits(&second));
        // They moved, and no collider was made again for it.
        assert_ne!(bits(&first), bits(&pile()));
        assert_eq!(handles(&first), made);
    }

    #[test]
    fn a_walker_does_not_step_into_a_wall_it_slides_along() {
        let mut stage = Stage::new(
            r#"(id: "floor", components: [Transform(position: (0.0, -0.5, 0.0)),
                BoxCollider(size: (40.0, 1.0, 40.0))]),
            (id: "shelf", components: [Transform(position: (6.55, 0.0, -0.9),
                rotation: (0.0, -90.0, 0.0)),
                BoxCollider(size: (1.8, 2.02, 0.45), offset: (0.0, 1.01, 0.0))]),
            (id: "walker", components: [Transform(position: (0.0, 0.01, 0.0)), Walker()]),"#,
        );
        stage.physics.sync(&mut stage.world, &stage.models);
        let entity = stage.ids["walker"];
        let walker = stage.world.get::<Walker>(entity).unwrap().clone();
        // Found in a long game. Only some of the angles around it fail.
        let mut deepest = 0.0_f32;
        for turn in -200..200 {
            let turn = Quat::from_rotation_y(turn as f32 * 1e-4);
            for z in 0..20 {
                let feet = Vec3::new(6.014_922, 0.009_917_735, -0.782_258_33 + z as f32 * 1e-4);
                let way = turn * Vec3::new(0.023_541_225, 0.0, -0.040_588_23);
                let done = stage.physics.walk(entity, &walker, feet, way, true);
                deepest = deepest.max(feet.x + done.unwrap().moved.x + 0.3 - 6.325);
            }
        }
        assert!(deepest <= 0.0, "{deepest} inside");
    }

    #[test]
    fn a_walker_does_not_walk_into_a_door_it_faces() {
        let mut stage = Stage::new(
            r#"(id: "floor", components: [Transform(position: (0.0, -0.5, 0.0)),
                BoxCollider(size: (40.0, 1.0, 40.0))]),
            (id: "door", components: [Transform(position: (3.65, 0.0, -1.42),
                rotation: (0.0, 90.0, 0.0)), Body(Kinematic),
                BoxCollider(size: (0.045, 2.05, 0.9), offset: (0.0, 1.025, 0.45))]),
            (id: "walker", components: [Transform(position: (0.0, 0.01, 0.0)), Walker()]),"#,
        );
        stage.physics.sync(&mut stage.world, &stage.models);
        let entity = stage.ids["walker"];
        let walker = stage.world.get::<Walker>(entity).unwrap().clone();
        let mut deepest = 0.0_f32;
        for x in -100..100 {
            for z in 0..100 {
                let x = 3.65 + x as f32 * 1e-5;
                let feet = Vec3::new(x, 0.0093 + z as f32 * 1e-5, -1.0874 + z as f32 * 1e-6);
                for speed in [0.0468, 0.0484] {
                    let way = Vec3::new(0.0, 0.0, -speed);
                    let done = stage.physics.walk(entity, &walker, feet, way, true);
                    let end = feet + done.unwrap().moved;
                    deepest = deepest.max(-1.42 + 0.0225 + 0.3 - end.z);
                }
            }
        }
        assert!(deepest <= 0.0, "{deepest} inside");
    }

    #[test]
    fn a_walker_leaves_from_between_two_loose_things_that_touch_it() {
        for gap in 0..20 {
            // From a little too narrow to a little too wide.
            let x = 0.525 - 0.0004 + gap as f32 * 5e-5;
            let mut stage = Stage::new(&format!(
                r#"(id: "floor", components: [Transform(position: (0.0, -0.5, 0.0)),
                    BoxCollider(size: (40.0, 1.0, 40.0))]),
                (id: "left", components: [Transform(position: (-{x}, 0.225, 0.0)),
                    Body(Dynamic), BoxCollider(size: (0.45, 0.45, 0.45))]),
                (id: "right", components: [Transform(position: ({x}, 0.225, 0.0)),
                    Body(Dynamic), BoxCollider(size: (0.45, 0.45, 0.45))]),
                (id: "walker", components: [Transform(position: (0.0, 0.01, 0.0)), Walker()]),"#
            ));
            stage.physics.sync(&mut stage.world, &stage.models);
            let entity = stage.ids["walker"];
            let walker = stage.world.get::<Walker>(entity).unwrap().clone();
            let feet = Vec3::new(0.0, 0.01, 0.0);
            let mut go = |x: f32, z: f32| {
                let way = Vec3::new(x, 0.0, z);
                let done = stage.physics.walk(entity, &walker, feet, way, true);
                done.unwrap().moved
            };
            let moved = go(0.0, -0.05);
            assert!(moved.z < -0.045, "{x}: {moved}");
            // Not through them.
            let moved = go(0.05, 0.0);
            assert!(moved.x < 0.002, "{x}: {moved}");
        }
    }

    #[test]
    fn what_bounces_comes_back_and_a_rolling_ball_stops() {
        let ball = |rest: &str| {
            format!(
                r#"{FLOOR}(id: "ball", components: [Transform(position: (0.0, 2.5, 0.0)),
                    Body(Dynamic), BallCollider({rest})]),"#
            )
        };
        for (bounce, back) in [(0.0, 0.0), (0.5, 0.5), (0.8, 1.28)] {
            let mut stage = Stage::new(&ball(&format!("bounce: {bounce:?}")));
            // It falls 2 m in 38 steps.
            stage.step(40);
            let mut highest = 0.0_f32;
            for _ in 0..60 {
                stage.step(1);
                highest = highest.max(stage.position("ball").y - 0.5);
            }
            assert!((highest - back).abs() < 0.15, "{bounce}: {highest}");
        }

        for (rolling, stops) in [(0.0, false), (2.0, true)] {
            let mut stage = Stage::new(&ball(&format!("rolling: {rolling:?}")));
            stage.step(120);
            let id = stage.ids["ball"];
            let (way, spin) = (Vec3::X, Vec3::NEG_Z * 2.0);
            stage.physics.set_velocity(id, way, spin);
            stage.step(480);
            let speed = stage.physics.velocity(id).unwrap()[0].length();
            assert_eq!(speed < 0.05, stops, "{rolling}: {speed}");
        }
    }

    #[test]
    fn a_cylinder_rolls_on_its_side_and_not_on_its_end() {
        for (turn, rolls) in [(90.0, true), (0.0, false)] {
            // Lying, its axis is along X.
            let mut stage = Stage::new(&format!(
                r#"{FLOOR}(id: "can", components: [
                    Transform(position: (0.0, 0.07, 0.0), rotation: (0.0, 0.0, {turn:?})),
                    Body(Dynamic), CylinderCollider(radius: 0.055, height: 0.14, mass: 1.0)]),"#
            ));
            stage.step(30);
            let id = stage.ids["can"];
            stage.physics.set_velocity(id, Vec3::Z, Vec3::ZERO);
            stage.step(120);
            let at = stage.position("can");
            assert_eq!(at.z > 0.8, rolls, "{turn}: {at}");
            let height = if rolls { 0.055 } else { 0.07 };
            assert!((at.y - height).abs() < 0.005, "{turn}: {at}");
        }
    }

    #[test]
    fn a_cylinder_follows_the_scale() {
        let stage = Stage::new(
            r#"(id: "can", components: [Transform(scale: (4.0, 3.0, 1.0)), CylinderCollider()]),"#,
        );
        assert!((stage.down(1.9).unwrap().point.y - 1.5).abs() < 1e-3);
        assert_eq!(stage.down(2.1), None);
    }

    #[test]
    fn a_sensor_weighs_nothing() {
        let stage = Stage::new(
            r#"(id: "crate", components: [Body(Dynamic), BoxCollider(mass: 4.0),
                BallCollider(radius: 2.0, mass: 90.0, sensor: true)]),"#,
        );
        assert_eq!(stage.physics.mass(stage.ids["crate"]), Some(4.0));
    }

    #[test]
    fn warnings_name_the_entity_as_the_scene_does() {
        let mut stage = Stage::new(FLOOR);
        assert_eq!(name(&stage.world, stage.ids["floor"]), "\"floor\"");
        let new = stage.world.spawn_empty().id();
        assert!(name(&stage.world, new).contains("created by the game"));
    }

    /// Smallest and largest corner of what [`outline`] draws for an entity.
    fn outlined(stage: &Stage, id: &str) -> Option<[Vec3; 2]> {
        let entity = stage.ids[id];
        let local = stage.world.get::<Transform>(entity).unwrap().matrix();
        let matrix = matrix_above(&stage.world, entity) * local;
        let lines = outline(&stage.world, entity, matrix, &stage.models);
        let points = lines.into_iter().flatten().map(|point| [point, point]);
        points.reduce(|[low, high], [point, _]| [low.min(point), high.max(point)])
    }

    #[test]
    fn outlines_fit_the_colliders_of_the_simulation() {
        let place = "position: (1.0, 2.0, 3.0), rotation: (20.0, 40.0, 0.0), \
                     scale: (2.0, 0.5, 3.0)";
        let offset = "offset: (0.3, -0.2, 0.1)";
        for (kind, body, component) in [
            (
                Kind::Box,
                "",
                format!("BoxCollider(size: (1.0, 2.0, 0.5), {offset})"),
            ),
            (
                Kind::Ball,
                "",
                format!("BallCollider(radius: 0.4, {offset})"),
            ),
            (
                Kind::Cylinder,
                "",
                format!("CylinderCollider(radius: 0.4, height: 1.5, {offset})"),
            ),
            (
                Kind::Mesh,
                "",
                "Model(path: \"ground.glb\"), MeshCollider()".to_owned(),
            ),
            (
                Kind::Walker,
                "",
                "Walker(height: 1.6, radius: 0.25)".to_owned(),
            ),
            // Placed relative to a body, which has no scale.
            (
                Kind::Box,
                "Body(Dynamic), ",
                format!("BoxCollider(size: (1.0, 2.0, 0.5), {offset})"),
            ),
            (
                Kind::Cylinder,
                "Body(Kinematic), ",
                format!("CylinderCollider(radius: 0.4, height: 1.5, {offset})"),
            ),
        ] {
            // One that leans is refused.
            let place = match kind {
                Kind::Walker => place.replace("20.0, 40.0", "0.0, 40.0"),
                _ => place.to_owned(),
            };
            let stage = Stage::new(&format!(
                "(id: \"rig\", components: [Transform(position: (5.0, 0.0, 0.0), \
                 rotation: (0.0, 30.0, 0.0), scale: (1.0, 2.0, 1.0))]),
                 (id: \"solid\", parent: \"rig\", components: [Transform({place}), \
                 {body}{component}]),"
            ));
            let record = &stage.physics.colliders[&(stage.ids["solid"], kind)];
            let real = stage.physics.collider(record).unwrap().compute_aabb();
            let [low, high] = outlined(&stage, "solid").unwrap();
            // A circle of 32 sides is up to 0.5% smaller than a round one.
            let slack = (outward(real.maxs) - outward(real.mins)).max_element() * 0.01;
            let case = format!("{body}{component}: {low} {high}, not {real:?}");
            assert!(low.abs_diff_eq(outward(real.mins), slack), "{case}");
            assert!(high.abs_diff_eq(outward(real.maxs), slack), "{case}");
        }
    }

    #[test]
    fn outlines_show_each_edge_once_and_large_meshes_as_a_box() {
        let mesh = "(id: \"mesh\", components: [Model(path: \"ground.glb\"), MeshCollider()]),";
        let mut stage = Stage::new(mesh);
        let count = |stage: &Stage| {
            let mesh = stage.ids["mesh"];
            outline(&stage.world, mesh, Mat4::IDENTITY, &stage.models).len()
        };
        // Four sides and the diagonal.
        assert_eq!(count(&stage), 5);
        let small = outlined(&stage, "mesh").unwrap();
        // A model may have vertices of its own for each triangle.
        let ground = stage.models.get_mut("ground.glb").unwrap();
        let primitive = &mut ground.primitives[0];
        let corners: Vec<u32> = primitive.indices.clone();
        let split = corners.iter().map(|&i| primitive.positions[i as usize]);
        primitive.positions = split.collect();
        primitive.normals = vec![Vec3::Y; 6];
        primitive.uvs = vec![glam::Vec2::ZERO; 6];
        primitive.indices = (0..6).collect();
        assert_eq!(count(&stage), 5);

        let ground = stage.models.get_mut("ground.glb").unwrap();
        ground.primitives[0].indices = [0, 1, 2, 3, 4, 5].repeat(MAX_EDGES);
        assert_eq!(count(&stage), 12);
        assert_eq!(outlined(&stage, "mesh").unwrap(), small);
        stage.models.clear();
        assert_eq!(count(&stage), 0);
    }

    #[test]
    fn what_is_nowhere_or_not_solid_has_no_outline() {
        let stage = Stage::new(&format!("{FLOOR}(id: \"empty\"),"));
        let of =
            |id: &str, matrix| outline(&stage.world, stage.ids[id], matrix, &stage.models).len();
        assert_eq!(of("empty", Mat4::IDENTITY), 0);
        assert_eq!(of("floor", Mat4::IDENTITY), 12);
        assert_eq!(of("floor", Mat4::from_scale(Vec3::NAN)), 0);
        for scale in [Vec3::ZERO, Vec3::new(-1.0, 1.0, 1.0)] {
            let floor = stage.ids["floor"];
            let lines = outline(&stage.world, floor, Mat4::from_scale(scale), &stage.models);
            assert!(lines.iter().flatten().all(|point| point.is_finite()));
        }
    }
}
