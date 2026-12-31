//! The rules every scene obeys, whether it comes from a file or from commands.
//! Knows nothing about text: `format.rs` turns a [`Place`] into a line.

use std::collections::{BTreeMap, HashMap};

use bevy_reflect::NamedField;
use glam::Vec3;
use quilha_render::BakedLight;

use super::error::did_you_mean;
use super::schema::{field_limits, field_values, is_whole, texts};
use super::{
    Body, Body2d, ComponentData, ComponentKind, EntityRecord, FieldValue, MATERIAL_EXTENSION,
    MAX_NAME, Problem, Sprite, Surface, is_valid_id,
};

/// The most characters of a text field of a component.
const MAX_TEXT: usize = 1024;

/// The part of an entity a problem is about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Place {
    Id,
    Name,
    Parent,
    /// Position in the entity's component list.
    Component(usize),
    Field(ComponentKind, &'static str),
}

#[derive(Debug)]
pub(crate) struct Issue {
    /// Index in the validated list.
    pub entity: usize,
    pub place: Place,
    pub problem: Problem,
}

/// Every broken rule, in entity order.
pub(crate) fn validate(entities: &[EntityRecord]) -> Vec<Issue> {
    let all: Vec<usize> = (0..entities.len()).collect();
    validate_edit(entities, &all)
}

/// The same for a valid list where only the entities at `edited` were added or
/// changed: the rules of an entity by itself are not checked again on the others.
pub(crate) fn validate_edit(entities: &[EntityRecord], edited: &[usize]) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut is_new = vec![false; entities.len()];
    for &index in edited {
        is_new[index] = true;
        lengths(index, &entities[index], &mut issues);
    }
    // The other problems quote these texts, some of them once per entity.
    if !issues.is_empty() {
        return issues;
    }
    // The first entity with each id, which is the one `parent` refers to.
    let mut ids: HashMap<&str, usize> = HashMap::new();
    let mut singletons: BTreeMap<ComponentKind, &str> = BTreeMap::new();
    let mut reflection_probes = 0;
    for (index, entity) in entities.iter().enumerate() {
        let mut issue = |place, problem| {
            issues.push(Issue {
                entity: index,
                place,
                problem,
            });
        };
        let id = entity.id.as_str();
        let is_new = is_new[index];
        if is_new && !is_valid_id(id) {
            issue(Place::Id, Problem::InvalidId { id: id.to_owned() });
        }
        if *ids.entry(id).or_insert(index) != index {
            let problem = Problem::DuplicateId {
                id: id.to_owned(),
                first_line: None,
            };
            issue(Place::Id, problem);
        }
        if is_new && (entity.name.trim().is_empty() || entity.name.chars().any(char::is_control)) {
            issue(Place::Name, Problem::InvalidName);
        }

        for (position, data) in entity.components.iter().enumerate() {
            let kind = data.kind();
            let above = &entity.components[..position];
            if is_new && above.iter().any(|c| c.kind() == kind) {
                issue(
                    Place::Component(position),
                    Problem::DuplicateComponent { kind },
                );
                continue;
            }
            if matches!(
                kind,
                ComponentKind::Camera
                    | ComponentKind::Sun
                    | ComponentKind::Sky
                    | ComponentKind::Fog
                    | ComponentKind::LightVolume
                    | ComponentKind::Walker
                    | ComponentKind::Camera2d
                    | ComponentKind::Walker2d
            ) {
                if let Some(&first) = singletons.get(&kind) {
                    let first = first.to_owned();
                    issue(
                        Place::Component(position),
                        Problem::SecondOfKind { kind, first },
                    );
                } else {
                    singletons.insert(kind, id);
                }
            }
            if kind == ComponentKind::ReflectionProbe {
                reflection_probes += 1;
                let max = BakedLight::MAX_REFLECTION_PROBES;
                // Once, on the first one too many.
                if reflection_probes == max + 1 {
                    let problem = Problem::TooMany { kind, max };
                    issue(Place::Component(position), problem);
                }
            }
            if !is_new {
                continue;
            }
            for (field, value) in field_values(data) {
                if let Some(problem) = number_problem(kind, field, value) {
                    issue(Place::Field(kind, field.name()), problem);
                }
            }
            if let ComponentData::Model(model) = data
                && !is_model_path(&model.path)
            {
                let path = model.path.clone();
                issue(Place::Field(kind, "path"), Problem::BadModelPath { path });
            }
            if let ComponentData::Animation(animation) = data
                && !animation.file.is_empty()
                && !is_portable(&animation.file, &["clip"])
            {
                let path = animation.file.clone();
                issue(Place::Field(kind, "file"), Problem::BadClipPath { path });
            }
            if let ComponentData::Locomotion(_) | ComponentData::Gestures(_) = data {
                for (field, path) in data.clip_files() {
                    if !is_portable(path, &["clip"]) {
                        let path = path.to_owned();
                        let problem = Problem::BadMove { kind, field, path };
                        issue(Place::Field(kind, field), problem);
                    }
                }
            }
            if let ComponentData::Surface(surface) = data {
                surface_paths(entity, surface, &mut issue);
            }
            // Non-finite angles are already reported.
            if let ComponentData::SpotLight(spot) = data
                && spot.inner_angle.is_finite()
                && spot.outer_angle.is_finite()
                && spot.inner_angle > spot.outer_angle
            {
                let problem = Problem::SpotAngles {
                    inner: spot.inner_angle,
                    outer: spot.outer_angle,
                };
                issue(Place::Field(kind, "inner_angle"), problem);
            }
            if let ComponentData::Sun(sun) = data
                && sun.direction.iter().all(|value| value.is_finite())
                && Vec3::from_array(sun.direction).try_normalize().is_none()
            {
                issue(Place::Field(kind, "direction"), Problem::BadDirection);
            }
        }

        if is_new {
            flat_entity(entity, &mut issue);
        }
        if is_new
            && entity.component(ComponentKind::Camera).is_some()
            && let Some(ComponentData::Transform(transform)) =
                entity.component(ComponentKind::Transform)
        {
            let [pitch, _, roll] = transform.rotation;
            let place = Place::Field(ComponentKind::Transform, "rotation");
            // Non-finite values are already reported.
            if pitch.is_finite() && !(-90.0..=90.0).contains(&pitch) {
                issue(place, Problem::CameraPitch { pitch });
            }
            if roll.is_finite() && roll != 0.0 {
                issue(place, Problem::CameraRoll);
            }
        }
    }

    let parents: Vec<Option<usize>> = entities
        .iter()
        .map(|entity| ids.get(entity.parent.as_deref()?).copied())
        .collect();
    let mut tops = None;
    for (index, entity) in entities.iter().enumerate() {
        if let Some(parent) = &entity.parent
            && parents[index].is_none()
        {
            let tops = tops.get_or_insert_with(|| self::tops(&parents));
            // Itself and what is below it would make a cycle.
            let known = entities
                .iter()
                .zip(&*tops)
                .filter(|&(_, &top)| top != index)
                .map(|(other, _)| other.id.as_str());
            issues.push(Issue {
                entity: index,
                place: Place::Parent,
                problem: Problem::MissingParent {
                    parent: parent.clone(),
                    suggestion: did_you_mean(parent, known).map(str::to_owned),
                },
            });
        }
    }
    cycles(entities, &parents, &mut issues);
    physics(entities, &parents, &mut issues);
    bodies(entities, &parents, &mut issues);
    if let Some(camera) = singletons.get(&ComponentKind::Camera2d) {
        flat_scene(entities, camera, &mut issues);
    }

    issues.sort_by_key(|issue| issue.entity);
    issues
}

