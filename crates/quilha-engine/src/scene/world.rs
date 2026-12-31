//! The one place where records become a `World` and a `World` becomes what the
//! renderer draws.

use std::collections::HashMap;
use std::path::Path;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::{ChildOf, Children};
use bevy_ecs::name::Name;
use bevy_ecs::query::Without;
use bevy_ecs::world::World;
use glam::{Mat4, Vec3};
use quilha_assets::HumanBone;
use quilha_render as render;

use crate::animation::{Playing, Poser};
use crate::character::Viewing;
use crate::locomotion::{Moving, walker_of};

use super::{
    Attach, Camera, Camera2d, Document, EntityRecord, Fog, LightVolume, Material, Materials, Model,
    Models, PlayerView, PointLight, Problem, ReflectionProbe, SceneError, SceneErrors, Shape, Sky,
    SpotLight, Sun, Surface, Transform, Walker,
};

/// The id the entity has in its scene.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SceneId(pub String);

/// Marks the camera [`SceneApp`](super::SceneApp) adds to a world that has
/// none, so that it loses to any other.
#[derive(Component)]
pub(super) struct FallbackCamera;

/// Adds the entities to `world` and returns them by id.
pub fn spawn(world: &mut World, entities: &[EntityRecord]) -> HashMap<String, Entity> {
    let mut ids = HashMap::with_capacity(entities.len());
    let spawned: Vec<Entity> = entities
        .iter()
        .map(|record| {
            let mut entity =
                world.spawn((SceneId(record.id.clone()), Name::new(record.name.clone())));
            for data in &record.components {
                data.clone().insert_into(&mut entity);
            }
            let entity = entity.id();
            ids.insert(record.id.clone(), entity);
            entity
        })
        .collect();
    // A second pass, as a parent may come after its child. The order of
    // insertion is the order of the siblings.
    for (record, &entity) in entities.iter().zip(&spawned) {
        if let Some(&parent) = record.parent.as_ref().and_then(|id| ids.get(id)) {
            world.entity_mut(entity).insert(ChildOf(parent));
        }
    }
    ids
}

/// Where a thing that physics or the game moves was before the last step, for
/// [`extract`] to draw it in between. [`Physics`](crate::Physics) adds it.
#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct Motion {
    pub before: Transform,
}

/// Starts a step: from now on, what moves is drawn from where it is.
pub(crate) fn remember_places(world: &mut World) {
    let mut moving = world.query::<(&Transform, &mut Motion)>();
    for (transform, mut motion) in moving.iter_mut(world) {
        if motion.before != *transform {
            motion.before = transform.clone();
        }
    }
    let mut playing = world.query::<&mut Playing>();
    for mut playing in playing.iter_mut(world) {
        playing.hold();
    }
    let mut going = world.query::<&mut Moving>();
    for mut going in going.iter_mut(world) {
        going.hold();
    }
}

/// Visits every entity reachable from a root, parents before children and
/// siblings in order. What `visit` returns for an entity is given to its
/// children; roots get `start`.
pub(crate) fn descend<S: Clone>(
    world: &mut World,
    start: S,
    mut visit: impl FnMut(&World, Entity, &S) -> S,
) {
    let mut roots = world.query_filtered::<Entity, Without<ChildOf>>();
    let mut roots: Vec<Entity> = roots.iter(world).collect();
    // Queries group entities by their components, so without this, adding one
    // could change which of two coplanar faces is drawn on top.
    roots.sort_unstable_by_key(|root| root.index_u32());
    let mut stack: Vec<_> = roots
        .into_iter()
        .rev()
        .map(|root| (root, start.clone()))
        .collect();
    while let Some((entity, above)) = stack.pop() {
        let own = visit(world, entity, &above);
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.iter().rev().map(|&child| (child, own.clone())));
        }
    }
}

/// Every entity reachable from a root with its local-to-world matrix, in the
/// order of [`descend`]. `alpha` as in [`extract`].
///
/// Bones are not known, so what an [`Attach`] holds is as if it were not held:
/// for what is seen, use [`walk_held`].
pub(super) fn walk(world: &mut World, alpha: f32) -> Vec<(Entity, Mat4)> {
    walk_held(world, &Models::new(), alpha)
}

/// [`walk`], with what an [`Attach`] holds where the bones of `models` are.
pub(super) fn walk_held(world: &mut World, models: &Models, alpha: f32) -> Vec<(Entity, Mat4)> {
    let mut placed = Vec::new();
    let mut poser = Poser::default();
    // Asking each of thousands of entities would cost more than all the rest.
    let holds = !models.is_empty() && any::<Attach>(world);
    descend(world, Mat4::IDENTITY, |world, entity, above| {
        let above = if holds {
            held(world, models, &mut poser, entity, *above, alpha)
        } else {
            *above
        };
        let local = local_matrix(world, entity, alpha);
        let matrix = local.map_or(above, |local| above * local);
        placed.push((entity, matrix));
        matrix
    });
    placed
}

/// What the [`Transform`] of an entity starts from: `above`, the matrix of its
/// parent, or the bone that an [`Attach`] holds it to. The scale of the bone does
/// not count, as many skeletons are in centimeters.
pub(super) fn held(
    world: &World,
    models: &Models,
    poser: &mut Poser,
    entity: Entity,
    above: Mat4,
    alpha: f32,
) -> Mat4 {
    let mut bone = || {
        let attach = world.get::<Attach>(entity)?;
        let parent = world.get::<ChildOf>(entity)?.parent();
        let model = models.get(&world.get::<Model>(parent)?.path)?;
        let rig = model.rig.as_ref()?;
        let node = rig.bone(&attach.bone)?;
        poser.pose(rig, world, parent, above, alpha);
        let (_, rotation, translation) = poser.node(node).to_scale_rotation_translation();
        Some(Mat4::from_rotation_translation(rotation, translation))
    };
    bone().map_or(above, |bone| above * bone)
}

