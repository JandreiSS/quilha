//! The rules every scene obeys, whether it comes from a file or from commands.
//! Knows nothing about text: `format.rs` turns a [`Place`] into a line.

use std::collections::{BTreeMap, HashMap};

use bevy_reflect::NamedField;

use super::error::did_you_mean;
use super::schema::{field_limits, field_values};
use super::{ComponentData, ComponentKind, EntityRecord, FieldValue, Problem, is_valid_id};

/// The part of an entity a problem is about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Place {
    Id,
    Name,
    Parent,
    Component(ComponentKind),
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
                issue(Place::Component(kind), Problem::DuplicateComponent { kind });
                continue;
            }
            if matches!(
                kind,
                ComponentKind::Camera | ComponentKind::Sun | ComponentKind::Sky
            ) {
                if let Some(&first) = singletons.get(&kind) {
                    let first = first.to_owned();
                    issue(
                        Place::Component(kind),
                        Problem::SecondOfKind { kind, first },
                    );
                } else {
                    singletons.insert(kind, id);
                }
            }
            for (field, value) in field_values(data) {
                if let Some(problem) = number_problem(kind, field, value) {
                    issue(Place::Field(kind, field.name()), problem);
                }
            }
            if let ComponentData::Sun(sun) = data
                && sun.direction == [0.0; 3]
            {
                issue(Place::Field(kind, "direction"), Problem::ZeroDirection);
            }
        }

        if entity.component(ComponentKind::Camera).is_some()
            && let Some(ComponentData::Transform(transform)) =
                entity.component(ComponentKind::Transform)
            && transform.rotation[2].is_finite()
            && transform.rotation[2] != 0.0
        {
            let place = Place::Field(ComponentKind::Transform, "rotation");
            issue(place, Problem::CameraRoll);
        }
    }

    for (index, entity) in entities.iter().enumerate() {
        if let Some(parent) = &entity.parent
            && !ids.contains_key(parent.as_str())
        {
            let known = entities.iter().map(|other| other.id.as_str());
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

fn number_problem(kind: ComponentKind, field: &NamedField, value: FieldValue) -> Option<Problem> {
    let numbers = match value {
        FieldValue::Number(number) => vec![number],
        FieldValue::Vec3(numbers) => numbers.to_vec(),
        FieldValue::Bool(_) => return None,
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
    use crate::scene::{Camera, Material, Sun, Transform, schemas};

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
                    assert_eq!(problems(vec![data]).is_empty(), valid, "{text}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 20);
    }

    #[test]
    fn scene_rules() {
        let sun = ComponentData::Sun(Sun {
            direction: [0.0; 3],
            ..Sun::default()
        });
        assert_eq!(problems(vec![sun]), [Problem::ZeroDirection]);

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