/// The limits of the texts, which bound the memory a scene can take.
fn lengths(index: usize, entity: &EntityRecord, issues: &mut Vec<Issue>) {
    // Counting is only needed near the limit, and past it once.
    let over = |text: &str, max: usize| {
        let length = (text.len() > max).then(|| text.chars().count());
        length.filter(|&length| length > max)
    };
    let mut issue = |place, problem| {
        issues.push(Issue {
            entity: index,
            place,
            problem,
        });
    };
    let parent = entity.parent.as_deref().unwrap_or_default();
    for (place, what, text) in [
        (Place::Id, "id", entity.id.as_str()),
        (Place::Name, "name", &entity.name),
        (Place::Parent, "parent", parent),
    ] {
        if let Some(length) = over(text, MAX_NAME) {
            let max = MAX_NAME;
            issue(place, Problem::TooLong { what, length, max });
        }
    }
    for data in &entity.components {
        let kind = data.kind();
        for (field, text) in texts(data) {
            if let Some(length) = over(text, MAX_TEXT) {
                let problem = Problem::LongField {
                    kind,
                    field,
                    length,
                    max: MAX_TEXT,
                };
                issue(Place::Field(kind, field), problem);
            }
        }
    }
}

/// The components of one of the two physics, which follow the same rules.
#[derive(Clone, Copy)]
struct Side {
    body: ComponentKind,
    walker: ComponentKind,
}

const SOLID: Side = Side {
    body: ComponentKind::Body,
    walker: ComponentKind::Walker,
};
const FLAT: Side = Side {
    body: ComponentKind::Body2d,
    walker: ComponentKind::Walker2d,
};

impl Side {
    /// `Body` and `Body2d` are the same choice.
    fn body(self, entity: &EntityRecord) -> Option<Body> {
        match entity.component(self.body)? {
            ComponentData::Body(body) => Some(*body),
            ComponentData::Body2d(body) => Some(match body {
                Body2d::Fixed => Body::Fixed,
                Body2d::Dynamic => Body::Dynamic,
                Body2d::Kinematic => Body::Kinematic,
            }),
            _ => None,
        }
    }

    /// Whether it is a sensor, for its colliders.
    fn sensor(self, data: &ComponentData) -> Option<bool> {
        let (body, sensor) = match data {
            ComponentData::BoxCollider(collider) => (ComponentKind::Body, collider.sensor),
            ComponentData::BallCollider(collider) => (ComponentKind::Body, collider.sensor),
            ComponentData::CylinderCollider(collider) => (ComponentKind::Body, collider.sensor),
            ComponentData::MeshCollider(_) => (ComponentKind::Body, false),
            ComponentData::BoxCollider2d(collider) => (ComponentKind::Body2d, collider.sensor),
            ComponentData::BallCollider2d(collider) => (ComponentKind::Body2d, collider.sensor),
            _ => return None,
        };
        (body == self.body).then_some(sensor)
    }

    /// Whether the component is part of it.
    fn has(self, data: &ComponentData) -> bool {
        let kind = data.kind();
        kind == self.body
            || kind == self.walker
            || self.sensor(data).is_some()
            || (kind == ComponentKind::Hinge2d && self.body == ComponentKind::Body2d)
    }
}

/// What an entity and those above it are to physics, as indices.
#[derive(Clone, Copy, Default)]
struct Chain {
    /// The nearest with a body: the one its colliders belong to.
    body: Option<usize>,
    /// The nearest dynamic body.
    dynamic: Option<usize>,
    /// The nearest that moves by itself: a moving body or a walker.
    mover: Option<usize>,
    /// The nearest that takes part in it.
    member: Option<usize>,
}

/// Visits every entity once, from the top down. What a cycle gives does not
/// matter: it is already refused.
fn descend<T: Copy + Default>(
    parents: &[Option<usize>],
    mut below: impl FnMut(T, usize) -> T,
) -> Vec<T> {
    let mut found = vec![T::default(); parents.len()];
    let mut reached = vec![false; parents.len()];
    for start in 0..parents.len() {
        let mut path = Vec::new();
        let mut next = Some(start);
        while let Some(index) = next.filter(|&index| !reached[index]) {
            reached[index] = true;
            path.push(index);
            next = parents[index];
        }
        let mut value = next.map(|index| found[index]).unwrap_or_default();
        for index in path.into_iter().rev() {
            value = below(value, index);
            found[index] = value;
        }
    }
    found
}

fn chains(entities: &[EntityRecord], parents: &[Option<usize>], side: Side) -> Vec<Chain> {
    descend(parents, |mut chain: Chain, index| {
        let entity = &entities[index];
        if let Some(body) = side.body(entity) {
            chain.body = Some(index);
            if body == Body::Dynamic {
                chain.dynamic = Some(index);
            }
            if body != Body::Fixed {
                chain.mover = Some(index);
            }
        }
        if entity.component(side.walker).is_some() {
            chain.mover = Some(index);
        }
        if entity.components.iter().any(|data| side.has(data)) {
            chain.member = Some(index);
        }
        chain
    })
}

/// The rules of bodies, colliders and walkers, which depend on the hierarchy.
fn physics(entities: &[EntityRecord], parents: &[Option<usize>], issues: &mut Vec<Issue>) {
    let [solid, flat] = [SOLID, FLAT].map(|side| chains(entities, parents, side));
    one_physics(entities, parents, SOLID, &solid, issues);
    one_physics(entities, parents, FLAT, &flat, issues);
    // The nearest that is turned out of the plane.
    let turned = descend(parents, |above: Option<usize>, index| {
        let turned = rotation(&entities[index]).is_some_and(|[x, y, _]| turns(x) || turns(y));
        if turned { Some(index) } else { above }
    });
    for (index, entity) in entities.iter().enumerate() {
        let member = |side: Side| entity.components.iter().position(|data| side.has(data));
        let (in_solid, in_flat) = (member(SOLID), member(FLAT));
        let mixed = in_solid.filter(|_| flat[index].member.is_some());
        let mixed = mixed.or(in_flat.filter(|_| solid[index].member.is_some()));
        if let Some(position) = mixed {
            issues.push(Issue {
                entity: index,
                place: Place::Component(position),
                problem: Problem::Mixed2d3d,
            });
        }
        // A walker of its own has a stricter rule.
        let walks = entity.component(FLAT.walker).is_some();
        if let Some(position) = in_flat
            && let Some(by) = turned[index]
            && !(walks && by == index)
        {
            let own = by == index;
            issues.push(Issue {
                entity: index,
                place: if own {
                    Place::Field(ComponentKind::Transform, "rotation")
                } else {
                    Place::Component(position)
                },
                problem: Problem::TurnedOutOf2d {
                    kind: entity.components[position].kind(),
                    above: (!own).then(|| entities[by].id.clone()),
                },
            });
        }
    }
}

