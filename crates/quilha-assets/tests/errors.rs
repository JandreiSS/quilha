mod common;

use std::path::Path;

use common::*;
use image::ImageFormat;
use quilha_assets::{AssetError, load_gltf, parse_gltf};
use serde_json::{Value, json};

/// The textured triangle after `change`, which must fail.
fn broken(change: impl FnOnce(&mut Builder)) -> AssetError {
    let mut b = textured();
    change(&mut b);
    parse_gltf(&b.glb(), None).expect_err("must not load")
}

fn set(pointer: &str, value: Value) -> impl FnOnce(&mut Builder) {
    let (parent, key) = pointer.rsplit_once('/').expect("pointer");
    let (parent, key) = (parent.to_owned(), key.to_owned());
    move |b| {
        let parent = b.doc.pointer_mut(&parent).expect("exists");
        match parent {
            Value::Array(list) => list[key.parse::<usize>().expect("index")] = value,
            other => other[key] = value,
        }
    }
}

#[track_caller]
fn check(error: AssetError, variant: &str, text: &str) {
    let found = match error {
        AssetError::Read { .. } => "read",
        AssetError::Malformed { .. } => "malformed",
        AssetError::Unsupported { .. } => "unsupported",
        AssetError::Image { .. } => "image",
    };
    let message = error.to_string();
    assert_eq!(found, variant, "{message}");
    assert!(message.contains(text), "`{text}` not in: {message}");
    assert!(message.len() < 800, "{message}");
}

#[test]
fn unreadable() {
    let error = load_gltf(Path::new("no/such/model.glb")).expect_err("missing");
    check(error, "read", "no/such/model.glb");
    let error = load_gltf(&std::env::temp_dir()).expect_err("a folder");
    check(error, "read", "regular file");
    check(
        broken(set("/images/0", json!({"uri": "x.png"}))),
        "unsupported",
        "without a base folder",
    );
}

#[test]
fn foreign_uris() {
    for uri in [
        "http://example.com/a.png",
        "https://example.com/a.png",
        "file:///a.png",
        "/etc/a.png",
        "%2Fetc/a.png",
        "C:/a.png",
        "\\\\server\\a.png",
    ] {
        let mut b = textured();
        b.doc["images"] = json!([{"uri": uri}]);
        let error = parse_gltf(&b.glb(), Some(Path::new("."))).expect_err("rejected");
        check(error, "unsupported", "relative path");
    }
}

#[test]
fn unsupported_features() {
    for (name, fix) in [
        ("KHR_draco_mesh_compression", "without compression"),
        ("KHR_texture_basisu", "PNG or JPEG"),
        ("VENDOR_unknown", "without that feature"),
    ] {
        let error = broken(|b| b.doc["extensionsRequired"] = json!([name]));
        assert!(error.to_string().contains(name));
        check(error, "unsupported", fix);
    }
    for mode in [0, 1, 2, 3] {
        check(
            broken(set("/meshes/0/primitives/0/mode", json!(mode))),
            "unsupported",
            "only triangles",
        );
    }
    check(
        broken(set("/materials/0/normalTexture/texCoord", json!(1))),
        "unsupported",
        "one UV map",
    );
    check(
        broken(set("/asset/version", json!("1.0"))),
        "unsupported",
        "glTF 2.0",
    );
    check(
        broken(set("/textures/0", json!({}))),
        "unsupported",
        "no PNG or JPEG",
    );
    // Ignored, not an error, when only listed as used.
    let mut b = textured();
    b.doc["extensionsUsed"] = json!(["VENDOR_unknown"]);
    assert!(parse_gltf(&b.glb(), None).is_ok());
}

#[test]
fn bad_images() {
    let gif = data_uri("image/png", b"GIF89a\x01\x00\x01\x00");
    check(
        broken(set("/images/0", json!({"uri": gif}))),
        "image",
        "neither PNG nor JPEG",
    );
    let png = picture(ImageFormat::Png);
    let cut = data_uri("image/png", &png[..png.len() / 2]);
    check(
        broken(set("/images/0", json!({"uri": cut}))),
        "image",
        "PNG or JPEG",
    );
    // A PNG that claims to be enormous must be refused before decoding.
    let mut huge = png.clone();
    huge[16..20].copy_from_slice(&100_000u32.to_be_bytes());
    let huge = data_uri("image/png", &huge);
    check(
        broken(set("/images/0", json!({"uri": huge}))),
        "image",
        "image 0",
    );
}

