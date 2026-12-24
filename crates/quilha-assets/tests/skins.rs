//! Skeletons and their clips.

mod common;

use common::*;
use quilha_assets::{AssetError, Mat4, Model, Quat, Values, Vec3, parse_gltf};
use serde_json::{Value, json};

fn parse(b: &Builder) -> Model {
    parse_gltf(&b.glb(), None).expect("the fixture loads")
}

/// The strip after `change`, which must fail for the reason in `text`.
#[track_caller]
fn refused(change: impl FnOnce(&mut Builder), text: &str) {
    let mut b = bent();
    change(&mut b);
    let error = parse_gltf(&b.glb(), None).expect_err("must not load");
    assert!(
        matches!(
            error,
            AssetError::Malformed { .. } | AssetError::Unsupported { .. }
        ),
        "{error}"
    );
    let message = error.to_string();
    assert!(message.contains(text), "`{text}` not in: {message}");
}

fn close(a: Vec3, b: Vec3) {
    assert!(a.abs_diff_eq(b, 1e-5), "{a} != {b}");
}

fn attributes(b: &mut Builder) -> &mut Value {
    &mut b.doc["meshes"][0]["primitives"][0]["attributes"]
}

#[test]
fn a_skeleton_has_its_joints_and_what_holds_them() {
    let model = parse(&bent());
    // Nodes 3, 1 and 0 of the file, from the root down. Neither the mesh nor the
    // unrelated node is there.
    let parents: Vec<_> = model.nodes.iter().map(|node| node.parent).collect();
    assert_eq!(parents, [None, Some(0), Some(1)]);
    let places: Vec<_> = model.nodes.iter().map(|n| n.rest.translation).collect();
    assert_eq!(places, [Vec3::X * 10.0, Vec3::ZERO, Vec3::Y]);
    let [skin] = &model.skins[..] else {
        panic!("{} skins", model.skins.len());
    };
    assert_eq!(skin.joints, [1, 2]);
    let down = Mat4::from_translation(Vec3::NEG_Y);
    assert_eq!(skin.inverse_binds, [Mat4::IDENTITY, down]);

    let instance = &model.instances[0];
    assert_eq!(instance.name.as_deref(), Some("strip"));
    assert_eq!(instance.skin, Some(0));
    assert_eq!(instance.transform, Mat4::IDENTITY, "its node is ignored");
    let influences = &model.primitives[0].influences;
    assert_eq!(influences.len(), 6);
    assert_eq!(influences[2].joints, [0, 1, 0, 0]);
    assert_eq!(influences[2].weights, [0.5, 0.5, 0.0, 0.0]);
    assert_eq!(influences[4].joints, [1, 0, 0, 0]);
    assert_eq!(influences[4].weights, [1.0, 0.0, 0.0, 0.0], "adds up to 1");
}

#[test]
fn bounds_are_where_the_skeleton_puts_the_mesh() {
    let mut b = bent();
    let (lo, hi) = parse(&b).bounds().expect("has a mesh");
    close(lo, Vec3::new(10.0, 0.0, 0.0));
    close(hi, Vec3::new(11.0, 2.0, 0.0));
    // The upper joint moves only what it has a weight on.
    b.doc["nodes"][0]["translation"] = json!([0, 5, 0]);
    let (lo, hi) = parse(&b).bounds().expect("has a mesh");
    close(lo, Vec3::new(10.0, 0.0, 0.0));
    close(hi, Vec3::new(11.0, 6.0, 0.0));
}

#[test]
fn clips_keep_their_keys() {
    let model = parse(&bent());
    let [wave, snap] = &model.clips[..] else {
        panic!("{} clips", model.clips.len());
    };
    assert_eq!((wave.name.as_str(), wave.duration), ("wave", 1.5));
    let [turn, grow] = &wave.channels[..] else {
        panic!("{} channels", wave.channels.len());
    };
    assert_eq!((turn.node, turn.steps), (2, false));
    assert_eq!(turn.times, [0.0, 0.5, 1.5]);
    let Values::Rotation(turns) = &turn.values else {
        panic!("{:?}", turn.values);
    };
    assert_eq!(turns[0], turns[2], "it loops");
    close(turns[1] * Vec3::X, Vec3::Y);
    assert!(turns[1].is_normalized());
    assert_eq!((grow.node, grow.steps), (1, false));
    assert_eq!(
        grow.values,
        Values::Scale(vec![Vec3::ONE, Vec3::ONE * 2.0, Vec3::ONE])
    );

    assert_eq!((snap.name.as_str(), snap.duration), ("snap", 1.0));
    let jump = &snap.channels[0];
    assert_eq!((jump.node, jump.steps), (0, true));
    assert_eq!(jump.times, [0.25, 1.0]);
    assert_eq!(
        jump.values,
        Values::Translation(vec![Vec3::ZERO, Vec3::X * 3.0])
    );
}

