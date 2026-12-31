//! What an AI that has never seen Quilha needs to know.

use quilha_engine::scene::{
    ComponentData, ComponentKind, ComponentSchema, FieldSchema, Images, MaterialFile, Recipe,
    RecipeKind, schema,
};
use serde::Serialize;
use serde_json::{Value, json};

pub const INSTRUCTIONS: &str = "\
Quilha is a game engine, 3D and 2D. These tools edit its scenes (.ron files of a project folder), show them \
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
1.65 m above it. With PlayerView on the Camera, the game shows it through the eyes of the Walker or, \
with `behind`, from behind it, and V changes between the two. Use it when the Walker has a body.
- At most one Camera, Sun, Sky, Fog, LightVolume and Walker per scene. Without Sun or Sky, default \
ones light it.
- Paths of tools start at the project folder and use /, such as \"scenes/room.ron\". Model.path is \
different: it starts at the folder of the scene file, such as \"../assets/boat.glb\". So does \
Sprite.image, Animation.file and Surface.path. `list_files` gives them.
- Animation plays a clip on the Model of its entity, which needs a skeleton. An empty `file` uses the \
clips of the model. A .clip file plays on any human skeleton: the person makes it from FBX or GLB \
with `quilha import`, which also turns an FBX character into the .glb that Model takes.
- For a character that is seen walking, put Model and Locomotion on the entity of the Walker or on a \
child of it. Locomotion chooses between idle, walk, run, jump and fall by the speed and the ground, \
and the steps follow the speed. Each is a clip of the model by its name, a .clip file from the folder \
of the scene, or one clip of a file, as in \"moves/pack.clip#Walk\". It takes the place of Animation.
- Gestures, on the entity of the Locomotion, gives clips to the mouse: `attack` is played once by the \
left button and pushes the Dynamic bodies ahead, and `guard` is kept while the right one is held.
- Attach holds an entity, such as a sword, to a bone of the Model of its parent: Head, RightHand, \
LeftHand and other human bones have the same names in every skeleton. Its Transform starts there.
- Material is a plain look for one Shape. Surface uses a material file (.material.ron) instead, on a \
Shape or a Model: `path` covers all of it, and `parts` gives other files to parts of a Model, by the \
names of its materials (a wrong name is answered by `check` with the ones there are). Make the files \
with `write_material`: a recipe makes the texture from numbers, and another `seed` gives another one \
of the same kind. `size` is how many meters the texture covers before it repeats.

2D scenes (`schema` has a whole example in `flat_scene`):
- One Camera2d makes the scene 2D. It looks at the XY plane from the front, +X right and +Y up, and \
shows `height` meters from top to bottom. Nothing 3D goes with it: no Camera, Shape, Model, \
lights, sky or 3D physics.
- A Sprite is a PNG of `width` x `height` meters, centered at the entity, in the exact colors of \
the file. A larger `layer` is in front, then a larger `order`; Transform z does not count. Leave 2 \
transparent pixels around each silhouette, but none on sides that join, as between ground pieces.
- `columns` and `rows` cut the image into equal frames, counted from 0 at the top left. Both must \
divide the size of the image exactly, with at most 256 frames. SpriteAnimation, on the same entity, \
shows `count` frames from `first`.
- Physics: BoxCollider2d and BallCollider2d are centered at the entity and have no offset: to shift \
one, or a picture, put it on a child. They are solid and still without Body2d; with Body2d Dynamic \
they fall. Everything only turns around Z, the third value of Transform.rotation.
- Walker2d is a character with its entity at the feet and no Body2d: its picture is a child, half \
its height above. The player moves it with Left and Right, runs with Fast and jumps with Jump or \
Forward, lower if the key is let go on the way up: in a script, `press` it and also `hold` it for \
a whole jump. It \
climbs `step` and `slope`, weighs 70 kg on what it stands on, and pushes what is dynamic: up to \
16 kg at full speed, something heavier as much slower as it is heavier.
- Hinge2d, with Body2d Dynamic, holds the center of the body, which only turns: up to `limit` \
degrees to each side of rotation 0, as a seesaw.

A tool that fails says why and how to fix it, and changes nothing.";

/// What a component looks like in a command, along with its schema.
#[derive(Serialize)]
pub struct ComponentGuide {
    #[serde(flatten)]
    schema: ComponentSchema,
    /// With every default, but for the file of a `Sprite` or a `Surface`.
    example: ComponentData,
}