/// Local to parent, `alpha` of the way from the previous step to the last one.
fn local_matrix(world: &World, entity: Entity, alpha: f32) -> Option<Mat4> {
    let now = world.get::<Transform>(entity)?;
    let motion = world.get::<Motion>(entity);
    let Some(Motion { before }) = motion.filter(|motion| alpha < 1.0 && motion.before != *now)
    else {
        // The same bits as without `Motion`.
        return Some(now.matrix());
    };
    let position = Vec3::from_array(before.position).lerp(Vec3::from_array(now.position), alpha);
    let orientation = if world.get::<Walker>(entity).is_some() {
        // Looking around has no delay.
        now.orientation()
    } else {
        before.orientation().slerp(now.orientation(), alpha)
    };
    Some(Mat4::from_scale_rotation_translation(
        Vec3::from_array(now.scale),
        orientation,
        position,
    ))
}

/// The first camera in the hierarchy, or the fallback if there is no other.
fn choose_camera(world: &World, placed: &[(Entity, Mat4)]) -> Option<(Entity, Mat4)> {
    let cameras = || {
        placed
            .iter()
            .copied()
            .filter(|&(entity, _)| world.get::<Camera>(entity).is_some())
    };
    cameras()
        .find(|&(entity, _)| world.get::<FallbackCamera>(entity).is_none())
        .or_else(|| cameras().next())
}

/// The camera [`extract`] looks through.
pub(crate) fn active_camera(world: &mut World) -> Option<Entity> {
    let placed = walk(world, 1.0);
    choose_camera(world, &placed).map(|(entity, _)| entity)
}

/// Meters from the plane to a 2D camera, which only needs to see it.
const FLAT_DISTANCE: f32 = 1000.0;

/// What the renderer draws for `world`. A missing camera, sun or sky takes the
/// renderer's default, so the scene is never black. A `Model` that is not in
/// `models` is not drawn, and what has a `Surface` that is not in `materials` is
/// drawn as without it. With a `Camera2d`, the camera looks straight at the
/// XY plane, without perspective. Sprites are not included: they come from
/// [`extract_sprites`](super::extract_sprites).
///
/// What physics or a clip moves is drawn `alpha` of the way from where it was
/// before the last step (0) to where it is (1).
pub fn extract(
    world: &mut World,
    models: &Models,
    materials: &Materials,
    alpha: f32,
) -> render::Scene {
    let placed = walk_held(world, models, alpha);
    extract_placed(world, models, materials, &placed, alpha)
}

/// Whether anything has a `C`, without asking every entity.
fn any<C: Component>(world: &mut World) -> bool {
    world.query::<&C>().iter(world).next().is_some()
}