#[test]
fn bad_buffers_and_accessors() {
    let m = "malformed";
    check(
        parse_gltf(&textured().gltf_with_uri("data:;base64,AAAA"), None).expect_err("short"),
        m,
        "truncated",
    );
    check(
        parse_gltf(&textured().gltf_with_uri("data:;base64,!!!"), None).expect_err("bad"),
        m,
        "invalid base64",
    );
    check(
        broken(set("/bufferViews/0/byteLength", json!(100_000))),
        m,
        "outside its buffer",
    );
    check(
        broken(set("/bufferViews/0/byteOffset", json!(u64::MAX))),
        m,
        "buffer",
    );
    check(
        broken(set("/bufferViews/0/byteStride", json!(4))),
        m,
        "stride",
    );
    check(
        broken(set("/bufferViews/0/byteStride", json!(u64::MAX))),
        m,
        "outside its buffer view",
    );
    check(
        broken(set("/accessors/0/byteOffset", json!(4))),
        m,
        "outside its buffer view",
    );
    check(broken(set("/accessors/0/count", json!(0))), m, "empty");
    check(
        broken(set("/accessors/0/count", json!(4))),
        m,
        "outside its buffer view",
    );
    check(
        broken(set("/accessors/0/count", json!(u64::MAX))),
        "unsupported",
        "too large",
    );
    check(
        broken(set("/accessors/0/componentType", json!(U16))),
        m,
        "not allowed",
    );
    check(
        broken(set("/accessors/2/type", json!("VEC3"))),
        m,
        "not allowed",
    );
    check(
        broken(set("/accessors/3/componentType", json!(F32))),
        m,
        "not allowed",
    );
    check(
        broken(set("/accessors/1/count", json!(2))),
        m,
        "POSITION has 3",
    );
    check(
        broken(|b| {
            let short = b.indices(&[0, 1, 3], U16);
            b.doc["meshes"][0]["primitives"][0]["indices"] = json!(short);
        }),
        m,
        "out of range",
    );
    check(
        broken(|b| {
            let two = b.indices(&[0, 1], U16);
            b.doc["meshes"][0]["primitives"][0]["indices"] = json!(two);
        }),
        m,
        "multiple of 3",
    );
    check(
        broken(|b| {
            let nan = b.vec3(&[[f32::NAN; 3]; 3]);
            b.doc["meshes"][0]["primitives"][0]["attributes"]["POSITION"] = json!(nan);
        }),
        m,
        "position",
    );
}

#[test]
fn bad_references() {
    for pointer in [
        "/scene",
        "/scenes/0/nodes/0",
        "/nodes/0/mesh",
        "/meshes/0/primitives/0/attributes/POSITION",
        "/meshes/0/primitives/0/indices",
        "/meshes/0/primitives/0/material",
        "/accessors/0/bufferView",
        "/bufferViews/0/buffer",
        "/materials/0/emissiveTexture/index",
        "/textures/0/source",
        "/textures/0/sampler",
        "/images/0/bufferView",
    ] {
        check(broken(set(pointer, json!(99))), "malformed", "99");
    }
}

#[test]
fn bad_hierarchies_and_transforms() {
    let m = "malformed";
    check(broken(set("/nodes/0/children", json!([0]))), m, "cycle");
    check(
        broken(set("/scenes/0/nodes", json!([0, 0]))),
        m,
        "reached twice",
    );
    check(
        broken(|b| {
            b.doc["nodes"] = json!([{"children": [2]}, {"children": [2]}, {"mesh": 0}]);
            b.doc["scenes"][0]["nodes"] = json!([0, 1]);
        }),
        m,
        "two parents",
    );
    check(
        broken(|b| {
            b.doc["nodes"] = json!([{"mesh": 0}, {"children": [2]}, {"children": [1]}]);
            b.doc.as_object_mut().expect("object").remove("scenes");
            b.doc.as_object_mut().expect("object").remove("scene");
        }),
        m,
        "cycle",
    );
    check(
        broken(set("/nodes/0/scale", json!([1e39, 1, 1]))),
        m,
        "transform",
    );
    check(
        broken(set(
            "/nodes/0/matrix",
            json!([1, 0, 0, 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]),
        )),
        m,
        "affine",
    );
    check(
        broken(|b| {
            let far = b.vec3(&[[3e38, 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
            b.doc["meshes"][0]["primitives"][0]["attributes"]["POSITION"] = json!(far);
            b.doc["nodes"][0]["scale"] = json!([2, 2, 2]);
        }),
        m,
        "overflows",
    );
}

#[test]
fn bad_containers() {
    check(
        parse_gltf(b"hello", None).expect_err("text"),
        "malformed",
        "bad JSON",
    );
    for length in [0u32, 4, 11] {
        let mut bytes = textured().glb();
        bytes[8..12].copy_from_slice(&length.to_le_bytes());
        check(
            parse_gltf(&bytes, None).expect_err("length"),
            "malformed",
            "GLB",
        );
    }
    let huge = format!("{{\"asset\":{{\"version\":\"{}\"}}}}", "9".repeat(10_000));
    check(
        parse_gltf(huge.as_bytes(), None).expect_err("version"),
        "unsupported",
        "...",
    );
}

#[test]
fn many_primitives_sharing_a_large_accessor_are_bounded() {
    let mut b = Builder::new();
    // 6 million zero vertices: within one accessor's limit, not three times.
    let positions = b.push(
        "accessors",
        json!({"componentType": F32, "type": "VEC3", "count": 6_000_000}),
    );
    let normals = positions;
    let indices = b.indices(&[0, 1, 2], U16);
    let primitive = json!({
        "attributes": {"POSITION": positions, "NORMAL": normals}, "indices": indices,
    });
    let mesh = b.push("meshes", json!({"primitives": vec![primitive; 3]}));
    let node = b.push("nodes", json!({"mesh": mesh}));
    b.root(node);
    check(
        parse_gltf(&b.glb(), None).expect_err("budget"),
        "unsupported",
        "too large",
    );
}
