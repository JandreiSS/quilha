//! What components exist, read from their reflection data.

use std::ops::RangeInclusive;

use bevy_reflect::enums::{DynamicEnum, DynamicVariant};
use bevy_reflect::{NamedField, PartialReflect, ReflectMut, ReflectRef, TypeInfo};
use serde::Serialize;

use super::component::{Rgb, Whole};
use super::{ComponentData, ComponentKind, Problem};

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
    /// Whether a `vec3` is a color in linear RGB.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub color: bool,
    /// Whether a `number` takes no fraction.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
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

impl ComponentData {
    /// The value of a field. `None` if there is no such field.
    pub fn field(&self, name: &str) -> Option<FieldValue> {
        match self.as_reflect().reflect_ref() {
            ReflectRef::Struct(values) => values.field(name).and_then(FieldValue::read),
            _ => None,
        }
    }

    /// Does not check limits: `Document` does.
    pub fn set_field(&mut self, name: &str, value: FieldValue) -> Result<(), Problem> {
        let kind = self.kind();
        let TypeInfo::Struct(info) = kind.type_info() else {
            return Err(Problem::NoFields { kind });
        };
        let unknown = || Problem::UnknownField {
            owner: kind.name().to_owned(),
            field: name.to_owned(),
            known: info.field_names(),
        };
        let expected = self.field(name).ok_or_else(unknown)?.type_name();
        let ReflectMut::Struct(fields) = self.as_reflect_mut().reflect_mut() else {
            return Err(Problem::NoFields { kind });
        };
        let field = fields.field_mut(name).ok_or_else(unknown)?;
        let written = match value {
            FieldValue::Number(value) => write(field, value),
            FieldValue::Bool(value) => write(field, value),
            FieldValue::Vec3(value) => write(field, value),
            FieldValue::Text(value) => write(field, value),
        };
        if written {
            Ok(())
        } else {
            Err(Problem::WrongType {
                kind,
                field: name.to_owned(),
                expected,
            })
        }
    }

    /// The chosen variant of a component that is a choice.
    pub fn variant(&self) -> Option<&'static str> {
        let (TypeInfo::Enum(info), ReflectRef::Enum(value)) =
            (self.kind().type_info(), self.as_reflect().reflect_ref())
        else {
            return None;
        };
        info.variant_names()
            .iter()
            .copied()
            .find(|&name| name == value.variant_name())
    }

    pub fn set_variant(&mut self, name: &str) -> Result<(), Problem> {
        let kind = self.kind();
        let TypeInfo::Enum(info) = kind.type_info() else {
            return Err(Problem::NoVariants { kind });
        };
        let unknown = || Problem::UnknownValue {
            owner: kind.name().to_owned(),
            name: name.to_owned(),
            known: info.variant_names(),
        };
        if !info.variant_names().contains(&name) {
            return Err(unknown());
        }
        self.as_reflect_mut()
            .try_apply(&DynamicEnum::new(name, DynamicVariant::Unit))
            .map_err(|_| unknown())
    }
}

/// Whether `field` holds a `T`, and so was written.
fn write<T: 'static>(field: &mut dyn PartialReflect, value: T) -> bool {
    match field.try_downcast_mut::<T>() {
        Some(slot) => {
            *slot = value;
            true
        }
        None => false,
    }
}

/// The limits declared on a field, the only place they are written.
pub(crate) fn field_limits(field: &NamedField) -> Option<&RangeInclusive<f32>> {
    field.get_attribute::<RangeInclusive<f32>>()
}

/// Whether a field takes no fraction.
pub(crate) fn is_whole(field: &NamedField) -> bool {
    field.get_attribute::<Whole>().is_some()
}

/// The limits of a field by its name.
pub(crate) fn component_limits(
    kind: ComponentKind,
    field: &str,
) -> Option<&'static RangeInclusive<f32>> {
    match kind.type_info() {
        TypeInfo::Struct(info) => field_limits(info.field(field)?),
        _ => None,
    }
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