/// [`extract`] with [`walk_held`] already made.
pub(super) fn extract_placed(
    world: &mut World,
    models: &Models,
    materials: &Materials,
    placed: &[(Entity, Mat4)],
    alpha: f32,
) -> render::Scene {
    // Scenes of thousands of sprites have none of most of these: looking for
    // them in every entity would cost more than the sprites.
    let modeled = !models.is_empty() && any::<Model>(world);
    let points = any::<PointLight>(world);
    let spots = any::<SpotLight>(world);
    let shapes = any::<Shape>(world);
    let covered = !materials.is_empty() && any::<Surface>(world);
    let cameras = any::<Camera>(world);
    let (flats, fogs) = (any::<Camera2d>(world), any::<Fog>(world));
    let volumes = any::<LightVolume>(world);
    let views = any::<PlayerView>(world);
    let (suns, skies) = (any::<Sun>(world), any::<Sky>(world));
    let world = &*world;
    let placed_if = |any: bool| if any { placed } else { &[] };
    let mut scene = render::Scene::default();
    let mut poser = Poser::default();
    let headless = if views { headless(world, placed) } else { None };
    let things = modeled || points || spots || shapes;
    // Only the camera does not see what is on its own head.
    let sight_of = |entity| {
        if headless.is_some_and(|walker| is_on_head(world, models, walker, entity)) {
            render::Sight::Others
        } else {
            render::Sight::All
        }
    };
    for &(entity, matrix) in placed_if(things) {
        let surface = world.get::<Surface>(entity).filter(|_| covered);
        let model = world.get::<Model>(entity);
        if let Some(model) = model.and_then(|model| models.get(&model.path)) {
            let first_pose = scene.poses.len();
            let mut without_head = None;
            if let Some(rig) = &model.rig {
                poser.pose(rig, world, entity, matrix, alpha);
                let mut add = |poser: &Poser, first: u64| {
                    let skins = (first..).zip(&rig.skins);
                    scene.poses.extend(skins.map(|(number, skin)| render::Pose {
                        key: key(entity, number),
                        joints: poser.joints(skin),
                    }));
                };
                add(&poser, 0);
                let head = rig.bones.get(HumanBone::Head);
                let own = walker_of(world, entity).filter(|&walker| headless == Some(walker));
                if let Some(head) = head.filter(|_| own.is_some()) {
                    poser.shrink(rig, head);
                    add(&poser, HEADLESS);
                    without_head = Some(first_pose + rig.skins.len());
                }
            }
            let sight = sight_of(entity);
            let first_mesh = scene.meshes.len();
            scene
                .meshes
                .extend((1..).zip(&model.parts).map(|(number, part)| {
                    let mut part = *part;
                    let name = model.materials.get(number as usize - 1);
                    let material = name.and_then(|name| materials.of_part(surface, name));
                    part.material = material.unwrap_or(part.material);
                    part.transform = matrix * part.transform;
                    part.key = key(entity, number);
                    part.pose = part.pose.map(|skin| first_pose + skin);
                    part.sight = sight;
                    part
                }));
            if let Some(first) = without_head {
                for index in first_mesh..scene.meshes.len() {
                    let part = &mut scene.meshes[index];
                    let Some(pose) = part.pose else { continue };
                    let seen = render::MeshInstance {
                        pose: Some(pose - first_pose + first),
                        sight: render::Sight::Camera,
                        ..*part
                    };
                    part.sight = render::Sight::Others;
                    scene.meshes.push(seen);
                }
            }
        }
        if let Some(light) = world.get::<PointLight>(entity) {
            scene.lights.push(render::Light {
                position: matrix.transform_point3(Vec3::ZERO),
                color: Vec3::from_array(light.color),
                range: light.range,
                kind: render::LightKind::Point,
                shadows: light.shadows,
            });
        }
        if let Some(light) = world.get::<SpotLight>(entity) {
            scene.lights.push(render::Light {
                position: matrix.transform_point3(Vec3::ZERO),
                color: Vec3::from_array(light.color),
                range: light.range,
                kind: render::LightKind::Spot {
                    direction: forward(matrix),
                    inner_angle: light.inner_angle.to_radians(),
                    outer_angle: light.outer_angle.to_radians(),
                },
                shadows: light.shadows,
            });
        }
        let Some(&shape) = world.get::<Shape>(entity) else {
            continue;
        };
        if let (Some(material), Some(mesh)) = (materials.of_shape(surface), materials.shape(shape))
        {
            scene.meshes.push(render::MeshInstance {
                mesh,
                material,
                transform: matrix,
                key: key(entity, 0),
                pose: None,
                sight: sight_of(entity),
            });
            continue;
        }
        let material = world.get::<Material>(entity);
        scene.objects.push(render::Object {
            shape: match shape {
                Shape::Cube => render::Shape::Cube,
                Shape::Sphere => render::Shape::Sphere,
                Shape::Plane => render::Shape::Plane,
            },
            // Never decomposed: a scaled parent of a rotated child shears it.
            transform: matrix,
            material: material.map_or_else(Default::default, |material| render::Material {
                color: Vec3::from_array(material.color),
                roughness: material.roughness,
                metallic: material.metallic,
                emissive: Vec3::from_array(material.emissive),
                grid: material.grid,
            }),
            key: key(entity, 0),
            sight: sight_of(entity),
        });
    }
    if let Some((entity, matrix)) = choose_camera(world, placed_if(cameras))
        && let Some(lens) = world.get::<Camera>(entity)
    {
        place_camera(&mut scene.camera, lens, matrix);
        // Another camera does not continue the picture of this one.
        let cuts = world
            .get::<Viewing>(entity)
            .map_or(0, |viewing| viewing.cuts);
        // Far from the bits of any entity.
        scene.camera.shot = entity.to_bits() ^ cuts.rotate_right(8);
        scene.effects.bloom = lens.bloom;
    }
    let flat = placed_if(flats)
        .iter()
        .find_map(|&(entity, matrix)| Some((entity, matrix, world.get::<Camera2d>(entity)?)));
    if let Some((entity, matrix, lens)) = flat {
        scene.backdrop = Some(Vec3::from_array(lens.background));
        let position = matrix.transform_point3(Vec3::ZERO);
        scene.camera = render::Camera {
            position: position.truncate().extend(FLAT_DISTANCE),
            projection: render::Projection::Orthographic {
                height: lens.height,
                far: 2.0 * FLAT_DISTANCE,
            },
            shot: entity.to_bits(),
            ..Default::default()
        };
    }
    scene.fog = placed_if(fogs)
        .iter()
        .find_map(|&(entity, _)| world.get::<Fog>(entity))
        .map(|fog| render::Fog {
            color: Vec3::from_array(fog.color),
            density: fog.density,
            anisotropy: fog.anisotropy,
        });
    // The first one, as `bake_settings` takes it.
    scene.volume = placed_if(volumes).iter().find_map(|&(entity, matrix)| {
        let volume = world.get::<LightVolume>(entity)?;
        Some(render::LightVolume {
            transform: matrix,
            spacing: volume.spacing,
        })
    });
    if let Some(sun) = placed_if(suns)
        .iter()
        .find_map(|&(entity, _)| world.get::<Sun>(entity))
    {
        scene.sun = render::Sun {
            direction: Vec3::from_array(sun.direction),
            color: Vec3::from_array(sun.color),
            shadow_distance: sun.shadow_distance,
        };
    }
    if let Some(sky) = placed_if(skies)
        .iter()
        .find_map(|&(entity, _)| world.get::<Sky>(entity))
    {
        scene.sky = render::Sky {
            zenith: Vec3::from_array(sky.zenith),
            horizon: Vec3::from_array(sky.horizon),
            ground: Vec3::from_array(sky.ground),
        };
    }
    scene
}

/// Of the poses that lack a head, after any number of skins.
const HEADLESS: u64 = 1 << 32;

/// The walker that the picture is seen from within the head of.
fn headless(world: &World, placed: &[(Entity, Mat4)]) -> Option<Entity> {
    let (camera, _) = choose_camera(world, placed)?;
    // The rules may have taken the camera from it, as for a cut scene.
    world.get::<PlayerView>(camera)?;
    let viewing = world.get::<Viewing>(camera)?;
    walker_of(world, camera).filter(|_| viewing.in_head)
}

/// Whether an [`Attach`] holds the entity, or one above it, to the head of
/// `walker`, or to what is on it.
fn is_on_head(world: &World, models: &Models, walker: Entity, entity: Entity) -> bool {
    let mut next = Some(entity);
    while let Some(at) = next {
        let parent = world.get::<ChildOf>(at).map(ChildOf::parent);
        let on_head = || {
            let attach = world.get::<Attach>(at)?;
            let body = parent?;
            let model = models.get(&world.get::<Model>(body)?.path)?;
            let rig = model.rig.as_ref()?;
            let head = rig.bones.get(HumanBone::Head)?;
            let mut node = rig.bone(&attach.bone);
            while node.is_some_and(|node| node != head) {
                node = node.and_then(|node| rig.nodes[node].parent);
            }
            (node.is_some() && walker_of(world, body)? == walker).then_some(())
        };
        if on_head().is_some() {
            return true;
        }
        next = parent;
    }
    false
}

/// What tells one thing drawn from the others, the same in every frame: FNV-1a
/// of the entity and of which of its things it is (0 for the shape, then the
/// parts of its model; poses are numbered apart, by skin). Never 0, which is for
/// what never moves.
fn key(entity: Entity, number: u64) -> u64 {
    [entity.to_bits(), number]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
        .max(1)
}