/// The rules of what moves and holds the bodies of characters.
fn bodies(entities: &[EntityRecord], parents: &[Option<usize>], issues: &mut Vec<Issue>) {
    let moved = |entity: &EntityRecord| {
        let kinds = [
            ComponentKind::Locomotion,
            ComponentKind::Attach,
            ComponentKind::PlayerView,
            ComponentKind::Gestures,
        ];
        kinds.iter().any(|&kind| entity.component(kind).is_some())
    };
    if !entities.iter().any(moved) {
        return;
    }
    let has = |index: usize, kind| entities[index].component(kind).is_some();
    let walks = descend(parents, |above: bool, index| {
        above || has(index, ComponentKind::Walker)
    });
    for (index, entity) in entities.iter().enumerate() {
        for (position, data) in entity.components.iter().enumerate() {
            let mut issue = |problem| {
                issues.push(Issue {
                    entity: index,
                    place: Place::Component(position),
                    problem,
                });
            };
            match data {
                ComponentData::Locomotion(_) => {
                    if !has(index, ComponentKind::Model) {
                        issue(Problem::LocomotionWithoutModel);
                    }
                    if !walks[index] {
                        issue(Problem::LocomotionWithoutWalker);
                    }
                    if has(index, ComponentKind::Animation) {
                        issue(Problem::LocomotionWithAnimation);
                    }
                }
                ComponentData::Gestures(_) => {
                    if !has(index, ComponentKind::Locomotion) {
                        issue(Problem::GesturesWithoutLocomotion);
                    }
                }
                ComponentData::PlayerView(_) => {
                    if !has(index, ComponentKind::Camera) {
                        issue(Problem::PlayerViewWithoutCamera);
                    }
                    let walks = |above| has(above, ComponentKind::Walker);
                    if !parents[index].is_some_and(walks) {
                        issue(Problem::PlayerViewWithoutWalker);
                    }
                    if has(index, ComponentKind::Attach) {
                        issue(Problem::PlayerViewWithAttach);
                    }
                }
                ComponentData::Attach(_) => {
                    let held = parents[index].is_some_and(|above| has(above, ComponentKind::Model));
                    if !held {
                        issue(Problem::AttachWithoutModel);
                    }
                }
                _ => {}
            }
        }
    }
}

fn rotation(entity: &EntityRecord) -> Option<[f32; 3]> {
    match entity.component(ComponentKind::Transform)? {
        ComponentData::Transform(transform) => Some(transform.rotation),
        _ => None,
    }
}

/// Values that are not finite are reported by themselves.
fn turns(angle: f32) -> bool {
    angle.is_finite() && angle != 0.0
}

fn one_physics(
    entities: &[EntityRecord],
    parents: &[Option<usize>],
    side: Side,
    chains: &[Chain],
    issues: &mut Vec<Issue>,
) {
    let kind = side.body;
    let mut has_collider = vec![false; entities.len()];
    // With a collider that is not a sensor.
    let mut is_solid = vec![false; entities.len()];
    for (entity, chain) in entities.iter().zip(chains) {
        let Some(body) = chain.body else {
            continue;
        };
        for sensor in entity
            .components
            .iter()
            .filter_map(|data| side.sensor(data))
        {
            has_collider[body] = true;
            is_solid[body] |= !sensor;
        }
    }

    for (index, entity) in entities.iter().enumerate() {
        let mut issue = |place, problem| {
            issues.push(Issue {
                entity: index,
                place,
                problem,
            });
        };
        for (position, data) in entity.components.iter().enumerate() {
            let place = Place::Component(position);
            if data.kind() == side.body
                && let Some(body) = side.body(entity)
            {
                let above = parents[index].and_then(|parent| chains[parent].mover);
                if body == Body::Dynamic
                    && let Some(mover) = above
                {
                    let mover = entities[mover].id.clone();
                    issue(place, Problem::TwoMovers { body: kind, mover });
                }
                if body != Body::Fixed && !has_collider[index] {
                    issue(place, Problem::BodyWithoutCollider { body: kind });
                } else if body == Body::Dynamic && !is_solid[index] {
                    issue(place, Problem::OnlySensors { body: kind });
                }
            }
            if data.kind() == side.walker {
                let walker = side.walker;
                let (height, radius) = match data {
                    ComponentData::Walker(walker) => (walker.height, walker.radius),
                    ComponentData::Walker2d(walker) => (walker.height, walker.radius),
                    _ => continue,
                };
                // It is a capsule: a ball at each end.
                if height < 2.0 * radius {
                    let problem = Problem::ShortWalker {
                        walker,
                        height,
                        radius,
                    };
                    issue(Place::Field(walker, "height"), problem);
                }
                if entity.component(side.body).is_some() {
                    issue(place, Problem::WalkerWithBody { walker, body: kind });
                }
                let place = Place::Field(ComponentKind::Transform, "rotation");
                match (walker, rotation(entity)) {
                    (ComponentKind::Walker, Some([pitch, _, roll]))
                        if turns(pitch) || turns(roll) =>
                    {
                        issue(place, Problem::TiltedWalker);
                    }
                    (ComponentKind::Walker2d, Some(rotation))
                        if rotation.into_iter().any(turns) =>
                    {
                        issue(place, Problem::TiltedWalker2d);
                    }
                    _ => {}
                }
            }
            if matches!(data, ComponentData::MeshCollider(_)) && side.body == ComponentKind::Body {
                if entity.component(ComponentKind::Model).is_none() {
                    issue(place, Problem::MeshColliderWithoutModel);
                }
                if let Some(body) = chains[index].dynamic {
                    let body = entities[body].id.clone();
                    issue(place, Problem::MovingMeshCollider { body });
                }
            }
            if matches!(data, ComponentData::Hinge2d(_))
                && side.body == ComponentKind::Body2d
                && side.body(entity) != Some(Body::Dynamic)
            {
                issue(place, Problem::HingeWithoutBody);
            }
        }
    }
}

/// What a scene with a `Camera2d` has and would never be seen or felt.
fn flat_scene(entities: &[EntityRecord], camera: &str, issues: &mut Vec<Issue>) {
    for (index, entity) in entities.iter().enumerate() {
        for (position, data) in entity.components.iter().enumerate() {
            let kind = data.kind();
            let works = match kind {
                ComponentKind::Transform
                | ComponentKind::Camera2d
                | ComponentKind::Sprite
                | ComponentKind::SpriteAnimation
                | ComponentKind::Body2d
                | ComponentKind::BoxCollider2d
                | ComponentKind::BallCollider2d
                | ComponentKind::Hinge2d
                | ComponentKind::Walker2d => true,
                ComponentKind::Camera
                | ComponentKind::Sun
                | ComponentKind::Sky
                | ComponentKind::Fog
                | ComponentKind::PointLight
                | ComponentKind::SpotLight
                | ComponentKind::LightVolume
                | ComponentKind::ReflectionProbe
                | ComponentKind::Shape
                | ComponentKind::Material
                | ComponentKind::Model
                | ComponentKind::Body
                | ComponentKind::BoxCollider
                | ComponentKind::BallCollider
                | ComponentKind::MeshCollider
                | ComponentKind::Walker
                | ComponentKind::Animation
                | ComponentKind::CylinderCollider
                | ComponentKind::Locomotion
                | ComponentKind::Attach
                | ComponentKind::PlayerView
                | ComponentKind::Gestures
                | ComponentKind::Surface => false,
            };
            if !works {
                issues.push(Issue {
                    entity: index,
                    place: Place::Component(position),
                    problem: Problem::FlatScene {
                        kind,
                        camera: camera.to_owned(),
                    },
                });
            }
        }
    }
}