#[test]
fn cubic_curves_keep_the_values_without_the_tangents() {
    let mut b = bent();
    let keys = [9., 1., 9., 9., 2., 9.].map(|x| [x, 0.0, 0.0]);
    let values = b.vec3(&keys);
    let sampler = &mut b.doc["animations"][1]["samplers"][0];
    sampler["output"] = json!(values);
    sampler["interpolation"] = json!("CUBICSPLINE");
    let channel = &parse(&b).clips[1].channels[0];
    assert!(!channel.steps);
    assert_eq!(
        channel.values,
        Values::Translation(vec![Vec3::X, Vec3::X * 2.0])
    );
}

#[test]
fn integer_weights_and_rotations() {
    let mut b = bent();
    let weights = b.accessor(&[51, 0, 0, 204].repeat(6), U8, "VEC4", 6);
    b.doc["accessors"][weights]["normalized"] = json!(true);
    let joints = b.indices(&[1, 700, 0, 0].repeat(6), U16);
    b.doc["accessors"][joints]["type"] = json!("VEC4");
    b.doc["accessors"][joints]["count"] = json!(6);
    attributes(&mut b)["WEIGHTS_0"] = json!(weights);
    attributes(&mut b)["JOINTS_0"] = json!(joints);
    let turns = b.accessor(&[0, 0, 127, 0, 0, 0, 0x81, 0, 0, 0, 0, 127], I8, "VEC4", 3);
    b.doc["accessors"][turns]["normalized"] = json!(true);
    b.doc["animations"][0]["samplers"][0]["output"] = json!(turns);

    let model = parse(&b);
    let influence = model.primitives[0].influences[0];
    assert_eq!(influence.joints, [1, 0, 0, 0], "700 has no weight");
    assert!((influence.weights[0] - 0.2).abs() < 1e-6);
    assert!((influence.weights[3] - 0.8).abs() < 1e-6);
    let z = Quat::from_xyzw(0.0, 0.0, 1.0, 0.0);
    assert_eq!(
        model.clips[0].channels[0].values,
        Values::Rotation(vec![z, -z, Quat::IDENTITY])
    );
}

/// They follow the vertices when unused ones go away and when flat normals split
/// the shared ones.
#[test]
fn influences_stay_with_their_vertices() {
    let mut b = bent();
    let upper = b.indices(&[3, 5, 4], U16);
    b.doc["meshes"][0]["primitives"][0]["indices"] = json!(upper);
    for flat in [false, true] {
        if flat {
            let attributes = attributes(&mut b).as_object_mut().expect("object");
            attributes.remove("NORMAL");
        }
        let primitive = &parse(&b).primitives[0];
        assert_eq!(primitive.influences.len(), 3);
        for (position, influence) in primitive.positions.iter().zip(&primitive.influences) {
            let expected = if position.y == 2.0 { [1, 0] } else { [0, 1] };
            assert_eq!(influence.joints[..2], expected, "{position} flat: {flat}");
        }
    }
}

#[test]
fn a_matrix_becomes_a_placement() {
    for scale in [Vec3::new(2.0, 0.5, 3.0), Vec3::new(2.0, 0.5, -3.0)] {
        let matrix = Mat4::from_scale_rotation_translation(
            scale,
            Quat::from_rotation_y(0.7) * Quat::from_rotation_x(2.0),
            Vec3::new(1.0, 2.0, 3.0),
        );
        let mut b = bent();
        b.doc["nodes"][1]["matrix"] = json!(matrix.to_cols_array());
        let found = parse(&b).nodes[1].rest.matrix();
        assert!(found.abs_diff_eq(matrix, 1e-5), "{found} != {matrix}");
    }
    let matrix = |columns: [[f32; 3]; 3]| {
        let [x, y, z] = columns.map(Vec3::from);
        let matrix = Mat4::from_cols(
            x.extend(0.0),
            y.extend(0.0),
            z.extend(0.0),
            Vec3::ZERO.extend(1.0),
        );
        move |b: &mut Builder| b.doc["nodes"][1]["matrix"] = json!(matrix.to_cols_array())
    };
    refused(
        matrix([[1., 0., 0.], [0.2, 1., 0.], [0., 0., 1.]]),
        "sheared",
    );
    refused(
        matrix([[1., 0., 0.], [0., 0., 0.], [0., 0., 1.]]),
        "no inverse",
    );
}