/// The boxes of `world` whose light is to be baked, with the first
/// `LightVolume` of the hierarchy.
pub(crate) fn bake_settings(world: &mut World) -> render::BakeSettings {
    let mut all = render::BakeSettings::default();
    for (entity, matrix) in walk(world, 1.0) {
        let own = own_boxes(world, entity, matrix);
        all.volume = all.volume.or(own.volume);
        all.probes.extend(own.probes);
    }
    all
}

/// The boxes of a single entity.
fn own_boxes(world: &World, entity: Entity, transform: Mat4) -> render::BakeSettings {
    let volume = world.get::<LightVolume>(entity);
    let probe = world.get::<ReflectionProbe>(entity).map(|probe| {
        // In meters: only the directions of the box count, not its size.
        let sides = [transform.x_axis, transform.y_axis, transform.z_axis];
        let offset: Vec3 = sides
            .iter()
            .zip(probe.offset)
            .map(|(side, meters)| side.truncate().normalize_or_zero() * meters)
            .sum();
        render::ReflectionProbe {
            transform,
            position: transform.transform_point3(Vec3::ZERO) + offset,
        }
    });
    render::BakeSettings {
        volume: volume.map(|&LightVolume { spacing }| render::LightVolume { transform, spacing }),
        probes: probe.into_iter().collect(),
    }
}