/// The text fields of a component.
pub(crate) fn texts(data: &ComponentData) -> Vec<(&'static str, &str)> {
    let (TypeInfo::Struct(info), ReflectRef::Struct(values)) =
        (data.kind().type_info(), data.as_reflect().reflect_ref())
    else {
        return Vec::new();
    };
    info.iter()
        .filter_map(|field| {
            let text = values.field(field.name())?.try_downcast_ref::<String>()?;
            Some((field.name(), text.as_str()))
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

/// The schema of one component.
pub fn schema(kind: ComponentKind) -> ComponentSchema {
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
                color: field.get_attribute::<Rgb>().is_some(),
                whole: is_whole(field),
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
    fn every_field_and_variant_can_be_set_back() {
        for &kind in ComponentKind::ALL {
            let mut data = kind.default_data();
            let schema = schema(kind);
            for field in &schema.fields {
                let value = data.field(field.name).unwrap();
                assert_eq!(value, field.default);
                data.set_field(field.name, value.clone()).unwrap();
                assert_eq!(data.field(field.name), Some(value), "{kind}.{}", field.name);
                // What is written is what is read.
                let other = match &field.default {
                    FieldValue::Number(value) => FieldValue::Number(value + 1.0),
                    FieldValue::Bool(value) => FieldValue::Bool(!value),
                    FieldValue::Vec3(value) => FieldValue::Vec3(value.map(|v| v + 1.0)),
                    FieldValue::Text(value) => FieldValue::Text(format!("{value}x")),
                };
                data.set_field(field.name, other.clone()).unwrap();
                assert_eq!(data.field(field.name), Some(other), "{kind}.{}", field.name);
            }
            for variant in schema.variants.iter().rev() {
                data.set_variant(variant.name).unwrap();
                assert_eq!(data.variant(), Some(variant.name), "{kind}");
            }
            assert_eq!(data.variant().is_some(), !schema.variants.is_empty());
        }
    }

    #[test]
    fn wrong_edits_say_what_is_wrong_and_change_nothing() {
        let mut material = ComponentKind::Material.default_data();
        let before = material.clone();
        let number = || FieldValue::Number(1.0);
        let error = material.set_field("rougness", number()).unwrap_err();
        assert!(error.to_string().contains("Did you mean \"roughness\"?"));
        let error = material.set_field("color", number()).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Material.color is a vec3. Give a value of that type"
        );
        assert!(material.set_variant("Cube").is_err());
        assert_eq!(material, before);
        assert_eq!(material.field("nothing"), None);

        let mut shape = ComponentKind::Shape.default_data();
        assert!(shape.set_field("color", number()).is_err());
        let error = shape.set_variant("Cubo").unwrap_err();
        assert_eq!(
            error.to_string(),
            r#"unknown Shape "Cubo". Did you mean "Cube"?"#
        );
        assert_eq!(shape.variant(), Some("Cube"));
    }

    #[test]
    fn whole_numbers_are_marked() {
        let whole = |name: &str, field: &str| {
            let component = component(name);
            component
                .fields
                .iter()
                .find(|f| f.name == field)
                .unwrap()
                .whole
        };
        assert!(whole("Sprite", "columns") && whole("SpriteAnimation", "first"));
        assert!(!whole("Sprite", "layer") && !whole("Material", "roughness"));
    }

    #[test]
    fn colors_are_marked() {
        let colors: Vec<String> = schemas()
            .iter()
            .flat_map(|c| {
                let marked = c.fields.iter().filter(|f| f.color);
                marked.map(|f| format!("{}.{}", c.name, f.name))
            })
            .collect();
        assert_eq!(
            colors,
            [
                "Sun.color",
                "Sky.zenith",
                "Sky.horizon",
                "Sky.ground",
                "Fog.color",
                "PointLight.color",
                "SpotLight.color",
                "Material.color",
                "Material.emissive",
                "Camera2d.background",
                "Sprite.color",
            ]
        );
        let json = serde_json::to_string(&component("Transform")).unwrap();
        assert!(!json.contains("\"color\""), "{json}");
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