pub fn component(kind: ComponentKind) -> ComponentGuide {
    ComponentGuide {
        schema: schema(kind),
        example: example(kind),
    }
}

/// The defaults, except where they are refused.
fn example(kind: ComponentKind) -> ComponentData {
    let mut data = kind.default_data();
    if let ComponentData::Sprite(sprite) = &mut data {
        sprite.image = "../art/hero.png".to_owned();
    }
    if let ComponentData::Surface(surface) = &mut data {
        surface.path = "../materials/bark.material.ron".to_owned();
    }
    data
}

/// Everything there is to know before the first `apply`.
#[derive(Serialize)]
pub struct Guide {
    commands: Vec<CommandGuide>,
    components: Vec<ComponentGuide>,
    /// What `write_material` takes.
    material_file: MaterialGuide,
    /// The commands of a small 2D scene, for `apply`.
    flat_scene: Value,
}

pub fn guide() -> Guide {
    Guide {
        commands: commands(),
        components: ComponentKind::ALL.iter().copied().map(component).collect(),
        material_file: material_file(),
        flat_scene: flat_scene(),
    }
}

/// The form of a material file.
#[derive(Serialize)]
pub struct MaterialGuide {
    fields: Vec<FieldSchema>,
    /// What goes in `texture`, besides these.
    texture: &'static str,
    /// Of `{"Images": {...}}`.
    images: Vec<FieldSchema>,
    /// Of `{"Recipe": {...}}`, which also has a `kind`. The defaults are of Bark.
    recipe: Vec<FieldSchema>,
    /// One with every value that a recipe starts with, for each kind.
    recipes: Vec<MaterialFile>,
}

pub fn material_file() -> MaterialGuide {
    MaterialGuide {
        fields: MaterialFile::fields(),
        texture: "\"None\" for a plain color, {\"Recipe\": {\"kind\": \"Bark\"}} to make one, or \
                  {\"Images\": {\"color\": \"bark.png\"}} with PNG files, whose paths start at the \
                  folder of the material. Where the texture has roughness or metal, it takes the \
                  place of the number. A set from another program goes one image to each \
                  field; if its normal map is of DirectX, `flip_normal` is true. A recipe omits what it does not change: each kind has its own \
                  defaults, in `recipes`.",
        images: Images::fields(),
        recipe: Recipe::fields(),
        recipes: RecipeKind::ALL.map(MaterialFile::from_recipe).to_vec(),
    }
}

/// A 2D level: a camera, ground and a character with its picture.
pub fn flat_scene() -> Value {
    json!([
        {"Create": {"name": "Camera", "components": [
            {"Transform": {"position": [0, 3, 0]}},
            {"Camera2d": {"height": 9, "background": [0.05, 0.07, 0.12]}},
        ]}},
        {"Create": {"name": "Ground", "components": [
            {"Transform": {"position": [0, -0.5, 0]}},
            {"Sprite": {"image": "../art/ground.png", "width": 16, "height": 1}},
            {"BoxCollider2d": {"width": 16, "height": 1}},
        ]}},
        {"Create": {"name": "Hero", "components": [
            {"Transform": {"position": [0, 0, 0]}},
            {"Walker2d": {"height": 1.6, "radius": 0.3}},
        ]}},
        {"Create": {"name": "Hero picture", "parent": "hero", "components": [
            {"Transform": {"position": [0, 0.8, 0]}},
            {"Sprite": {"image": "../art/hero.png", "width": 1.2, "height": 1.6, "columns": 4,
                "layer": 1}},
            {"SpriteAnimation": {"first": 0, "count": 4, "fps": 8}},
        ]}},
    ])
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
             changes; without it, the Transform stays and is now relative to the new parent. Bones are \
             not counted: what has Attach keeps its Transform, and what is below it may move.",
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
            if !matches!(kind, ComponentKind::Sprite | ComponentKind::Surface) {
                assert_eq!(data, kind.default_data());
            }
            // Refused for what it needs around it, never for its own values.
            let mut document = Document::new();
            let command = json!({"Create": {"name": "A", "components": [guide["example"]]}});
            let outcome = document.apply(serde_json::from_value(command).unwrap());
            if kind == ComponentKind::Sprite {
                outcome.unwrap();
            }
        }
    }

    #[test]
    fn the_2d_example_is_a_whole_scene() {
        let mut document = Document::new();
        let commands: Vec<Command> = serde_json::from_value(flat_scene()).unwrap();
        document.apply_all(commands).unwrap();
        assert_eq!(document.entities().len(), 4);
    }
}