/// The rules of the components that only make sense with another or with a
/// certain place, in one entity.
fn flat_entity(entity: &EntityRecord, mut issue: impl FnMut(Place, Problem)) {
    if entity.component(ComponentKind::Camera2d).is_some()
        && rotation(entity).is_some_and(|rotation| rotation.into_iter().any(turns))
    {
        let place = Place::Field(ComponentKind::Transform, "rotation");
        issue(place, Problem::TurnedCamera2d);
    }
    let sprite = entity.component(ComponentKind::Sprite);
    // Not finite, with a fraction or out of the limits, they are already
    // reported, and counting frames of them would tell of a false problem.
    let frames = |sprite: &Sprite| {
        let grid = |side: f32| is_count(side) && (1.0..=256.0).contains(&side);
        let counted = grid(sprite.columns) && grid(sprite.rows);
        // At most 65536.
        counted.then(|| sprite.columns as u32 * sprite.rows as u32)
    };
    if let Some(ComponentData::Sprite(sprite)) = sprite {
        if !is_image_path(&sprite.image) {
            let path = sprite.image.clone();
            let place = Place::Field(ComponentKind::Sprite, "image");
            issue(place, Problem::BadImagePath { path });
        }
        if let Some(frames) = frames(sprite)
            && is_count(sprite.frame)
            && sprite.frame as u32 >= frames
        {
            let last = sprite.frame as u32;
            let (kind, field) = (ComponentKind::Sprite, "frame");
            let problem = Problem::NoSuchFrame {
                kind,
                field,
                last,
                frames,
            };
            issue(Place::Field(kind, field), problem);
        }
    }
    for (position, data) in entity.components.iter().enumerate() {
        if let ComponentData::SpriteAnimation(animation) = data {
            match sprite {
                Some(ComponentData::Sprite(sprite)) => {
                    let Some(frames) = frames(sprite) else {
                        continue;
                    };
                    if !is_count(animation.first) || !is_count(animation.count) {
                        continue;
                    }
                    let last = (animation.first as u32 + animation.count as u32).max(1) - 1;
                    if last >= frames {
                        let (kind, field) = (ComponentKind::SpriteAnimation, "count");
                        let problem = Problem::NoSuchFrame {
                            kind,
                            field,
                            last,
                            frames,
                        };
                        issue(Place::Field(kind, field), problem);
                    }
                }
                _ => issue(Place::Component(position), Problem::AnimationWithoutSprite),
            }
        }
    }
}

/// What a `Surface` covers, and the form of its paths.
fn surface_paths(entity: &EntityRecord, surface: &Surface, mut issue: impl FnMut(Place, Problem)) {
    let kind = ComponentKind::Surface;
    let has = |kind| entity.component(kind).is_some();
    let (shape, model) = (has(ComponentKind::Shape), has(ComponentKind::Model));
    if !shape && !model {
        issue(Place::Field(kind, "path"), Problem::SurfaceOfNothing);
        return;
    }
    if !model && !surface.parts.is_empty() {
        issue(Place::Field(kind, "parts"), Problem::PartsWithoutModel);
    }
    let paths = std::iter::once(("path", &surface.path));
    let parts = surface.parts.values().map(|path| ("parts", path));
    for (field, path) in paths.chain(parts) {
        // A model has materials of its own.
        let is_missing = path.is_empty() && !model;
        if is_missing || (!path.is_empty() && !is_material_path(path)) {
            let path = path.clone();
            issue(
                Place::Field(kind, field),
                Problem::BadMaterialPath { field, path },
            );
        }
    }
}

/// Small, whole and not negative.
fn is_count(value: f32) -> bool {
    (0.0..=65536.0).contains(&value) && value.fract() == 0.0
}

/// Whether the path has a form that works on every system. The case of the name
/// is compared to the disk by [`check_models`](super::check_models).
fn is_model_path(path: &str) -> bool {
    is_portable(path, &["gltf", "glb"])
}

/// As a path of a model.
fn is_image_path(path: &str) -> bool {
    is_portable(path, &["png"])
}

/// As a path of a model. The case matters, as it is what tells one from a scene.
fn is_material_path(path: &str) -> bool {
    path.ends_with(MATERIAL_EXTENSION) && is_portable(path, &["ron"])
}

fn is_portable(path: &str, extensions: &[&str]) -> bool {
    let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension);
    let is_known = extensions
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known));
    let foreign = |c: char| c == '\\' || c == ':' || c.is_control();
    is_known && !path.starts_with('/') && !path.contains(foreign)
}

/// The highest ancestor of each entity, `usize::MAX` for those in or below a
/// cycle. Visits every entity once.
fn tops(parents: &[Option<usize>]) -> Vec<usize> {
    let mut tops: Vec<Option<usize>> = vec![None; parents.len()];
    for start in 0..parents.len() {
        let mut path = Vec::new();
        let mut index = start;
        let top = loop {
            if let Some(top) = tops[index] {
                break top;
            }
            tops[index] = Some(usize::MAX);
            path.push(index);
            match parents[index] {
                Some(parent) => index = parent,
                None => break index,
            }
        };
        for index in path {
            tops[index] = Some(top);
        }
    }
    tops.into_iter().flatten().collect()
}

fn number_problem(kind: ComponentKind, field: &NamedField, value: FieldValue) -> Option<Problem> {
    let numbers = match value {
        FieldValue::Number(number) => vec![number],
        FieldValue::Vec3(numbers) => numbers.to_vec(),
        FieldValue::Bool(_) | FieldValue::Text(_) | FieldValue::Map(_) => return None,
    };
    let name = field.name();
    numbers.into_iter().find_map(|value| {
        if !value.is_finite() {
            return Some(Problem::NotFinite {
                kind,
                field: name,
                value,
            });
        }
        if is_whole(field) && value.fract() != 0.0 {
            return Some(Problem::NotWhole {
                kind,
                field: name,
                value,
            });
        }
        let limits = field_limits(field).filter(|limits| !limits.contains(&value))?;
        Some(Problem::OutOfRange {
            kind,
            field: name,
            value,
            min: *limits.start(),
            max: *limits.end(),
        })
    })
}

/// Reports each cycle once, on its first entity. Walks up without recursion and
/// visits every entity once.
fn cycles(entities: &[EntityRecord], parents: &[Option<usize>], issues: &mut Vec<Issue>) {
    // The walk that reached each entity.
    let mut visited: Vec<Option<usize>> = vec![None; entities.len()];
    for start in 0..entities.len() {
        let mut path = Vec::new();
        let mut next = Some(start);
        while let Some(index) = next {
            if let Some(walk) = visited[index] {
                if walk == start {
                    report_cycle(entities, &path, index, issues);
                }
                break;
            }
            visited[index] = Some(start);
            path.push(index);
            next = parents[index];
        }
    }
}