/// Finds the boxes that `quilha bake` would refuse. Needs no GPU, but does not
/// tell whether a probe is inside of something.
pub fn check_boxes(document: &Document) -> Result<(), SceneErrors> {
    let mut world = World::new();
    spawn(&mut world, document.entities());
    let mut errors = Vec::new();
    for (entity, matrix) in walk(&mut world, 1.0) {
        let own = own_boxes(&world, entity, matrix);
        if own.volume.is_none() && own.probes.is_empty() {
            continue;
        }
        if let Err(error) = own.check() {
            errors.push(SceneError {
                file: document.path().map(Path::to_owned),
                entity: world.get::<SceneId>(entity).map(|id| id.0.clone()),
                ..Problem::BadBox(error.to_string()).into()
            });
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(SceneErrors(errors))
    }
}

/// Where the local `-Z` of `matrix` points, in the world.
fn forward(matrix: Mat4) -> Vec3 {
    matrix
        .transform_vector3(Vec3::NEG_Z)
        .normalize_or(Vec3::NEG_Z)
}

/// The renderer's camera has no roll or scale, so only the position and the
/// direction of `matrix` are kept.
fn place_camera(camera: &mut render::Camera, lens: &Camera, matrix: Mat4) {
    let forward = forward(matrix);
    let level = forward.x * forward.x + forward.z * forward.z;
    camera.position = matrix.transform_point3(Vec3::ZERO);
    // `asin(y)` would lose precision close to straight up or down.
    camera.pitch = forward.y.atan2(level.sqrt());
    camera.yaw = if level < 1e-8 {
        // Straight up or down, only the right axis still tells the yaw.
        let right = matrix.transform_vector3(Vec3::X);
        (-right.z).atan2(right.x)
    } else {
        (-forward.x).atan2(-forward.z)
    };
    camera.fov_y = lens.fov_y.to_radians();
    camera.near = lens.near;
    camera.exposure = lens.exposure;
}

#[cfg(test)]
pub(super) mod tests {
    use std::collections::HashSet;

    use quilha_render::{Gpu, OffscreenTarget, RenderError, Renderer};

    use super::*;
    use crate::animation::Rig;
    use crate::scene::{ComponentData, GpuModel};
    use crate::upload_model;

    pub(crate) fn record(
        id: &str,
        parent: Option<&str>,
        components: Vec<ComponentData>,
    ) -> EntityRecord {
        EntityRecord {
            id: id.to_owned(),
            name: format!("Name of {id}"),
            parent: parent.map(str::to_owned),
            components,
        }
    }

    pub(crate) fn placed(position: [f32; 3], rotation: [f32; 3]) -> ComponentData {
        ComponentData::Transform(Transform {
            position,
            rotation,
            ..Default::default()
        })
    }

    fn painted(red: f32) -> ComponentData {
        ComponentData::Material(Material {
            color: [red, 0.0, 0.0],
            ..Default::default()
        })
    }

    fn extracted(entities: &[EntityRecord]) -> render::Scene {
        let mut world = World::new();
        spawn(&mut world, entities);
        extract(&mut world, &Models::new(), &Materials::default(), 1.0)
    }

    fn position(object: &render::Object) -> Vec3 {
        object.transform.transform_point3(Vec3::ZERO)
    }

    #[test]
    fn spawn_returns_every_entity_with_its_id_and_name() {
        let mut world = World::new();
        let ids = spawn(
            &mut world,
            &[
                record("b", Some("a"), Vec::new()),
                record("a", None, Vec::new()),
            ],
        );
        assert_eq!(ids.len(), 2);
        for (id, &entity) in &ids {
            assert_eq!(&world.get::<SceneId>(entity).unwrap().0, id);
            let name = world.get::<Name>(entity).unwrap();
            assert_eq!(name.as_str(), format!("Name of {id}"));
        }
        assert_eq!(world.get::<ChildOf>(ids["b"]).unwrap().parent(), ids["a"]);
    }

    #[test]
    fn children_are_placed_relative_to_their_parents() {
        let cube = ComponentData::Shape(Shape::Cube);
        // Listed child first, which spawn accepts.
        let scene = extracted(&[
            record(
                "grandchild",
                Some("child"),
                vec![placed([0.0, 0.0, -1.0], [0.0; 3]), cube.clone()],
            ),
            record(
                "child",
                Some("parent"),
                vec![placed([2.0, 0.0, 0.0], [0.0, 90.0, 0.0]), cube.clone()],
            ),
            record(
                "parent",
                None,
                vec![placed([10.0, 1.0, 0.0], [0.0, 90.0, 0.0]), cube],
            ),
        ]);
        let expected = [
            Vec3::new(10.0, 1.0, 0.0),
            Vec3::new(10.0, 1.0, -2.0),
            Vec3::new(10.0, 1.0, -1.0),
        ];
        assert_eq!(scene.objects.len(), 3);
        for (object, expected) in scene.objects.iter().zip(expected) {
            assert!(
                position(object).abs_diff_eq(expected, 1e-5),
                "{}",
                position(object)
            );
        }
    }

    #[test]
    fn a_scaled_parent_shears_its_rotated_child() {
        let parent = Transform {
            scale: [3.0, 1.0, 1.0],
            ..Default::default()
        };
        let child = Transform {
            position: [1.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 45.0],
            ..Default::default()
        };
        let expected = parent.matrix() * child.matrix();
        let scene = extracted(&[
            record("parent", None, vec![ComponentData::Transform(parent)]),
            record(
                "child",
                Some("parent"),
                vec![
                    ComponentData::Transform(child),
                    ComponentData::Shape(Shape::Cube),
                ],
            ),
        ]);
        let actual = scene.objects[0].transform;
        assert!(actual.abs_diff_eq(expected, 1e-6), "{actual}");
    }

    #[test]
    fn a_real_camera_beats_an_earlier_fallback() {
        let mut world = World::new();
        let fallback = world.spawn((Camera::default(), FallbackCamera)).id();
        assert_eq!(active_camera(&mut world), Some(fallback));
        let lens = Camera {
            near: 0.5,
            ..Default::default()
        };
        let real = world.spawn(lens).id();
        assert_eq!(active_camera(&mut world), Some(real));
        assert_eq!(
            extract(&mut world, &Models::new(), &Materials::default(), 1.0)
                .camera
                .near,
            0.5
        );
    }

    #[test]
    fn siblings_keep_their_order() {
        let child = |id, red| {
            let cube = ComponentData::Shape(Shape::Cube);
            record(id, Some("group"), vec![cube, painted(red)])
        };
        let scene = extracted(&[
            child("first", 0.1),
            child("second", 0.2),
            record("group", None, Vec::new()),
            child("third", 0.3),
        ]);
        let reds: Vec<f32> = scene.objects.iter().map(|o| o.material.color.x).collect();
        assert_eq!(reds, [0.1, 0.2, 0.3]);
    }

    #[test]
    fn roots_keep_their_order_whatever_their_components() {
        let ball = |id| record(id, None, vec![ComponentData::Shape(Shape::Sphere)]);
        let cube = ComponentData::Shape(Shape::Cube);
        let scene = extracted(&[
            ball("first"),
            record("second", None, vec![cube, painted(0.5)]),
            ball("third"),
        ]);
        let shapes: Vec<_> = scene.objects.iter().map(|object| object.shape).collect();
        use render::Shape::{Cube, Sphere};
        assert_eq!(shapes, [Sphere, Cube, Sphere]);
    }

    #[test]
    fn what_a_scene_omits_takes_the_render_defaults() {
        let scene = extracted(&[record(
            "ball",
            None,
            vec![ComponentData::Shape(Shape::Sphere)],
        )]);
        assert_eq!(scene.objects[0].shape, render::Shape::Sphere);
        assert_eq!(scene.objects[0].transform, Mat4::IDENTITY);
        assert_eq!(
            scene.objects[0].material.color,
            render::Material::default().color
        );
        assert_eq!(scene.camera.position, render::Camera::default().position);
        assert_eq!(scene.sun.color, render::Sun::default().color);
        assert_eq!(scene.sky.zenith, render::Sky::default().zenith);
        assert_eq!(scene.fog, None);
        assert_eq!(scene.effects, render::Effects::default());
    }

    #[test]
    fn components_reach_the_renderer() {
        let scene = extracted(&[
            record(
                "floor",
                None,
                vec![
                    ComponentData::Shape(Shape::Plane),
                    ComponentData::Material(Material {
                        color: [0.1, 0.2, 0.3],
                        roughness: 0.4,
                        metallic: 0.7,
                        emissive: [2.0, 0.5, 0.25],
                        grid: true,
                    }),
                ],
            ),
            record(
                "camera",
                None,
                vec![ComponentData::Camera(Camera {
                    fov_y: 90.0,
                    near: 0.5,
                    exposure: -1.5,
                    bloom: 0.2,
                })],
            ),
            record(
                "fog",
                None,
                vec![ComponentData::Fog(Fog {
                    color: [0.5, 0.6, 0.7],
                    density: 0.1,
                    anisotropy: -0.25,
                })],
            ),
            record(
                "sun",
                None,
                vec![ComponentData::Sun(Sun {
                    direction: [1.0, -2.0, 3.0],
                    color: [4.0, 5.0, 6.0],
                    shadow_distance: 25.0,
                })],
            ),
            record(
                "sky",
                None,
                vec![ComponentData::Sky(Sky {
                    zenith: [0.1, 0.0, 0.0],
                    horizon: [0.0, 0.2, 0.0],
                    ground: [0.0, 0.0, 0.3],
                })],
            ),
        ]);
        let floor = &scene.objects[0];
        assert_eq!(floor.shape, render::Shape::Plane);
        assert_eq!(floor.material.color, Vec3::new(0.1, 0.2, 0.3));
        assert_eq!(floor.material.roughness, 0.4);
        assert!(floor.material.grid);
        assert_eq!(floor.material.metallic, 0.7);
        assert_eq!(floor.material.emissive, Vec3::new(2.0, 0.5, 0.25));
        assert_eq!(scene.camera.exposure, -1.5);
        assert_eq!(scene.effects.bloom, 0.2);
        let fog = render::Fog {
            color: Vec3::new(0.5, 0.6, 0.7),
            density: 0.1,
            anisotropy: -0.25,
        };
        assert_eq!(scene.fog, Some(fog));
        assert_eq!(scene.sun.shadow_distance, 25.0);
        assert_eq!(scene.camera.fov_y, 90_f32.to_radians());
        assert_eq!(scene.camera.near, 0.5);
        assert_eq!(scene.sun.direction, Vec3::new(1.0, -2.0, 3.0));
        assert_eq!(scene.sun.color, Vec3::new(4.0, 5.0, 6.0));
        assert_eq!(scene.sky.zenith, Vec3::new(0.1, 0.0, 0.0));
        assert_eq!(scene.sky.horizon, Vec3::new(0.0, 0.2, 0.0));
        assert_eq!(scene.sky.ground, Vec3::new(0.0, 0.0, 0.3));
    }

    #[test]
    fn keys_are_stable_and_tell_things_apart() {
        let mut world = World::new();
        let cube = ComponentData::Shape(Shape::Cube);
        let boat = ComponentData::Model(Model {
            path: "boat.glb".to_owned(),
        });
        let ids = spawn(
            &mut world,
            &[
                record("both", None, vec![cube.clone(), boat.clone()]),
                record("boat", None, vec![boat]),
                record("cube", None, vec![cube]),
            ],
        );
        // Real parts, since handles cannot be made up: the two of them.
        let gpu = match Gpu::headless() {
            Ok(gpu) => gpu,
            Err(RenderError::NoAdapter { .. }) if std::env::var("QUILHA_REQUIRE_GPU").is_err() => {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/model/assets/boat.glb");
        let boat = quilha_assets::load_gltf(&file).unwrap();
        let mut parts = upload_model(&boat, &gpu, &mut renderer).unwrap();
        parts.truncate(2);
        let boat = GpuModel {
            parts,
            ..Default::default()
        };
        let models = Models::from([("boat.glb".to_owned(), boat)]);
        let keys = |world: &mut World| -> Vec<u64> {
            let scene = extract(world, &models, &Materials::default(), 1.0);
            let objects = scene.objects.iter().map(|object| object.key);
            objects.chain(scene.meshes.iter().map(|m| m.key)).collect()
        };
        let first = keys(&mut world);
        assert_eq!(first.len(), 6);
        assert!(!first.contains(&0));
        assert_eq!(first.iter().collect::<HashSet<_>>().len(), 6);

        world.get_mut::<Transform>(ids["cube"]).unwrap().position = [1.0; 3];
        world.entity_mut(ids["both"]).insert(Material::default());
        assert_eq!(keys(&mut world), first);
    }

    #[test]
    fn only_the_camera_does_not_see_the_head_it_is_in() {
        let gpu = match Gpu::headless() {
            Ok(gpu) => gpu,
            Err(RenderError::NoAdapter { .. }) if std::env::var("QUILHA_REQUIRE_GPU").is_err() => {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/model/assets/boat.glb");
        let boat = quilha_assets::load_gltf(&file).unwrap();
        let mut parts = upload_model(&boat, &gpu, &mut renderer).unwrap();
        parts.truncate(1);
        parts[0].pose = Some(0);
        let mut body = crate::gestures::tests::body();
        // The chest and the head.
        body.skins[0].joints = vec![8, 9];
        body.skins[0].inverse_binds = vec![Mat4::IDENTITY; 2];
        let model = GpuModel {
            parts,
            rig: Rig::of(&body),
            materials: Vec::new(),
        };
        let models = Models::from([("body.glb".to_owned(), model)]);
        let held = |id: &str, parent: &str, bone: Option<&str>| {
            let bone = bone.map(str::to_owned);
            let attach = bone.map(|bone| ComponentData::Attach(Attach { bone }));
            let shape = ComponentData::Shape(Shape::Cube);
            let components = std::iter::once(shape).chain(attach).collect();
            record(id, Some(parent), components)
        };
        let body = |id: &str, parent: Option<&str>| {
            let path = "body.glb".to_owned();
            record(id, parent, vec![ComponentData::Model(Model { path })])
        };
        let mut world = World::new();
        let ids = spawn(
            &mut world,
            &[
                record(
                    "walker",
                    None,
                    vec![ComponentData::Walker(Walker::default())],
                ),
                record(
                    "eyes",
                    Some("walker"),
                    vec![
                        ComponentData::Camera(Camera::default()),
                        ComponentData::PlayerView(PlayerView::default()),
                    ],
                ),
                body("body", Some("walker")),
                held("hat", "body", Some("Head")),
                held("feather", "hat", None),
                held("sword", "body", Some("RightHand")),
                body("other", None),
            ],
        );
        let mut seen = |in_head| {
            let mut viewing = Viewing::default();
            viewing.in_head = in_head;
            world.entity_mut(ids["eyes"]).insert(viewing);
            extract(&mut world, &models, &Materials::default(), 1.0)
        };
        let sights = |scene: &render::Scene| -> Vec<render::Sight> {
            let objects = scene.objects.iter().map(|object| object.sight);
            objects
                .chain(scene.meshes.iter().map(|m| m.sight))
                .collect()
        };
        use render::Sight::{All, Camera as Own, Others};
        let outside = seen(false);
        assert_eq!(sights(&outside), [All; 5]);
        assert_eq!(outside.poses.len(), 2);

        let inside = seen(true);
        // The hat, the feather, the sword, and the body twice.
        assert_eq!(sights(&inside), [Others, Others, All, Others, Own, All]);
        assert_eq!(inside.poses.len(), 3);
        let keys: HashSet<u64> = inside.poses.iter().map(|pose| pose.key).collect();
        assert_eq!(keys.len(), 3);
        let pose = |mesh: usize| &inside.poses[inside.meshes[mesh].pose.unwrap()].joints;
        assert_eq!(pose(0), &outside.poses[0].joints);
        let [whole, own] = [pose(0), pose(1)];
        assert_eq!(whole[0], own[0]);
        let size = |joint: Mat4| joint.x_axis.truncate().length();
        assert!(size(whole[1]) > 0.9 && size(own[1]) < 0.01);

        // The view is gone, and what it left behind does not count.
        world.entity_mut(ids["eyes"]).remove::<PlayerView>();
        let scene = extract(&mut world, &models, &Materials::default(), 1.0);
        assert_eq!(sights(&scene), [All; 5]);
    }

    #[test]
    fn what_is_attached_follows_the_bone_with_all_below_it() {
        let path = "body.glb".to_owned();
        let mut body = crate::locomotion::tests::body();
        // As a skeleton in centimeters.
        body.nodes[0].rest.scale = Vec3::splat(0.01);
        for node in &mut body.nodes[1..] {
            node.rest.translation *= 100.0;
        }
        let model = GpuModel {
            parts: Vec::new(),
            rig: Rig::of(&body),
            materials: Vec::new(),
        };
        let models = Models::from([(path.clone(), model)]);
        let attach = |bone: &str| {
            ComponentData::Attach(Attach {
                bone: bone.to_owned(),
            })
        };
        let mut world = World::new();
        let ids = spawn(
            &mut world,
            &[
                record(
                    "body",
                    None,
                    vec![
                        placed([5.0, 0.0, 0.0], [0.0; 3]),
                        ComponentData::Model(Model { path }),
                    ],
                ),
                record(
                    "sword",
                    Some("body"),
                    vec![placed([0.0, 0.0, 0.1], [0.0; 3]), attach("RightHand")],
                ),
                record(
                    "tip",
                    Some("sword"),
                    vec![placed([0.0, 0.0, 1.0], [0.0; 3])],
                ),
                record("lost", Some("body"), vec![attach("Tail")]),
            ],
        );
        let places = |world: &mut World, models: &Models| -> HashMap<Entity, Mat4> {
            walk_held(world, models, 1.0).into_iter().collect()
        };
        let at = |places: &HashMap<Entity, Mat4>, id: &str| places[&ids[id]].w_axis.truncate();
        let found = places(&mut world, &models);
        // The hand is at (-0.4, 1.2, 0) of the body.
        assert!(at(&found, "sword").abs_diff_eq(Vec3::new(4.6, 1.2, 0.1), 1e-4));
        assert!(at(&found, "tip").abs_diff_eq(Vec3::new(4.6, 1.2, 1.1), 1e-4));
        assert_eq!(at(&found, "lost"), Vec3::X * 5.0);
        // Before the model is there, it stands at its parent.
        let found = places(&mut world, &Models::new());
        assert_eq!(at(&found, "sword"), Vec3::new(5.0, 0.0, 0.1));
        // By the name in the file as well.
        world.entity_mut(ids["sword"]).insert(Attach {
            bone: "mixamorig:RightHand".to_owned(),
        });
        let found = places(&mut world, &models);
        assert!(at(&found, "sword").abs_diff_eq(Vec3::new(4.6, 1.2, 0.1), 1e-4));
    }

    #[test]
    fn what_moves_is_drawn_between_two_steps() {
        let mut world = World::new();
        let cube = ComponentData::Shape(Shape::Cube);
        let ids = spawn(
            &mut world,
            &[
                record("door", None, vec![cube.clone()]),
                record(
                    "walker",
                    None,
                    vec![ComponentData::Walker(Walker::default())],
                ),
                record("hand", Some("walker"), vec![cube]),
            ],
        );
        for id in ["door", "walker"] {
            let before = Transform::default();
            world.entity_mut(ids[id]).insert(Motion { before });
            let mut place = world.get_mut::<Transform>(ids[id]).unwrap();
            place.position = [2.0, 0.0, 0.0];
            place.rotation = [0.0, 90.0, 0.0];
        }
        let mut drawn = |alpha| {
            let scene = extract(&mut world, &Models::new(), &Materials::default(), alpha);
            [scene.objects[0].transform, scene.objects[1].transform]
        };
        let turned = |x: f32, yaw: f32| {
            Mat4::from_translation(Vec3::X * x) * Mat4::from_rotation_y(yaw.to_radians())
        };
        let [door, hand] = drawn(0.5);
        assert!(door.abs_diff_eq(turned(1.0, 45.0), 1e-5), "{door}");
        assert!(hand.abs_diff_eq(turned(1.0, 90.0), 1e-5), "{hand}");
        let [door, _] = drawn(0.0);
        assert!(door.abs_diff_eq(turned(0.0, 0.0), 1e-5), "{door}");
        let place = Transform {
            position: [2.0, 0.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            ..Default::default()
        };
        assert_eq!(drawn(1.0), [place.matrix(); 2]);

        remember_places(&mut world);
        let scene = extract(&mut world, &Models::new(), &Materials::default(), 0.0);
        assert_eq!(scene.objects[0].transform, place.matrix());
    }

    #[test]
    fn the_shot_changes_with_the_camera_only() {
        let mut world = World::new();
        assert_eq!(
            extract(&mut world, &Models::new(), &Materials::default(), 1.0)
                .camera
                .shot,
            0
        );
        let first = world.spawn(Camera::default()).id();
        let shot = extract(&mut world, &Models::new(), &Materials::default(), 1.0)
            .camera
            .shot;
        assert_ne!(shot, 0);
        world.get_mut::<Transform>(first).unwrap().position = [5.0; 3];
        assert_eq!(
            extract(&mut world, &Models::new(), &Materials::default(), 1.0)
                .camera
                .shot,
            shot
        );
        world.despawn(first);
        world.spawn(Camera::default());
        assert_ne!(
            extract(&mut world, &Models::new(), &Materials::default(), 1.0)
                .camera
                .shot,
            shot
        );
    }

    #[test]
    fn the_boxes_to_bake_are_placed_in_the_world() {
        let mut world = World::new();
        spawn(
            &mut world,
            &[
                record(
                    "house",
                    None,
                    vec![placed([10.0, 0.0, 0.0], [0.0, 90.0, 0.0])],
                ),
                record(
                    "room",
                    Some("house"),
                    vec![
                        ComponentData::Transform(Transform {
                            position: [0.0, 1.0, 0.0],
                            scale: [6.0, 3.0, 5.0],
                            ..Default::default()
                        }),
                        ComponentData::LightVolume(LightVolume { spacing: 0.5 }),
                        ComponentData::ReflectionProbe(ReflectionProbe {
                            offset: [1.0, 0.0, 2.0],
                        }),
                    ],
                ),
            ],
        );
        let settings = bake_settings(&mut world);
        let volume = settings.volume.unwrap();
        // The picture has the same one, for the traced light.
        assert_eq!(
            extract(&mut world, &Models::new(), &Materials::default(), 1.0).volume,
            Some(volume)
        );
        assert_eq!(volume.spacing, 0.5);
        let center = Vec3::new(10.0, 1.0, 0.0);
        assert_eq!(volume.transform.transform_point3(Vec3::ZERO), center);
        // The house turns +Z to +X and +X to -Z.
        let expected = center + Vec3::new(2.0, 0.0, -1.0);
        let position = settings.probes[0].position;
        assert!(position.abs_diff_eq(expected, 1e-5), "{position}");
        assert_eq!(settings.probes[0].transform, volume.transform);
        settings.check().unwrap();
    }

    #[test]
    fn boxes_that_cannot_be_baked_are_reported_by_entity() {
        let check = |transform: &str, component: &str| {
            let text = format!(
                r#"(version: 1, entities: [
                    (id: "plain", components: [Shape(Cube)]),
                    (id: "room", components: [Transform({transform}), {component}]),
                ])"#
            );
            check_boxes(&Document::from_ron(&text, Path::new("test.ron")).unwrap())
        };
        check("scale: (6.0, 3.0, 5.0)", "LightVolume(), ReflectionProbe()").unwrap();
        let turned = "rotation: (0.0, 90.0, 0.0), scale: (6.0, 3.0, 1.0)";
        check(turned, "ReflectionProbe(offset: (2.5, 0.0, 0.0))").unwrap();

        for (transform, component, expected) in [
            (
                "scale: (50.0, 50.0, 50.0)",
                "LightVolume()",
                "spacing of 2.5",
            ),
            (
                turned,
                "ReflectionProbe(offset: (0.0, 0.0, 2.5))",
                "offset smaller",
            ),
        ] {
            let error = check(transform, component).unwrap_err();
            assert_eq!(error.0[0].entity.as_deref(), Some("room"));
            let error = error.to_string();
            assert!(error.contains(expected), "{error}");
        }
        // Not even the largest spacing is enough.
        let error = check("scale: (900.0, 900.0, 900.0)", "LightVolume()").unwrap_err();
        let error = error.to_string();
        assert!(
            error.contains("box smaller") && !error.contains("spacing"),
            "{error}"
        );
    }

    #[test]
    fn lights_follow_their_parents_and_keep_their_range() {
        let rig = ComponentData::Transform(Transform {
            position: [10.0, 2.0, 0.0],
            rotation: [0.0, 90.0, 0.0],
            scale: [3.0; 3],
        });
        let point = ComponentData::PointLight(PointLight {
            color: [1.0, 2.0, 3.0],
            range: 4.0,
            shadows: true,
        });
        let spot = ComponentData::SpotLight(SpotLight {
            color: [4.0, 5.0, 6.0],
            range: 7.0,
            shadows: false,
            inner_angle: 15.0,
            outer_angle: 45.0,
        });
        // Listed child first: a light does not depend on the order.
        let scene = extracted(&[
            record(
                "point",
                Some("rig"),
                vec![placed([0.0, 0.0, -1.0], [0.0; 3]), point],
            ),
            record(
                "spot",
                Some("rig"),
                vec![placed([0.0; 3], [-90.0, 0.0, 0.0]), spot.clone()],
            ),
            record("level", Some("rig"), vec![spot]),
            record("rig", None, vec![rig]),
        ]);
        let [point, down, level] = scene.lights[..] else {
            panic!("{:?}", scene.lights);
        };
        assert_eq!(point.kind, render::LightKind::Point);
        assert!(
            point.position.abs_diff_eq(Vec3::new(7.0, 2.0, 0.0), 1e-5),
            "{}",
            point.position
        );
        assert_eq!(point.color, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!((point.range, point.shadows), (4.0, true));

        assert_eq!(down.color, Vec3::new(4.0, 5.0, 6.0));
        assert_eq!((down.range, down.shadows), (7.0, false));
        // Pitched down by itself, and turned with the rig.
        for (light, expected) in [(down, Vec3::NEG_Y), (level, Vec3::NEG_X)] {
            let render::LightKind::Spot {
                direction,
                inner_angle,
                outer_angle,
            } = light.kind
            else {
                panic!("{light:?}");
            };
            assert!(direction.abs_diff_eq(expected, 1e-5), "{direction}");
            assert_eq!(inner_angle, 15_f32.to_radians());
            assert_eq!(outer_angle, 45_f32.to_radians());
        }
    }

    #[test]
    fn the_camera_looks_where_its_transform_points() {
        for pitch in [-90.0, -89.999, -35.0, 0.0, 50.0, 89.999, 90.0] {
            for yaw in [30.0, -120.0, 180.0] {
                let parent = placed([1.0, 2.0, 3.0], [0.0, 25.0, 0.0]);
                let local = placed([0.0, 0.0, -2.0], [pitch, yaw, 0.0]);
                let camera = ComponentData::Camera(Camera::default());
                let scene = extracted(&[
                    record("rig", None, vec![parent.clone()]),
                    record("camera", Some("rig"), vec![local.clone(), camera]),
                ]);
                let (ComponentData::Transform(parent), ComponentData::Transform(local)) =
                    (parent, local)
                else {
                    unreachable!()
                };
                let world = parent.matrix() * local.matrix();
                let case = format!("pitch {pitch}, yaw {yaw}");
                let forward = world.transform_vector3(Vec3::NEG_Z);
                assert!(
                    scene.camera.forward().abs_diff_eq(forward, 1e-5),
                    "{case}: {}",
                    scene.camera.forward()
                );
                // At the poles `forward` ignores the yaw: `right` does not.
                let right = world.transform_vector3(Vec3::X);
                assert!(
                    scene.camera.right().abs_diff_eq(right, 1e-5),
                    "{case}: {}",
                    scene.camera.right()
                );
                assert!(
                    scene
                        .camera
                        .position
                        .abs_diff_eq(world.transform_point3(Vec3::ZERO), 1e-5),
                    "{case}"
                );
            }
        }
    }
}
