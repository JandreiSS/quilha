//! What an AI that has never seen Quilha needs to know.

use quilha_engine::scene::{ComponentData, ComponentKind, ComponentSchema, schema};
use serde::Serialize;
use serde_json::{Value, json};

pub const INSTRUCTIONS: &str = "\
Quilha is a 3D game engine. These tools edit its scenes (.ron files of a project folder), show them \
as pictures and play them, without opening a window.

Order of work: `schema` (once, to learn the components and commands), `open_scene` or `new_scene`, \
`apply`, `screenshot` to look at what you made, `check`, `save_scene`. One scene is open at a time, \
in memory: only `save_scene` writes it to its file, and `bake` writes its light file.

Conventions:
- Meters and degrees. +Y is up. The axes are right-handed. A camera, a walker and a spot light look \
towards their local -Z: with rotation [0, 0, 0] they look at -Z, with +X to the right.
- Transform.rotation is [pitch, yaw, roll]: for what looks at -Z, positive pitch looks up and \
positive yaw turns left (yaw 90 looks at -X).
- Transform is relative to the parent, scale included. Group things under an entity with scale \
[1, 1, 1]: a stretched parent stretches and skews its children.
- At scale [1, 1, 1], Cube is 1 x 1 x 1 m and Sphere is 1 m across, both centered on the entity, and \
Plane is a flat 1 x 1 m square facing +Y, not seen from below. So scale is the size in meters, and a \
cube of height 0.2 whose top is at y = 0 goes at y = -0.1.
- Colors are linear RGB, not sRGB: a middle gray is about 0.2, not 0.5. A light may go above 1.
- Shapes and models are only drawn. To be solid they need a collider, and to fall or be pushed, also \
Body Dynamic. BoxCollider {} covers a Cube. Under a Plane, use a BoxCollider with size [1, 0.1, 1] \
and offset [0, -0.05, 0].
- For someone to walk in the scene: an entity with Walker at the feet, and a child with Camera about \
1.65 m above it.
- At most one Camera, Sun, Sky, Fog, LightVolume and Walker per scene. Without Sun or Sky, default \
ones light it.
- Paths of tools start at the project folder and use /, such as \"scenes/room.ron\". Model.path is \
different: it starts at the folder of the scene file, such as \"../assets/boat.glb\". `list_files` \
gives both.

A tool that fails says why and how to fix it, and changes nothing.";

/// What a component looks like in a command, along with its schema.
#[derive(Serialize)]
pub struct ComponentGuide {
    #[serde(flatten)]
    schema: ComponentSchema,
    /// With every default.
    example: ComponentData,
}

pub fn component(kind: ComponentKind) -> ComponentGuide {
    ComponentGuide {
        schema: schema(kind),
        example: kind.default_data(),
    }
}

/// Everything there is to know before the first `apply`.
#[derive(Serialize)]
pub struct Guide {
    commands: Vec<CommandGuide>,
    components: Vec<ComponentGuide>,
}

pub fn guide() -> Guide {
    Guide {
        commands: commands(),
        components: ComponentKind::ALL.iter().copied().map(component).collect(),
    }
}

#[derive(Serialize)]
pub struct CommandGuide {
    pub name: &'static str,
    pub description: &'static str,
    pub example: Value,
}

/// The commands `apply` takes. The examples make sense one after the other, on
/// an empty scene.
pub fn commands() -> Vec<CommandGuide> {
    let command = |name, description, example| CommandGuide {
        name,
        description,
        example,
    };
    vec![
        command(
            "Create",
            "Adds an entity as the last child of `parent`, or at the top level without it. The id \
             is made from the name (\"Red Lamp\" becomes red-lamp, then red-lamp-2) unless `id` \
             gives one, and never changes. Omitted fields of a component take their defaults.",
            json!({"Create": {"name": "Lamp", "components": [
                {"Transform": {"position": [0, 2, 0], "scale": [0.2, 0.2, 0.2]}},
                {"Shape": "Sphere"},
                {"Material": {"color": [0.9, 0.8, 0.6], "roughness": 0.4}},
            ]}}),
        ),
        command(
            "SetComponent",
            "Adds a component to the entity, or replaces the whole one it has: a field you omit goes \
             back to its default, it does not keep its value. Repeat every field you want to keep; \
             `inspect` with the id shows them.",
            json!({"SetComponent": {"entity": "lamp", "component":
                {"PointLight": {"color": [8, 7, 5], "range": 6}}}}),
        ),
        command(
            "RemoveComponent",
            "Takes a component out of the entity.",
            json!({"RemoveComponent": {"entity": "lamp", "component": "Material"}}),
        ),
        command(
            "Rename",
            "Changes the name. The id stays.",
            json!({"Rename": {"entity": "lamp", "name": "Ceiling lamp"}}),
        ),
        command(
            "Duplicate",
            "Copies an entity and everything below it, in the same place and under the same parent. \
             The copies get new ids; `id` and `name` are for the top one and may be omitted. Move it \
             afterwards with SetComponent.",
            json!({"Duplicate": {"entity": "lamp", "id": "lamp-left", "name": "Left lamp"}}),
        ),
        command(
            "Reparent",
            "Moves an entity, with everything below it, under another parent, or to the top level \
             without `parent`. With keep_place it stays where it is in the world, and its Transform \
             changes; without it, the Transform stays and is now relative to the new parent.",
            json!({"Reparent": {"entity": "lamp-left", "parent": "lamp", "keep_place": true}}),
        ),
        command(
            "Delete",
            "Removes an entity and everything below it.",
            json!({"Delete": {"entity": "lamp-left"}}),
        ),
        command(
            "Undo",
            "Takes back the last command, of this list or of an earlier one. Up to 100 since the \
             scene was opened.",
            json!("Undo"),
        ),
        command("Redo", "Does again what Undo took back.", json!("Redo")),
    ]
}

#[cfg(test)]
mod tests {
    use quilha_engine::scene::{Command, Document};

    use super::*;

    #[test]
    fn every_command_has_an_example_that_works() {
        let mut document = Document::new();
        for CommandGuide { name, example, .. } in commands() {
            let command: Command = serde_json::from_value(example).unwrap();
            let outcome = document.apply(command).unwrap();
            assert_eq!(outcome.command, name);
        }
        assert_eq!(document.entities().len(), 1);

        // serde lists the commands there are.
        let error = serde_json::from_value::<Command>(json!("Nope")).unwrap_err();
        let error = error.to_string();
        let (_, known) = error.split_once("expected one of ").unwrap();
        let mut known: Vec<_> = known
            .split(", ")
            .map(|name| name.trim_matches('`'))
            .collect();
        known.retain(|name| !["Load", "Save"].contains(name));
        let mut described: Vec<_> = commands().iter().map(|command| command.name).collect();
        known.sort_unstable();
        described.sort_unstable();
        assert_eq!(described, known);
    }

    #[test]
    fn every_component_example_is_what_a_command_takes() {
        for &kind in ComponentKind::ALL {
            let text = serde_json::to_string(&component(kind)).unwrap();
            let guide: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(guide["name"], kind.name());
            let data: ComponentData = serde_json::from_value(guide["example"].clone()).unwrap();
            assert_eq!(data, kind.default_data());
        }
    }
}
