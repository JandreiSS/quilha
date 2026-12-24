//! Damaged files must give an error or a consistent model, never a panic.

mod common;

use common::*;
use quilha_assets::{Mat4, Model, Values, parse_gltf};
use serde_json::{Value, json};

fn check(bytes: &[u8]) {
    if let Ok(model) = parse_gltf(bytes, None) {
        assert_consistent(&model);
    }
}

fn assert_consistent(model: &Model) {
    for i in &model.instances {
        assert!(i.primitive < model.primitives.len());
        assert!(i.material < model.materials.len());
        assert!(i.transform.is_finite());
        let influences = &model.primitives[i.primitive].influences;
        assert_eq!(i.skin.is_some(), !influences.is_empty());
        if let Some(skin) = i.skin {
            assert_eq!(i.transform, Mat4::IDENTITY);
            let count = model.skins[skin].joints.len();
            let joints = influences.iter().flat_map(|v| v.joints);
            assert!(joints.into_iter().all(|joint| usize::from(joint) < count));
        }
    }
    for p in &model.primitives {
        let count = p.positions.len();
        assert!(count > 0 && !p.indices.is_empty());
        assert_eq!((p.normals.len(), p.uvs.len()), (count, count));
        assert!(p.influences.is_empty() || p.influences.len() == count);
        for v in &p.influences {
            assert!(v.weights.iter().all(|&w| w >= 0.0));
            assert!((v.weights.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        }
        assert_eq!(p.indices.len() % 3, 0);
        assert!(p.indices.iter().all(|&i| (i as usize) < count));
        assert!(p.positions.iter().all(|v| v.is_finite()));
        assert!(p.normals.iter().all(|v| v.is_normalized()));
        assert!(p.uvs.iter().all(|v| v.is_finite()));
    }
    for m in &model.materials {
        let used = [
            m.base_color_texture,
            m.metallic_roughness_texture,
            m.normal_texture,
            m.emissive_texture,
        ];
        assert!(used.iter().flatten().all(|&t| t < model.textures.len()));
    }
    assert!(model.textures.iter().all(|t| t.image < model.images.len()));
    for (i, node) in model.nodes.iter().enumerate() {
        assert!(node.parent.is_none_or(|parent| parent < i));
        assert!(node.rest.matrix().is_finite());
        assert!(node.rest.rotation.is_normalized());
    }
    for skin in &model.skins {
        assert!(!skin.joints.is_empty());
        assert_eq!(skin.joints.len(), skin.inverse_binds.len());
        assert!(skin.joints.iter().all(|&joint| joint < model.nodes.len()));
        assert!(skin.inverse_binds.iter().all(|m| m.is_finite()));
    }
    for clip in &model.clips {
        assert!(!clip.channels.is_empty());
        for channel in &clip.channels {
            assert!(channel.node < model.nodes.len());
            assert!(channel.times[0] >= 0.0 && channel.times.is_sorted_by(|a, b| a < b));
            assert!(channel.times.iter().all(|&t| t <= clip.duration));
            assert!(clip.duration.is_finite());
            let count = match &channel.values {
                Values::Translation(v) | Values::Scale(v) => {
                    assert!(v.iter().all(|v| v.is_finite()));
                    v.len()
                }
                Values::Rotation(v) => {
                    assert!(v.iter().all(|v| v.is_normalized()));
                    v.len()
                }
            };
            assert_eq!(count, channel.times.len());
        }
    }
    if let Some((lo, hi)) = model.bounds() {
        assert!(lo.is_finite() && hi.is_finite());
    }
}

/// Every feature the loader reads, so that damage reaches all of them.
fn rich() -> Builder {
    let mut b = textured();
    b.doc["materials"][0]["name"] = json!("m");
    let view = b.view(&[1, 0], None);
    let values = b.view(&floats(&[2.0, 0.0, 0.0]), None);
    let sparse = b.push(
        "accessors",
        json!({"componentType": F32, "type": "VEC3", "count": 4, "byteOffset": 0, "sparse": {
            "count": 1,
            "indices": {"bufferView": view, "componentType": U16, "byteOffset": 0},
            "values": {"bufferView": values, "byteOffset": 0},
        }}),
    );
    let interleaved = b.view(&[0; 64], Some(16));
    let normals = b.push(
        "accessors",
        json!({"bufferView": interleaved, "byteOffset": 0, "componentType": F32,
            "type": "VEC3", "count": 4}),
    );
    let strip = b.indices(&[0, 1, 2, 3], U8);
    b.place(json!({"attributes": {"POSITION": sparse}, "indices": strip, "mode": 5}));
    b.place(json!({"attributes": {"POSITION": sparse, "NORMAL": normals}, "mode": 6}));
    b.doc["nodes"][0]["children"] = json!([3]);
    b.push(
        "nodes",
        json!({"mesh": 0, "translation": [1, 2, 3], "rotation": [0, 0, 0, 1], "scale": [1, 1, 1]}),
    );
    b.doc["nodes"][1]["matrix"] = json!([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
    b
}

#[test]
fn the_fixture_is_valid() {
    let model = parse_gltf(&rich().glb(), None).expect("loads");
    assert_eq!(model.instances.len(), 4);
    assert_consistent(&model);
    let model = parse_gltf(&bent().glb(), None).expect("loads");
    assert_eq!((model.skins.len(), model.clips.len()), (1, 2));
    assert_consistent(&model);
}

#[test]
fn truncated_and_flipped_files() {
    for bytes in [rich().glb(), rich().gltf(), bent().glb()] {
        for length in 0..bytes.len() {
            assert!(
                parse_gltf(&bytes[..length], None).is_err() || length + 4 > bytes.len(),
                "truncated to {length} of {}",
                bytes.len()
            );
        }
        let mut damaged = bytes.clone();
        for i in 0..bytes.len() {
            for value in [0x00, 0xFF, bytes[i] ^ 1, bytes[i] ^ 0x80, b'9', b'-'] {
                damaged[i] = value;
                check(&damaged);
            }
            damaged[i] = bytes[i];
        }
    }
}

/// Calls `f` with the document once per replacement of each value in it.
fn mutate(doc: &Value, replacements: impl Fn(&Value) -> Vec<Value>, f: &mut impl FnMut(&Value)) {
    fn paths(value: &Value, path: String, out: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, v) in map {
                    paths(v, format!("{path}/{key}"), out);
                }
            }
            Value::Array(list) => {
                for (i, v) in list.iter().enumerate() {
                    paths(v, format!("{path}/{i}"), out);
                }
            }
            _ => {}
        }
        out.push(path);
    }
    let mut all = Vec::new();
    paths(doc, String::new(), &mut all);
    for path in all {
        let original = doc.pointer(&path).expect("exists");
        for replacement in replacements(original) {
            let mut changed = doc.clone();
            *changed.pointer_mut(&path).expect("exists") = replacement;
            f(&changed);
        }
    }
}

#[test]
fn mutated_json() {
    mutate_json(rich());
}

#[test]
fn mutated_json_of_a_skeleton() {
    mutate_json(bent());
}

fn mutate_json(builder: Builder) {
    let mut doc = builder.document();
    // The binary chunk version, so that the buffer URI is not mutated away.
    doc["buffers"][0]
        .as_object_mut()
        .expect("object")
        .remove("uri");
    let mut tried = 0;
    mutate(
        &doc,
        |value| {
            let mut out = vec![json!(null), json!([]), json!({}), json!("x"), json!(true)];
            if value.is_number() {
                for n in [0i64, 1, 2, 3, 5, -1, 4_294_967_295, 4_294_967_296, i64::MAX] {
                    out.push(json!(n));
                }
                out.extend([json!(u64::MAX), json!(1e39), json!(-3e38), json!(0.5)]);
            }
            out
        },
        &mut |changed| {
            tried += 1;
            check(&glb(changed, &builder.bin));
        },
    );
    assert!(tried > 1000, "{tried}");
}