/// `path` ends with the walk that returned to `repeated`.
fn report_cycle(
    entities: &[EntityRecord],
    path: &[usize],
    repeated: usize,
    issues: &mut Vec<Issue>,
) {
    let mut cycle: Vec<usize> = path
        .iter()
        .copied()
        .skip_while(|&index| index != repeated)
        .collect();
    let Some((position, &first)) = cycle.iter().enumerate().min_by_key(|&(_, &index)| index) else {
        return;
    };
    cycle.rotate_left(position);
    cycle.push(first);
    let chain = cycle
        .into_iter()
        .map(|index| entities[index].id.clone())
        .collect();
    issues.push(Issue {
        entity: first,
        place: Place::Parent,
        problem: Problem::Cycle { chain },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{
        BallCollider, BoxCollider, Camera, CylinderCollider, Material, MeshCollider, Model,
        SpotLight, Sun, Transform, Walker, schemas,
    };

    fn entity(id: &str, components: Vec<ComponentData>) -> EntityRecord {
        EntityRecord {
            id: id.to_owned(),
            name: id.to_owned(),
            parent: None,
            components,
        }
    }

    fn problems(components: Vec<ComponentData>) -> Vec<Problem> {
        validate(&[entity("a", components)])
            .into_iter()
            .map(|issue| issue.problem)
            .collect()
    }

    fn roughness(value: f32) -> Vec<Problem> {
        problems(vec![ComponentData::Material(Material {
            roughness: value,
            ..Material::default()
        })])
    }

    #[test]
    fn limits_are_inclusive_and_numbers_finite() {
        assert_eq!(roughness(0.0), []);
        assert_eq!(roughness(1.0), []);
        assert!(matches!(
            roughness(1.0001)[..],
            [Problem::OutOfRange { .. }]
        ));
        assert!(matches!(
            roughness(-0.0001)[..],
            [Problem::OutOfRange { .. }]
        ));
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(matches!(roughness(value)[..], [Problem::NotFinite { .. }]));
            // A field without limits.
            let found = problems(vec![ComponentData::Transform(Transform {
                position: [0.0, value, 0.0],
                ..Transform::default()
            })]);
            assert!(
                matches!(found[..], [Problem::NotFinite { .. }]),
                "{found:?}"
            );
        }
    }

    #[test]
    fn schema_bounds_are_the_ones_enforced() {
        let mut checked = 0;
        for schema in schemas() {
            let kind = ComponentKind::ALL
                .iter()
                .copied()
                .find(|kind| kind.name() == schema.name)
                .unwrap();
            for field in &schema.fields {
                let (Some(min), Some(max)) = (field.min, field.max) else {
                    continue;
                };
                for (value, valid) in [
                    (min, true),
                    (max, true),
                    (min.next_down(), false),
                    (max.next_up(), false),
                ] {
                    let value = match field.default {
                        FieldValue::Vec3(_) => format!("({value:?}, {value:?}, {value:?})"),
                        _ => format!("{value:?}"),
                    };
                    let text = format!("{}({}: {value})", schema.name, field.name);
                    let data = crate::scene::ron_options()
                        .from_str::<ComponentData>(&text)
                        .unwrap();
                    assert_eq!(data.kind(), kind);
                    // Rules between values or components, tested on their own:
                    // one angle at its limit may pass the other's default, and
                    // a `MeshCollider` alone has no model.
                    let mut found = problems(vec![data]);
                    found.retain(|problem| {
                        !matches!(
                            problem,
                            Problem::SpotAngles { .. }
                                | Problem::ShortWalker { .. }
                                | Problem::MeshColliderWithoutModel
                                | Problem::NoSuchFrame { .. }
                                | Problem::BadImagePath { .. }
                                | Problem::AnimationWithoutSprite
                                | Problem::HingeWithoutBody
                                | Problem::LocomotionWithoutModel
                                | Problem::LocomotionWithoutWalker
                                | Problem::GesturesWithoutLocomotion
                                | Problem::PlayerViewWithoutCamera
                                | Problem::PlayerViewWithoutWalker
                                | Problem::PlayerViewWithAttach
                        )
                    });
                    assert_eq!(found.is_empty(), valid, "{text}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 20);
    }

    fn data(text: &str) -> ComponentData {
        crate::scene::ron_options().from_str(text).unwrap()
    }

    /// The problems of entities given as id, parent and components.
    fn told(list: &[(&str, &str, &[&str])]) -> Vec<(String, Problem)> {
        let records: Vec<_> = list
            .iter()
            .map(|(id, parent, components)| EntityRecord {
                parent: (!parent.is_empty()).then(|| (*parent).to_owned()),
                ..entity(id, components.iter().map(|text| data(text)).collect())
            })
            .collect();
        validate(&records)
            .into_iter()
            .map(|issue| (records[issue.entity].id.clone(), issue.problem))
            .collect()
    }

    #[test]
    fn counts_are_whole() {
        let sprite =
            |fields: &str| problems(vec![data(&format!("Sprite(image: \"a.png\"{fields})"))]);
        assert_eq!(sprite(", columns: 4, rows: 2, frame: 7"), []);
        let kind = ComponentKind::Sprite;
        let (field, value) = ("columns", 2.5);
        let expected = Problem::NotWhole { kind, field, value };
        assert_eq!(sprite(", columns: 2.5"), [expected]);
        // What may have a fraction still does.
        assert_eq!(sprite(", width: 2.5, layer: 0.5"), []);
    }

    #[test]
    fn a_sprite_stays_within_its_frames() {
        let frames = 8;
        let sprite = "Sprite(image: \"a.png\", columns: 4, rows: 2, frame: 8)";
        let last = 8;
        let beyond = |kind, field| Problem::NoSuchFrame {
            kind,
            field,
            last,
            frames,
        };
        assert_eq!(
            problems(vec![data(sprite)]),
            [beyond(ComponentKind::Sprite, "frame")]
        );
        let animated = |animation: &str| {
            let sprite = data("Sprite(image: \"a.png\", columns: 4, rows: 2)");
            problems(vec![sprite, data(animation)])
        };
        assert_eq!(animated("SpriteAnimation(first: 4, count: 4)"), []);
        let found = animated("SpriteAnimation(first: 4, count: 5)");
        assert_eq!(found, [beyond(ComponentKind::SpriteAnimation, "count")]);
        let alone = problems(vec![data("SpriteAnimation()")]);
        assert_eq!(alone, [Problem::AnimationWithoutSprite]);
    }

    #[test]
    fn a_grid_beyond_the_limits_counts_no_frames() {
        // 2^32 frames would not fit in a `u32`; none would leave every frame out.
        for grid in [65536.0, 0.0, 257.0] {
            let sprite = format!("Sprite(image: \"a.png\", columns: {grid}, rows: {grid})");
            let animation = data("SpriteAnimation(first: 3, count: 2)");
            let found = problems(vec![data(&sprite), animation]);
            assert!(!found.is_empty(), "{grid}");
            let false_alarm = |problem: &Problem| matches!(problem, Problem::NoSuchFrame { .. });
            assert!(!found.iter().any(false_alarm), "{grid}: {found:?}");
        }
    }

    #[test]
    fn image_paths_are_portable() {
        for (path, valid) in [
            ("../images/a b.PNG", true),
            ("a.jpg", false),
            ("/a.png", false),
            ("", false),
        ] {
            let image = path.to_owned();
            let found = problems(vec![ComponentData::Sprite(Sprite {
                image,
                ..Sprite::default()
            })]);
            assert_eq!(found.is_empty(), valid, "{path}: {found:?}");
        }
    }

    #[test]
    fn a_2d_scene_has_nothing_3d_and_a_3d_one_may_have_sprites() {
        let sprite: (&str, &str, &[&str]) = ("ball", "", &["Sprite(image: \"a.png\")"]);
        let lamp: (&str, &str, &[&str]) = ("lamp", "", &["Shape(Sphere)", "Material()"]);
        assert_eq!(told(&[sprite, lamp, ("eye", "", &["Camera()"])]), []);
        let found = told(&[
            sprite,
            lamp,
            ("eye", "", &["Camera2d()"]),
            ("old", "", &["Camera()"]),
        ]);
        let flat = |id: &str, kind| {
            let camera = "eye".to_owned();
            (id.to_owned(), Problem::FlatScene { kind, camera })
        };
        let expected = [
            flat("lamp", ComponentKind::Shape),
            flat("lamp", ComponentKind::Material),
            flat("old", ComponentKind::Camera),
        ];
        assert_eq!(found, expected);
        for (kind, text) in [
            (ComponentKind::Camera2d, "Camera2d()"),
            (ComponentKind::Walker2d, "Walker2d()"),
        ] {
            let first = "a".to_owned();
            let second = ("b".to_owned(), Problem::SecondOfKind { kind, first });
            assert_eq!(told(&[("a", "", &[text]), ("b", "", &[text])]), [second]);
        }
        let turned = told(&[("a", "", &["Transform(rotation: (0, 0, 9))", "Camera2d()"])]);
        assert_eq!(turned, [("a".to_owned(), Problem::TurnedCamera2d)]);
    }

    #[test]
    fn bodies_in_2d_follow_the_rules_of_3d_in_their_own_names() {
        let body = ComponentKind::Body2d;
        let only = |list: &[(&str, &str, &[&str])]| {
            let found = told(list);
            assert_eq!(found.len(), 1, "{found:?}");
            found[0].1.clone()
        };
        let ball = "BallCollider2d()";
        assert_eq!(
            told(&[("a", "", &["Body2d(Dynamic)", ball, "Hinge2d()"])]),
            []
        );
        let empty = only(&[("a", "", &["Body2d(Kinematic)"])]);
        assert_eq!(empty, Problem::BodyWithoutCollider { body });
        assert!(empty.to_string().contains("BoxCollider2d"), "{empty}");
        let sensor = only(&[("a", "", &["Body2d(Dynamic)", "BoxCollider2d(sensor: true)"])]);
        assert_eq!(sensor, Problem::OnlySensors { body });
        let below = only(&[
            ("a", "", &["Walker2d()"]),
            ("b", "a", &["Body2d(Dynamic)", ball]),
        ]);
        let mover = "a".to_owned();
        assert_eq!(below, Problem::TwoMovers { body, mover });
        assert_eq!(
            only(&[("a", "", &["Hinge2d()"])]),
            Problem::HingeWithoutBody
        );
        let hinge = &["Body2d(Kinematic)", ball, "Hinge2d()"];
        assert_eq!(only(&[("a", "", hinge)]), Problem::HingeWithoutBody);
        let tilted = &["Transform(rotation: (0, 0, 9))", "Walker2d()"];
        assert_eq!(only(&[("a", "", tilted)]), Problem::TiltedWalker2d);
        let short = only(&[("a", "", &["Walker2d(height: 0.5)"])]);
        assert!(short.to_string().starts_with("Walker2d.height"), "{short}");
    }

    #[test]
    fn the_two_physics_do_not_mix_nor_leave_the_plane() {
        let mixed = |list: &[(&str, &str, &[&str])]| {
            let found = told(list).into_iter();
            let found = found.filter(|(_, problem)| *problem == Problem::Mixed2d3d);
            found.map(|(id, _)| id).collect::<Vec<_>>()
        };
        assert_eq!(
            mixed(&[("a", "", &["BoxCollider()", "BoxCollider2d()"])]),
            ["a"]
        );
        // Through one that has neither.
        let chain = |top: &'static [&'static str], low: &'static [&'static str]| {
            mixed(&[
                ("a", "", top),
                ("b", "a", &["Transform()"]),
                ("c", "b", low),
            ])
        };
        assert_eq!(chain(&["BoxCollider()"], &["BoxCollider2d()"]), ["c"]);
        assert_eq!(chain(&["Walker2d()"], &["BallCollider()"]), ["c"]);
        assert_eq!(
            chain(&["BoxCollider2d()"], &["BoxCollider2d()"]),
            Vec::<String>::new()
        );

        let kind = ComponentKind::BoxCollider2d;
        let own = told(&[(
            "a",
            "",
            &["Transform(rotation: (0, 9, 45))", "BoxCollider2d()"],
        )]);
        let above = None;
        assert_eq!(
            own,
            [("a".to_owned(), Problem::TurnedOutOf2d { kind, above })]
        );
        let below = told(&[
            ("a", "", &["Transform(rotation: (9, 0, 0))"]),
            (
                "b",
                "a",
                &["Transform(rotation: (0, 0, 45))", "BoxCollider2d()"],
            ),
        ]);
        let above = Some("a".to_owned());
        assert_eq!(
            below,
            [("b".to_owned(), Problem::TurnedOutOf2d { kind, above })]
        );
    }

    #[test]
    fn spot_angles_are_ordered() {
        let spot = |inner_angle, outer_angle| {
            problems(vec![ComponentData::SpotLight(SpotLight {
                inner_angle,
                outer_angle,
                ..SpotLight::default()
            })])
        };
        assert_eq!(spot(0.0, 1.0), []);
        assert_eq!(spot(30.0, 30.0), []);
        let (inner, outer) = (30.5, 30.0);
        assert_eq!(spot(inner, outer), [Problem::SpotAngles { inner, outer }]);
        assert!(matches!(
            spot(f32::INFINITY, 30.0)[..],
            [Problem::NotFinite { .. }]
        ));
    }

    #[test]
    fn scene_rules() {
        let sun = ComponentData::Sun(Sun {
            direction: [0.0; 3],
            ..Sun::default()
        });
        assert_eq!(problems(vec![sun]), [Problem::BadDirection]);

        let rolled = ComponentData::Transform(Transform {
            rotation: [0.0, 0.0, 1.0],
            ..Transform::default()
        });
        let camera = ComponentData::Camera(Camera::default());
        assert_eq!(problems(vec![rolled.clone()]), []);
        assert_eq!(
            problems(vec![rolled, camera.clone()]),
            [Problem::CameraRoll]
        );

        let two = [entity("a", vec![camera.clone()]), entity("b", vec![camera])];
        let found = validate(&two);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].entity, 1);
        assert!(matches!(found[0].problem, Problem::SecondOfKind { .. }));

        for name in ["", "   ", "a\nb"] {
            let mut bad = entity("a", Vec::new());
            bad.name = name.to_owned();
            assert_eq!(validate(&[bad])[0].problem, Problem::InvalidName);
        }
    }

    #[test]
    fn each_element_of_a_vector_is_checked() {
        for element in 0..3 {
            for (value, finite) in [(2.0, true), (f32::NAN, false)] {
                let mut color = [0.5; 3];
                color[element] = value;
                let found = problems(vec![ComponentData::Material(Material {
                    color,
                    ..Material::default()
                })]);
                match found[..] {
                    [Problem::OutOfRange { .. }] => assert!(finite, "{element}"),
                    [Problem::NotFinite { .. }] => assert!(!finite, "{element}"),
                    _ => panic!("element {element}: {found:?}"),
                }
            }
        }
    }

    #[test]
    fn model_paths_are_portable() {
        let model = |path: &str| {
            problems(vec![ComponentData::Model(Model {
                path: path.to_owned(),
            })])
        };
        for path in ["boat.glb", "../assets/Boat 2.GLTF"] {
            assert_eq!(model(path), [], "{path}");
        }
        for path in [
            "",
            "boat",
            "boat.obj",
            "/boat.glb",
            "//server/boat.glb",
            "C:/boat.glb",
            "models\\boat.glb",
            "a\nb.glb",
        ] {
            let path = path.to_owned();
            assert_eq!(model(&path), [Problem::BadModelPath { path }]);
        }
    }

    #[test]
    fn clip_paths_are_portable_and_an_fbx_says_what_to_do() {
        let animation = |file: &str| {
            let file = file.to_owned();
            problems(vec![ComponentData::Animation(crate::scene::Animation {
                file,
                ..Default::default()
            })])
        };
        for file in ["", "walk.clip", "../moves/Walk 2.CLIP"] {
            assert_eq!(animation(file), [], "{file}");
        }
        for file in ["walk", "walk.glb", "C:/walk.clip", "moves\\walk.clip"] {
            let path = file.to_owned();
            assert_eq!(animation(file), [Problem::BadClipPath { path }]);
        }
        let text = animation("walk.fbx")[0].to_string();
        assert!(text.contains("quilha import"), "{text}");
    }

    #[test]
    fn a_locomotion_needs_a_model_a_walker_and_no_animation() {
        let body = |parts: &[&str]| {
            let found = told(&[("hero", "", &["Walker()"]), ("body", "hero", parts)]);
            found.into_iter().map(|(_, problem)| problem).collect()
        };
        let model = "Model(path: \"a.glb\")";
        let found: Vec<Problem> = body(&[model, "Locomotion(walk: \"moves/walk.clip\")"]);
        assert_eq!(found, []);
        // Both in one entity.
        assert_eq!(
            told(&[("hero", "", &["Walker()", model, "Locomotion()"])]),
            []
        );
        let found: Vec<Problem> = body(&["Locomotion()"]);
        assert_eq!(found, [Problem::LocomotionWithoutModel]);
        let found: Vec<Problem> = body(&[model, "Animation()", "Locomotion()"]);
        assert_eq!(found, [Problem::LocomotionWithAnimation]);
        let alone = told(&[("hero", "", &[model, "Locomotion()"])]);
        assert_eq!(alone[0].1, Problem::LocomotionWithoutWalker);
        // A name of a clip may be anything, but a file has rules.
        let found: Vec<Problem> = body(&[model, "Locomotion(idle: \"Idle C:/\")"]);
        assert_eq!(found, []);
        let found: Vec<Problem> = body(&[model, "Locomotion(run: \"C:/run.clip\")"]);
        let path = "C:/run.clip".to_owned();
        let kind = ComponentKind::Locomotion;
        let field = "run";
        assert_eq!(found, [Problem::BadMove { kind, field, path }]);
        let found: Vec<Problem> = body(&[model, "Locomotion()", "Gestures(guard: \"/a.clip\")"]);
        let (kind, field, path) = (ComponentKind::Gestures, "guard", "/a.clip".to_owned());
        assert_eq!(found, [Problem::BadMove { kind, field, path }]);
        let found: Vec<Problem> = body(&[model, "Gestures()"]);
        assert_eq!(found, [Problem::GesturesWithoutLocomotion]);
    }

    #[test]
    fn the_view_of_a_player_is_of_a_camera_below_a_walker() {
        let scene = |parent: &str, parts: &[&str]| {
            let found = told(&[
                ("hero", "", &["Walker()"]),
                ("neck", "hero", &[]),
                ("eye", parent, parts),
            ]);
            found.into_iter().map(|(_, problem)| problem).collect()
        };
        let found: Vec<Problem> = scene("hero", &["Camera()", "PlayerView()"]);
        assert_eq!(found, []);
        // What is between the two could turn it or be moved by a bone.
        let found: Vec<Problem> = scene("neck", &["Camera()", "PlayerView()"]);
        assert_eq!(found, [Problem::PlayerViewWithoutWalker]);
        let found: Vec<Problem> = scene("hero", &["Camera()", "PlayerView()", "Attach()"]);
        assert!(found.contains(&Problem::PlayerViewWithAttach));
        let found: Vec<Problem> = scene("hero", &["PlayerView()"]);
        assert_eq!(found, [Problem::PlayerViewWithoutCamera]);
        // Not even in the entity of the walker, whose place is at the feet.
        let found: Vec<Problem> = scene("", &["Camera()", "Walker2d()", "PlayerView()"]);
        assert!(found.contains(&Problem::PlayerViewWithoutWalker));
    }

    #[test]
    fn only_what_is_right_below_a_model_is_held_by_its_bones() {
        let model = "Model(path: \"a.glb\")";
        let scene = |parent: &str| {
            told(&[
                ("body", "", &[model]),
                ("hand", "body", &[]),
                ("sword", parent, &["Attach()", "Shape(Cube)"]),
            ])
        };
        assert_eq!(scene("body"), []);
        for parent in ["", "hand"] {
            let expected = ("sword".to_owned(), Problem::AttachWithoutModel);
            assert_eq!(scene(parent), [expected]);
        }
    }

    #[test]
    fn two_suns_are_refused() {
        let sun = || vec![ComponentData::Sun(Sun::default())];
        let found = validate(&[entity("a", sun()), entity("b", sun())]);
        assert_eq!(found.len(), 1);
        let kind = ComponentKind::Sun;
        let first = "a".to_owned();
        assert_eq!(found[0].problem, Problem::SecondOfKind { kind, first });
    }

    #[test]
    fn a_scene_has_one_fog_one_light_volume_and_eight_probes() {
        for kind in [ComponentKind::Fog, ComponentKind::LightVolume] {
            let one = || vec![kind.default_data()];
            let found = validate(&[entity("a", one()), entity("b", one())]);
            assert_eq!(found.len(), 1, "{kind}");
            let first = "a".to_owned();
            assert_eq!(found[0].problem, Problem::SecondOfKind { kind, first });
        }

        let kind = ComponentKind::ReflectionProbe;
        let probes = |count| {
            let list: Vec<_> = (0..count)
                .map(|i| entity(&format!("probe-{i}"), vec![kind.default_data()]))
                .collect();
            validate(&list)
        };
        assert!(probes(8).is_empty());
        let found = probes(10);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].entity, 8);
        assert_eq!(found[0].problem, Problem::TooMany { kind, max: 8 });
    }

    #[test]
    fn a_camera_pitches_only_to_the_vertical() {
        let camera = |pitch: f32| {
            problems(vec![
                ComponentData::Transform(Transform {
                    rotation: [pitch, 0.0, 0.0],
                    ..Transform::default()
                }),
                ComponentData::Camera(Camera::default()),
            ])
        };
        assert_eq!(camera(90.0), []);
        assert_eq!(camera(-90.0), []);
        for pitch in [90.001, -90.001, 270.0] {
            assert_eq!(camera(pitch), [Problem::CameraPitch { pitch }]);
        }
        assert!(matches!(camera(f32::NAN)[..], [Problem::NotFinite { .. }]));
    }

    #[test]
    fn a_sun_direction_must_be_normalizable() {
        let sun = |direction| {
            problems(vec![ComponentData::Sun(Sun {
                direction,
                ..Sun::default()
            })])
        };
        assert_eq!(sun([0.0, -1e10, 0.0]), []);
        for value in [0.0, 1e30, 1e-45] {
            assert_eq!(sun([0.0, value, 0.0]), [Problem::BadDirection], "{value}");
        }
    }

    #[test]
    fn a_suggested_parent_cannot_make_a_cycle() {
        let child = |id: &str, parent: &str| EntityRecord {
            parent: Some(parent.to_owned()),
            ..entity(id, Vec::new())
        };
        let suggestion = |list: &[EntityRecord]| match &validate(list)[0].problem {
            Problem::MissingParent { suggestion, .. } => suggestion.clone(),
            other => panic!("{other:?}"),
        };
        // Itself, its child and its grandchild are all one edit away.
        let mut list = vec![
            child("lamp-2", "lamp-"),
            child("lamp-3", "lamp-2"),
            child("lamp-4", "lamp-3"),
        ];
        assert_eq!(suggestion(&list), None);
        list.push(entity("lamp-9", Vec::new()));
        assert_eq!(suggestion(&list).as_deref(), Some("lamp-9"));
    }

    #[test]
    fn a_cycle_is_reported_once_even_with_a_tail() {
        let mut list = [
            entity("tail", Vec::new()),
            entity("a", Vec::new()),
            entity("b", Vec::new()),
        ];
        list[0].parent = Some("b".to_owned());
        list[1].parent = Some("b".to_owned());
        list[2].parent = Some("a".to_owned());
        let found = validate(&list);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].entity, 1);
        let chain = ["a", "b", "a"].map(str::to_owned).to_vec();
        assert_eq!(found[0].problem, Problem::Cycle { chain });
    }

    fn child(id: &str, parent: &str, components: Vec<ComponentData>) -> EntityRecord {
        EntityRecord {
            parent: Some(parent.to_owned()),
            ..entity(id, components)
        }
    }

    /// The problems of a list, with the id of the entity of each.
    fn found(list: &[EntityRecord]) -> Vec<(&str, Problem)> {
        validate(list)
            .into_iter()
            .map(|issue| (list[issue.entity].id.as_str(), issue.problem))
            .collect()
    }

    fn body(body: Body) -> ComponentData {
        ComponentData::Body(body)
    }

    fn cube() -> ComponentData {
        ComponentData::BoxCollider(BoxCollider::default())
    }

    fn walker() -> ComponentData {
        ComponentData::Walker(Walker::default())
    }

    fn mesh() -> ComponentData {
        ComponentData::MeshCollider(MeshCollider::default())
    }

    fn model() -> ComponentData {
        ComponentData::Model(Model {
            path: "a.glb".to_owned(),
        })
    }

    #[test]
    fn a_mesh_collider_needs_the_model_of_its_entity() {
        let missing = Problem::MeshColliderWithoutModel;
        assert_eq!(problems(vec![mesh()]), std::slice::from_ref(&missing));
        assert_eq!(problems(vec![model(), mesh()]), []);
        // The model of the parent is not enough.
        let list = [entity("a", vec![model()]), child("b", "a", vec![mesh()])];
        assert_eq!(found(&list), [("b", missing)]);
    }

    #[test]
    fn a_mesh_collider_is_not_dynamic() {
        let refused = |body: &str| Problem::MovingMeshCollider {
            body: body.to_owned(),
        };
        let own = vec![model(), body(Body::Dynamic), mesh()];
        assert_eq!(problems(own), [refused("a")]);
        for kind in [Body::Fixed, Body::Kinematic] {
            assert_eq!(problems(vec![model(), body(kind), mesh()]), []);
        }
        // Far below, and written before the body.
        let list = [
            child("c", "b", vec![model(), mesh()]),
            child("b", "a", Vec::new()),
            entity("a", vec![body(Body::Dynamic), cube()]),
        ];
        assert_eq!(found(&list), [("c", refused("a"))]);
    }

    #[test]
    fn a_dynamic_body_has_nothing_that_moves_above_it() {
        let list = |above: ComponentData| {
            [
                entity("a", vec![above, cube()]),
                child("b", "a", Vec::new()),
                child("c", "b", vec![body(Body::Dynamic), cube()]),
            ]
        };
        let mover = || Problem::TwoMovers {
            body: ComponentKind::Body,
            mover: "a".to_owned(),
        };
        for above in [body(Body::Dynamic), body(Body::Kinematic), walker()] {
            assert_eq!(found(&list(above)), [("c", mover())]);
        }
        assert_eq!(found(&list(body(Body::Fixed))), []);
        // Only a dynamic one is refused below another.
        let kinematic = [
            entity("a", vec![walker()]),
            child("b", "a", vec![body(Body::Kinematic), cube()]),
        ];
        assert_eq!(found(&kinematic), []);
    }

    #[test]
    fn a_moving_body_needs_a_collider_of_its_own() {
        for kind in [Body::Dynamic, Body::Kinematic] {
            let alone = problems(vec![body(kind)]);
            assert_eq!(
                alone,
                [Problem::BodyWithoutCollider {
                    body: ComponentKind::Body
                }],
                "{kind:?}"
            );
            let ball = ComponentData::BallCollider(BallCollider::default());
            assert_eq!(problems(vec![body(kind), ball]), []);
            let can = ComponentData::CylinderCollider(CylinderCollider::default());
            assert_eq!(problems(vec![body(kind), can]), []);
            let below = [
                entity("a", vec![body(kind)]),
                child("b", "a", Vec::new()),
                child("c", "b", vec![cube()]),
            ];
            assert_eq!(found(&below), []);
        }
        assert_eq!(problems(vec![body(Body::Fixed)]), []);
        // The collider under another body belongs to that one.
        let taken = [
            entity("a", vec![body(Body::Kinematic)]),
            child("b", "a", vec![body(Body::Fixed), cube()]),
        ];
        assert_eq!(
            found(&taken),
            [(
                "a",
                Problem::BodyWithoutCollider {
                    body: ComponentKind::Body
                }
            )]
        );
    }

    #[test]
    fn a_dynamic_body_needs_something_solid() {
        let sensor = || {
            ComponentData::BallCollider(BallCollider {
                sensor: true,
                ..Default::default()
            })
        };
        let dynamic = || body(Body::Dynamic);
        assert_eq!(
            problems(vec![dynamic(), sensor()]),
            [Problem::OnlySensors {
                body: ComponentKind::Body
            }]
        );
        assert_eq!(problems(vec![dynamic(), sensor(), cube()]), []);
        // It does not fall, so it can only notice.
        assert_eq!(problems(vec![body(Body::Kinematic), sensor()]), []);
        let below = [
            entity("a", vec![dynamic(), sensor()]),
            child("b", "a", vec![cube()]),
        ];
        assert_eq!(found(&below), []);
    }

    #[test]
    fn a_walker_stands_alone_and_upright() {
        for kind in [Body::Fixed, Body::Dynamic, Body::Kinematic] {
            let found = problems(vec![body(kind), cube(), walker()]);
            let expected = Problem::WalkerWithBody {
                walker: ComponentKind::Walker,
                body: ComponentKind::Body,
            };
            assert_eq!(found, [expected], "{kind:?}");
        }
        let turned = |rotation| {
            problems(vec![
                ComponentData::Transform(Transform {
                    rotation,
                    ..Transform::default()
                }),
                walker(),
            ])
        };
        assert_eq!(turned([0.0, 35.0, 0.0]), []);
        assert_eq!(turned([1.0, 0.0, 0.0]), [Problem::TiltedWalker]);
        assert_eq!(turned([0.0, 0.0, -1.0]), [Problem::TiltedWalker]);

        let two = [entity("a", vec![walker()]), entity("b", vec![walker()])];
        let second = Problem::SecondOfKind {
            kind: ComponentKind::Walker,
            first: "a".to_owned(),
        };
        assert_eq!(found(&two), [("b", second)]);
    }

    #[test]
    fn a_walker_is_at_least_as_tall_as_it_is_wide() {
        let sized = |height, radius| {
            problems(vec![ComponentData::Walker(Walker {
                height,
                radius,
                ..Walker::default()
            })])
        };
        assert_eq!(sized(0.6, 0.3), []);
        let (height, radius) = (0.5, 0.3);
        let walker = ComponentKind::Walker;
        let short = Problem::ShortWalker {
            walker,
            height,
            radius,
        };
        assert!(short.to_string().contains("at least 0.6"), "{short}");
        assert_eq!(sized(height, radius), [short]);
    }

    #[test]
    fn a_cycle_of_bodies_is_only_reported_as_a_cycle() {
        let list = [child("a", "b", vec![cube()]), child("b", "a", vec![cube()])];
        assert!(matches!(found(&list)[..], [("a", Problem::Cycle { .. })]));
    }

    #[test]
    fn a_surface_needs_something_to_cover() {
        let surface = |path: &str, parts: &[(&str, &str)]| {
            let parts = parts
                .iter()
                .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()));
            ComponentData::Surface(Surface {
                path: path.to_owned(),
                parts: parts.collect(),
            })
        };
        let shape = || ComponentKind::Shape.default_data();
        let model = || {
            ComponentData::Model(Model {
                path: "a.glb".to_owned(),
            })
        };
        let bark = "../m/bark.material.ron";
        for good in [
            vec![shape(), surface(bark, &[])],
            vec![model(), surface("", &[])],
            vec![model(), surface(bark, &[("Sail", bark), ("Hull", "")])],
        ] {
            assert_eq!(problems(good), []);
        }
        assert_eq!(
            problems(vec![surface(bark, &[])]),
            [Problem::SurfaceOfNothing]
        );
        let parts = problems(vec![shape(), surface(bark, &[("Sail", bark)])]);
        assert_eq!(parts, [Problem::PartsWithoutModel]);
        for path in [
            "",
            "bark.ron",
            "/a.material.ron",
            "a\\b.material.ron",
            "a.MATERIAL.RON",
        ] {
            let found = problems(vec![shape(), surface(path, &[])]);
            let path = path.to_owned();
            assert_eq!(
                found,
                [Problem::BadMaterialPath {
                    field: "path",
                    path
                }]
            );
        }
        let found = problems(vec![model(), surface("", &[("Sail", "a.png")])]);
        let path = "a.png".to_owned();
        assert_eq!(
            found,
            [Problem::BadMaterialPath {
                field: "parts",
                path
            }]
        );
        let long = "x".repeat(1025);
        let found = problems(vec![model(), surface("", &[(&long, bark)])]);
        assert!(matches!(
            found[..],
            [Problem::LongField { field: "parts", .. }]
        ));
    }
}