#[test]
fn a_mesh_can_be_used_with_and_without_a_skin() {
    let mut b = bent();
    b.doc["nodes"][4] = json!({"mesh": 0, "translation": [0, 7, 0]});
    let model = parse(&b);
    assert_eq!((model.instances.len(), model.primitives.len()), (2, 2));
    let rigid = &model.instances[0];
    assert_eq!(rigid.skin, None);
    assert_eq!(rigid.transform.w_axis.y, 7.0);
    assert!(model.primitives[rigid.primitive].influences.is_empty());
    assert_eq!(model.instances[1].skin, Some(0));
}

/// What nothing uses, or what cannot be understood, must not spoil the rest.
#[test]
fn ignored_parts_do_not_refuse_the_file() {
    // A skin that no mesh uses, and a mesh with a skin but no joints.
    let mut b = textured();
    b.push("skins", json!({"joints": [99], "inverseBindMatrices": 99}));
    b.push("animations", json!({"channels": 5}));
    assert_eq!(parse(&b).instances.len(), 1);
    b.doc["nodes"][0]["skin"] = json!(0);
    b.doc["nodes"][0]["translation"] = json!([4, 0, 0]);
    let model = parse(&b);
    assert_eq!(model.instances[0].skin, None);
    assert_eq!(model.instances[0].transform.w_axis.x, 4.0);
    assert!(model.nodes.is_empty() && model.skins.is_empty() && model.clips.is_empty());

    let mut b = bent();
    b.doc["skins"]
        .as_array_mut()
        .expect("array")
        .insert(0, json!({"joints": [99]}));
    b.doc["nodes"][2]["skin"] = json!(1);
    let known = b.doc["animations"].as_array().expect("array").clone();
    b.doc["animations"] = json!([
        // Of an extension.
        {"channels": [{"sampler": 0, "target": {"path": "pointer"}}], "samplers": []},
        // Of a node that moves no mesh, and of a morph target. Never read.
        {"samplers": [{"input": 99, "output": 99}], "channels": [
            {"sampler": 0, "target": {"node": 4, "path": "translation"}},
            {"sampler": 0, "target": {"node": 1, "path": "weights"}},
        ]},
        known[1],
    ]);
    b.doc["animations"][2]
        .as_object_mut()
        .expect("object")
        .remove("name");
    let model = parse(&b);
    assert_eq!((model.skins.len(), model.instances[0].skin), (1, Some(0)));
    let names: Vec<_> = model.clips.iter().map(|clip| clip.name.as_str()).collect();
    assert_eq!(names, ["animation 2"]);

    b.doc["animations"] = json!({"not": "a list"});
    assert!(parse(&b).clips.is_empty());
}

#[test]
fn bad_skins() {
    let skin =
        |key: &'static str, value: Value| move |b: &mut Builder| b.doc["skins"][0][key] = value;
    refused(|b| b.doc["nodes"][2]["skin"] = json!(9), "skin 9");
    refused(skin("joints", json!([])), "no joints");
    refused(skin("joints", json!([1, 77])), "node 77");
    refused(skin("joints", json!([1])), "joint 1 of a skin with 1");
    refused(skin("joints", json!([1, 0, 1])), "only 2 inverse bind");
    refused(skin("joints", json!(vec![1; 1025])), "too many joints");
    refused(
        |b| b.doc["scenes"][0]["nodes"] = json!([2]),
        "not in the scene",
    );
    refused(
        |b| {
            let zeros = b.accessor(&[0; 128], F32, "MAT4", 2);
            b.doc["skins"][0]["inverseBindMatrices"] = json!(zeros);
        },
        "inverse bind matrix is not",
    );
    refused(
        |b| {
            let mut values = Mat4::IDENTITY.to_cols_array();
            values[13] = f32::NAN;
            let values = b.accessor(&floats(&[values; 2].concat()), F32, "MAT4", 2);
            b.doc["skins"][0]["inverseBindMatrices"] = json!(values);
        },
        "not a number",
    );
    refused(
        |b| b.doc["nodes"][1]["scale"] = json!([3e38, 3e38, 3e38]),
        "overflow",
    );
    // Few joints, but in too many places.
    refused(
        |b| {
            b.doc["skins"][0]["joints"] = json!(vec![1; 1024]);
            b.doc["skins"][0]
                .as_object_mut()
                .expect("object")
                .remove("inverseBindMatrices");
            for _ in 0..1024 {
                let node = b.push("nodes", json!({"mesh": 0, "skin": 0}));
                b.root(node);
            }
        },
        "too many joints",
    );
}

