//! The data of the demo, checked without a GPU: the reference scene and the
//! maps of the boat.

use std::path::Path;

use demo_model::ModelDemo;
use quilha_engine::assets::{self, Model};
use quilha_engine::ecs::world::World;
use quilha_engine::glam::{Mat4, Vec3};
use quilha_engine::render::{LightKind, Scene, Shape};
use quilha_engine::scene::{Document, Materials, Models, check_models, extract, spawn};

fn reference_scene() -> (Document, String) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenes/reference.ron");
    let text = std::fs::read_to_string(&path).expect("the scene is there");
    let document = Document::open(&path).expect("the scene is valid");
    (document, text)
}

fn extracted(document: &Document) -> Scene {
    let mut world = World::new();
    spawn(&mut world, document.entities());
    extract(&mut world, &Models::new(), &Materials::default(), 1.0)
}

#[test]
fn the_reference_scene_is_canonical_and_its_models_load() {
    let (document, text) = reference_scene();
    assert_eq!(document.to_ron().unwrap(), text.replace("\r\n", "\n"));
    check_models(&document).expect("its models load");
}

/// What the scene is for: every kind of light and shadow, and both rows of
/// materials.
#[test]
fn the_reference_scene_has_every_kind_of_light_and_material() {
    let scene = extracted(&reference_scene().0);
    for metallic in [0.0, 1.0] {
        let row: Vec<_> = scene
            .objects
            .iter()
            .filter(|object| {
                object.shape == Shape::Sphere
                    && object.material.emissive == Vec3::ZERO
                    && object.material.metallic == metallic
            })
            .map(|object| object.material.roughness)
            .collect();
        assert_eq!(row, [0.0, 0.25, 0.5, 0.75, 1.0], "metallic {metallic}");
    }
    let count = |spot: bool, shadows: bool| {
        scene
            .lights
            .iter()
            .filter(|light| matches!(light.kind, LightKind::Spot { .. }) == spot)
            .filter(|light| light.shadows == shadows)
            .count()
    };
    assert_eq!(
        (count(true, true), count(false, true), count(false, false)),
        (1, 1, 12)
    );
}

/// A bulb around a light would put everything else in its shadow.
#[test]
fn no_light_with_shadows_is_inside_of_an_object() {
    let scene = extracted(&reference_scene().0);
    for light in scene.lights.iter().filter(|light| light.shadows) {
        for object in &scene.objects {
            if object.shape == Shape::Plane {
                continue;
            }
            let local = Mat4::inverse(&object.transform).transform_point3(light.position);
            let inside = match object.shape {
                Shape::Sphere => local.length() <= 0.5,
                _ => local.abs().max_element() <= 0.5,
            };
            assert!(
                !inside,
                "a light at {} is inside {object:?}",
                light.position
            );
        }
    }
}

fn boat() -> Model {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/boat.glb");
    assets::load_gltf(&path).expect("the built-in model loads")
}

/// The material of the instance with this name.
fn material<'a>(model: &'a Model, name: &str) -> &'a assets::Material {
    let instance = model
        .instances
        .iter()
        .find(|instance| instance.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no {name}"));
    &model.materials[instance.material]
}

/// glTF has `+Y`, the green, towards the top of the image.
#[test]
fn the_planks_stick_out_of_their_grooves() {
    ModelDemo::boat().expect("the demo takes the model");
    let model = boat();
    // The first primitive of each half of the hull is the planking.
    let texture = material(&model, "starboard")
        .normal_texture
        .expect("the wood has a normal map");
    let map = &model.images[model.textures[texture].image];
    // Flat in the middle of a plank, apart from the faint grain.
    let [r, g, b, _] = map.get_pixel(100, 16).0;
    assert!(r.abs_diff(128) < 24 && g.abs_diff(128) < 24 && b > 240);
    let green = |y| map.get_pixel(100, y).0[1];
    let red = |x| map.get_pixel(x, 16).0[0];
    // The top edge of a plank faces up, the bottom one down.
    assert!(
        green(3) > 160 && green(30) < 96,
        "{} {}",
        green(3),
        green(30)
    );
    // The first plank starts at the left of the image.
    assert!(red(3) < 96 && red(254) > 160, "{} {}", red(3), red(254));
}

#[test]
fn the_brass_has_roughness_in_green_and_metalness_in_blue() {
    let model = boat();
    let brass = material(&model, "mast collar");
    assert_eq!((brass.metallic, brass.roughness), (1.0, 1.0));
    let texture = brass
        .metallic_roughness_texture
        .expect("the brass has a metallic-roughness texture");
    let map = &model.images[model.textures[texture].image];
    let mean = |channel: usize| {
        let sum: u32 = map.pixels().map(|p| u32::from(p.0[channel])).sum();
        sum / (map.width() * map.height())
    };
    assert!(mean(1) < 128 && mean(2) > 200, "{} {}", mean(1), mean(2));
}
