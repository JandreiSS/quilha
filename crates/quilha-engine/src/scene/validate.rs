//! The rules every scene obeys, whether it comes from a file or from commands.
//! Knows nothing about text: `format.rs` turns a [`Place`] into a line.

use std::collections::{BTreeMap, HashMap};

use bevy_reflect::NamedField;
use glam::Vec3;
use quilha_render::BakedLight;

use super::error::did_you_mean;
use super::schema::{field_limits, field_values};
use super::{ComponentData, ComponentKind, EntityRecord, FieldValue, Problem, is_valid_id};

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
    let mut issues = Vec::new();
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
        if !is_valid_id(id) {
            issue(Place::Id, Problem::InvalidId { id: id.to_owned() });
        }
        if *ids.entry(id).or_insert(index) != index {
            let problem = Problem::DuplicateId {
                id: id.to_owned(),
                first_line: None,
            };
            issue(Place::Id, problem);
        }
        if entity.name.trim().is_empty() || entity.name.chars().any(char::is_control) {
            issue(Place::Name, Problem::InvalidName);
        }

        for (position, data) in entity.components.iter().enumerate() {
            let kind = data.kind();
            if entity.components[..position]
                .iter()
                .any(|c| c.kind() == kind)
            {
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

        if entity.component(ComponentKind::Camera).is_some()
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

    let tops = tops(entities, &ids);
    for (index, entity) in entities.iter().enumerate() {
        if let Some(parent) = &entity.parent
            && !ids.contains_key(parent.as_str())
        {
            // Itself and what is below it would make a cycle.
            let known = entities
                .iter()
                .zip(&tops)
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
    cycles(entities, &ids, &mut issues);

    issues.sort_by_key(|issue| issue.entity);
    issues
}

/// Whether the path has a form that works on every system. The case of the name
/// is compared to the disk by [`check_models`](super::check_models).
fn is_model_path(path: &str) -> bool {
    let extension = path.rsplit_once('.').map_or("", |(_, extension)| extension);
    let is_model = ["gltf", "glb"]
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known));
    let foreign = |c: char| c == '\\' || c == ':' || c.is_control();
    is_model && !path.starts_with('/') && !path.contains(foreign)
}

/// The highest ancestor of each entity, `usize::MAX` for those in or below a
/// cycle. Visits every entity once.
fn tops(entities: &[EntityRecord], ids: &HashMap<&str, usize>) -> Vec<usize> {
    let mut tops: Vec<Option<usize>> = vec![None; entities.len()];
    for start in 0..entities.len() {
        let mut path = Vec::new();
        let mut index = start;
        let top = loop {
            if let Some(top) = tops[index] {
                break top;
            }
            tops[index] = Some(usize::MAX);
            path.push(index);
            let parent = entities[index].parent.as_deref();
            match parent.and_then(|parent| ids.get(parent)) {
                Some(&parent) => index = parent,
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
        FieldValue::Bool(_) | FieldValue::Text(_) => return None,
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
fn cycles(entities: &[EntityRecord], ids: &HashMap<&str, usize>, issues: &mut Vec<Issue>) {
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
            next = entities[index]
                .parent
                .as_deref()
                .and_then(|parent| ids.get(parent).copied());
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
    use crate::scene::{Camera, Material, Model, SpotLight, Sun, Transform, schemas};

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
                    // One angle at its limit may pass the other's default,
                    // which `spot_angles_are_ordered` covers.
                    let mut found = problems(vec![data]);
                    found.retain(|problem| !matches!(problem, Problem::SpotAngles { .. }));
                    assert_eq!(found.is_empty(), valid, "{text}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 20);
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
}