#[test]
fn bad_weights() {
    let weights = |values: [f32; 4], count: usize| {
        move |b: &mut Builder| {
            let values = b.accessor(&floats(&values.repeat(count)), F32, "VEC4", count);
            attributes(b)["WEIGHTS_0"] = json!(values);
        }
    };
    refused(weights([0.0; 4], 6), "no weight");
    refused(weights([1.5, -0.5, 0.0, 0.0], 6), "negative weight");
    refused(weights([f32::INFINITY, 0.0, 0.0, 0.0], 6), "not a number");
    refused(weights([1.0, 0.0, 0.0, 0.0], 5), "JOINTS_0 has 6");
    refused(
        |b| {
            attributes(b)
                .as_object_mut()
                .expect("object")
                .remove("WEIGHTS_0");
        },
        "no WEIGHTS_0",
    );
}

#[test]
fn bad_animations() {
    let times = |values: [f32; 3]| {
        move |b: &mut Builder| {
            let values = b.accessor(&floats(&values), F32, "SCALAR", 3);
            b.doc["animations"][0]["samplers"][0]["input"] = json!(values);
        }
    };
    refused(times([0.0, 1.0, 1.0]), "do not increase");
    refused(times([0.0, 2.0, 1.0]), "do not increase");
    refused(times([-1.0, 0.0, 1.0]), "negative");
    refused(times([0.0, 1.0, f32::NAN]), "not a number");
    let sampler = |key: &'static str, value: Value| {
        move |b: &mut Builder| b.doc["animations"][1]["samplers"][0][key] = value
    };
    refused(sampler("input", json!(99)), "accessor 99");
    refused(sampler("interpolation", json!("CUBICSPLINE")), "need 6");
    refused(sampler("interpolation", json!("BOUNCE")), "interpolation");
    refused(
        |b| b.doc["animations"][1]["channels"][0]["sampler"] = json!(3),
        "no sampler 3",
    );
    refused(
        |b| {
            let far = b.vec3(&[[f32::INFINITY; 3]; 2]);
            sampler("output", json!(far))(b);
        },
        "not a number",
    );
    refused(
        |b| {
            let clip = b.doc["animations"][1].clone();
            b.doc["animations"] = json!(vec![clip; 257]);
        },
        "256 animations",
    );
}

/// Accessors without data take no space in the file.
#[test]
fn the_total_of_keys_is_limited() {
    refused(
        |b| {
            let count = (1 << 22) + 1;
            let long = json!({"componentType": F32, "type": "SCALAR", "count": count});
            let long = b.push("accessors", long);
            b.doc["animations"][1]["samplers"][0]["input"] = json!(long);
        },
        "too large",
    );
}

#[test]
fn the_fingerprint_follows_the_skeleton() {
    let model = parse(&bent());
    let changed = |change: fn(&mut Model)| {
        let mut other = model.clone();
        change(&mut other);
        other.fingerprint() != model.fingerprint()
    };
    assert!(changed(|m| m.instances[0].skin = None), "skin");
    assert!(changed(|m| m.primitives[0].influences[0].joints[3] = 1));
    assert!(changed(|m| m.primitives[0].influences[0].weights[0] = 0.5));
    assert!(changed(|m| m.nodes[1].rest.scale.x = 2.0), "rest");
    assert!(changed(|m| m.nodes[2].parent = Some(0)), "parent");
    assert!(changed(|m| m.skins[0].joints.swap(0, 1)), "joints");
    assert!(changed(|m| m.skins[0].inverse_binds[1].w_axis.x = 1.0));
    assert!(changed(|m| m.clips[0].channels[0].times[1] = 0.6), "time");
    assert!(changed(|m| m.clips[0].channels[0].steps = true), "steps");
    assert!(!changed(|m| m.clips[0].name = "other".into()), "name");
}
