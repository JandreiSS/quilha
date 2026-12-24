//! What components exist, read from their reflection data.

use std::ops::RangeInclusive;

use bevy_reflect::{NamedField, PartialReflect, ReflectRef, TypeInfo};
use serde::Serialize;

use super::{ComponentData, ComponentKind};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ComponentSchema {
    pub name: &'static str,
    pub description: String,
    /// Empty for components that are a choice among `variants`.
    pub fields: Vec<FieldSchema>,
    pub variants: Vec<VariantSchema>,
    /// The default variant.
    pub default: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct FieldSchema {
    pub name: &'static str,
    /// `number`, `boolean`, `vec3` or `string`.
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub description: String,
    /// Inclusive, for each element of a `vec3`.
    pub min: Option<f32>,
    pub max: Option<f32>,
    pub default: FieldValue,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct VariantSchema {
    pub name: &'static str,
    pub description: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum FieldValue {
    Number(f32),
    Bool(bool),
    Vec3([f32; 3]),
    Text(String),
}

impl FieldValue {
    fn read(value: &dyn PartialReflect) -> Option<Self> {
        if let Some(&number) = value.try_downcast_ref::<f32>() {
            Some(Self::Number(number))
        } else if let Some(&flag) = value.try_downcast_ref::<bool>() {
            Some(Self::Bool(flag))
        } else if let Some(text) = value.try_downcast_ref::<String>() {
            Some(Self::Text(text.clone()))
        } else {
            value
                .try_downcast_ref::<[f32; 3]>()
                .copied()
                .map(Self::Vec3)
        }
    }

    fn type_name(&self) -> &'static str {
        match self {
            Self::Number(_) => "number",
            Self::Bool(_) => "boolean",
            Self::Vec3(_) => "vec3",
            Self::Text(_) => "string",
        }
    }
}

/// The limits declared on a field, the only place they are written.
pub(crate) fn field_limits(field: &NamedField) -> Option<&RangeInclusive<f32>> {
    field.get_attribute::<RangeInclusive<f32>>()
}

/// Every field of a component with its current value, in declaration order.
/// Empty for enum components.
pub(crate) fn field_values(data: &ComponentData) -> Vec<(&'static NamedField, FieldValue)> {
    let (TypeInfo::Struct(info), ReflectRef::Struct(values)) =
        (data.kind().type_info(), data.as_reflect().reflect_ref())
    else {
        return Vec::new();
    };
    info.iter()
        .filter_map(|field| {
            let value = values.field(field.name()).and_then(FieldValue::read)?;
            Some((field, value))
        })
        .collect()
}

/// The schema of every component, in save order.
pub fn schemas() -> Vec<ComponentSchema> {
    ComponentKind::ALL
        .iter()
        .map(|&kind| schema(kind))
        .collect()
}

fn schema(kind: ComponentKind) -> ComponentSchema {
    let data = kind.default_data();
    let fields = field_values(&data)
        .into_iter()
        .map(|(field, default)| {
            let limits = field_limits(field);
            FieldSchema {
                name: field.name(),
                kind: default.type_name(),
                description: description(field.docs()),
                min: limits.map(|range| *range.start()),
                max: limits.map(|range| *range.end()),
                default,
            }
        })
        .collect();

    let mut component = ComponentSchema {
        name: kind.name(),
        description: String::new(),
        fields,
        variants: Vec::new(),
        default: None,
    };
    match kind.type_info() {
        TypeInfo::Struct(info) => component.description = description(info.docs()),
        TypeInfo::Enum(info) => {
            component.description = description(info.docs());
            component.variants = info
                .iter()
                .map(|variant| VariantSchema {
                    name: variant.name(),
                    description: description(variant.docs()),
                })
                .collect();
        }
        _ => {}
    }
    if let ReflectRef::Enum(value) = data.as_reflect().reflect_ref() {
        component.default = Some(value.variant_name().to_owned());
    }
    component
}

/// Doc comments keep the space after `///` and their line breaks.
fn description(docs: Option<&str>) -> String {
    docs.unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn component(name: &str) -> ComponentSchema {
        schemas().into_iter().find(|c| c.name == name).unwrap()
    }

    fn limits(name: &str, field: &str) -> (Option<f32>, Option<f32>) {
        let component = component(name);
        let field = component.fields.iter().find(|f| f.name == field).unwrap();
        (field.min, field.max)
    }

    #[test]
    fn limits_come_from_the_attributes() {
        assert_eq!(limits("Transform", "position"), (None, None));
        assert_eq!(limits("Transform", "scale"), (Some(0.0001), Some(100000.0)));
        assert_eq!(limits("Camera", "fov_y"), (Some(1.0), Some(179.0)));
        assert_eq!(limits("Camera", "near"), (Some(0.001), Some(10.0)));
        assert_eq!(limits("Sun", "color"), (Some(0.0), Some(1000.0)));
        assert_eq!(limits("Sky", "ground"), (Some(0.0), Some(1000.0)));
        assert_eq!(limits("Material", "roughness"), (Some(0.0), Some(1.0)));
    }

    #[test]
    fn everything_has_a_description_and_a_supported_type() {
        let schemas = schemas();
        assert_eq!(schemas.len(), ComponentKind::ALL.len());
        for (schema, &kind) in schemas.iter().zip(ComponentKind::ALL) {
            assert!(!schema.description.is_empty(), "{kind}");
            match kind.type_info() {
                // A field of an unsupported type would be left out.
                TypeInfo::Struct(info) => assert_eq!(schema.fields.len(), info.field_len()),
                TypeInfo::Enum(info) => {
                    assert_eq!(schema.variants.len(), info.variant_len());
                    assert!(schema.default.is_some(), "{kind}");
                }
                other => panic!("{kind} is neither a struct nor an enum: {other:?}"),
            }
            for field in &schema.fields {
                assert!(!field.description.is_empty(), "{kind}.{}", field.name);
                assert!(!field.description.starts_with(' '));
            }
            for variant in &schema.variants {
                assert!(!variant.description.is_empty(), "{kind}::{}", variant.name);
            }
        }
    }

    #[test]
    fn serializes_to_plain_json() {
        let json = serde_json::to_string(&component("Material")).unwrap();
        assert!(
            json.contains(r#""name":"roughness","type":"number""#),
            "{json}"
        );
        assert!(json.contains(r#""default":0.6"#), "{json}");
        assert_eq!(component("Shape").default.as_deref(), Some("Cube"));
    }
}
