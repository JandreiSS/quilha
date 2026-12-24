mod common;

use std::path::Path;

use common::*;
use image::ImageFormat;
use quilha_assets::{Filter, Model, Vec2, Vec3, Vec4, Wrap, load_gltf, parse_gltf};
use serde_json::json;

fn parse(bytes: &[u8]) -> Model {
    parse_gltf(bytes, None).expect("the fixture loads")
}

fn close(a: Vec3, b: Vec3) {
    assert!(a.abs_diff_eq(b, 1e-5), "{a} != {b}");
}

/// Face normal of each triangle, from the winding.
fn faces(model: &Model) -> Vec<Vec3> {
    let p = &model.primitives[0];
    p.indices
        .chunks(3)
        .map(|t| {
            let [a, b, c] = [0, 1, 2].map(|i| p.positions[t[i] as usize]);
            (b - a).cross(c - a).normalize_or_zero()
        })
        .collect()
}

#[test]
fn hierarchy_flattens_to_world_transforms() {
    let mut b = Builder::new();
    let positions = b.vec3(&TRIANGLE);
    let mesh = b.push(
        "meshes",
        json!({"name": "shape", "primitives": [{"attributes": {"POSITION": positions}}]}),
    );
    let half = std::f32::consts::FRAC_1_SQRT_2;
    b.push("nodes", json!({"translation": [1, 2, 3], "children": [1]}));
    // 90 degrees around Z, then twice the size.
    b.push(
        "nodes",
        json!({"rotation": [0, 0, half, half], "scale": [2, 2, 2], "children": [2]}),
    );
    b.push(
        "nodes",
        json!({"name": "leaf", "translation": [1, 0, 0], "mesh": mesh}),
    );
    b.push(
        "nodes",
        json!({"matrix": [1,0,0,0, 0,1,0,0, 0,0,1,0, -5,0,0,1], "mesh": mesh}),
    );
    b.root(0);
    b.root(3);
    let model = parse(&b.glb());

    assert_eq!(model.primitives.len(), 1, "a mesh used twice is shared");
    assert_eq!(model.instances.len(), 2);
    let leaf = &model.instances[0];
    assert_eq!(leaf.name.as_deref(), Some("leaf"));
    assert_eq!(model.instances[1].name.as_deref(), Some("shape"));
    // (1,0,0) -> +1 in x = (2,0,0) -> (0,4,0) -> (1,6,3)
    close(
        leaf.transform.transform_point3(Vec3::X),
        Vec3::new(1.0, 6.0, 3.0),
    );
    let (lo, hi) = model.bounds().expect("has instances");
    close(lo, Vec3::new(-5.0, 0.0, 0.0));
    close(hi, Vec3::new(1.0, 6.0, 3.0));
}

#[test]
fn scene_choice() {
    let mut b = Builder::new();
    let positions = b.vec3(&TRIANGLE);
    b.place(json!({"attributes": {"POSITION": positions}}));
    b.push("nodes", json!({"mesh": 0}));
    b.doc["scenes"] = json!([{"nodes": [0]}, {"nodes": [0, 1]}]);
    b.doc["scene"] = json!(1);
    assert_eq!(parse(&b.glb()).instances.len(), 2);
    b.doc.as_object_mut().expect("object").remove("scene");
    assert_eq!(parse(&b.glb()).instances.len(), 1);
    b.doc.as_object_mut().expect("object").remove("scenes");
    assert_eq!(parse(&b.glb()).instances.len(), 2);
}

#[test]
fn glb_with_embedded_image_and_material() {
    let model = parse(&textured().glb());
    assert_eq!(model.images.len(), 1);
    assert_eq!(model.images[0].dimensions(), (2, 3));
    assert_eq!(model.images[0].get_pixel(1, 2).0, [200, 180, 7, 255]);
    assert_eq!(model.textures.len(), 1);
    let t = model.textures[0];
    assert_eq!(
        (t.image, t.wrap_u, t.wrap_v, t.filter),
        (0, Wrap::Clamp, Wrap::Mirror, Filter::Nearest)
    );
    assert_eq!(model.materials.len(), 1, "no default material is added");
    let m = &model.materials[0];
    assert_eq!(m.name.as_deref(), Some("painted"));
    assert_eq!(m.base_color, Vec4::new(0.5, 0.25, 1.0, 0.75));
    assert_eq!((m.metallic, m.roughness, m.normal_scale), (0.25, 0.5, 0.5));
    assert_eq!(m.emissive, Vec3::new(1.0, 0.5, 0.0));
    assert_eq!(
        [
            m.base_color_texture,
            m.metallic_roughness_texture,
            m.normal_texture,
            m.emissive_texture
        ],
        [Some(0); 4]
    );
    assert_eq!((m.alpha_cutoff, m.double_sided), (Some(0.25), true));
    assert_eq!(model.primitives[0].normals, vec![Vec3::Z; 3]);
    assert_eq!(model.primitives[0].uvs[2], Vec2::new(0.0, 1.0));
}

#[test]
fn default_material_and_sampler() {
    let mut b = textured();
    b.doc["textures"] = json!([{"source": 0}]);
    b.doc["materials"][0]["alphaMode"] = json!("BLEND");
    let positions = b.vec3(&TRIANGLE);
    b.place(json!({"attributes": {"POSITION": positions}}));
    let model = parse(&b.glb());
    let t = model.textures[0];
    assert_eq!(
        (t.wrap_u, t.wrap_v, t.filter),
        (Wrap::Repeat, Wrap::Repeat, Filter::Linear)
    );
    assert_eq!(model.materials[0].alpha_cutoff, None);
    assert_eq!(model.materials.len(), 2);
    assert_eq!(model.instances[1].material, 1);
    let m = &model.materials[1];
    assert_eq!(m.base_color, Vec4::ONE);
    assert_eq!((m.metallic, m.roughness), (1.0, 1.0));
}

#[test]
fn data_uris() {
    let mut b = textured();
    let jpeg = picture(ImageFormat::Jpeg);
    // The media type is wrong on purpose: the bytes decide.
    b.doc["images"] = json!([{"uri": data_uri("image/png", &jpeg)}]);
    for bytes in [b.gltf(), b.document().to_string().into_bytes()] {
        let model = parse(&bytes);
        assert_eq!(model.images[0].dimensions(), (2, 3));
        assert_eq!(model.primitives[0].positions[1], Vec3::X);
    }
}

#[test]
fn external_files() {
    let dir = std::env::temp_dir().join(format!("quilha assets test {}", std::process::id()));
    std::fs::create_dir_all(dir.join("some textures")).expect("temp dir");
    let mut b = textured();
    b.doc["images"] = json!([{"uri": "some%20textures/a%20picture.png"}]);
    let path = dir.join("a model.gltf");
    std::fs::write(&path, b.gltf_with_uri("vertex%20data.bin")).expect("write");
    std::fs::write(dir.join("vertex data.bin"), &b.bin).expect("write");
    std::fs::write(
        dir.join("some textures/a picture.png"),
        picture(ImageFormat::Png),
    )
    .expect("write");

    let model = load_gltf(&path).expect("loads");
    assert_eq!(model.images[0].dimensions(), (2, 3));
    let bytes = std::fs::read(&path).expect("read");
    assert_eq!(parse_gltf(&bytes, Some(&dir)).expect("parses"), model);

    std::fs::remove_file(dir.join("vertex data.bin")).expect("remove");
    let message = load_gltf(&path).expect_err("missing buffer").to_string();
    assert!(message.contains("a model.gltf"), "{message}");
    assert!(message.contains("vertex data.bin"), "{message}");
    std::fs::remove_dir_all(dir).expect("clean up");
}

#[test]
fn strips_and_fans_keep_the_winding() {
    let strip = [
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [1., 1., 0.],
        [0., 2., 0.],
    ];
    let fan = [
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
        [-1., 1., 0.],
    ];
    for (mode, vertices) in [(5, strip), (6, fan)] {
        for indexed in [false, true] {
            let mut b = Builder::new();
            let positions = b.vec3(&vertices);
            let normals = b.vec3(&[[0.0, 0.0, 1.0]; 5]);
            let mut primitive = json!({
                "attributes": {"POSITION": positions, "NORMAL": normals}, "mode": mode,
            });
            if indexed {
                primitive["indices"] = json!(b.indices(&[0, 1, 2, 3, 4], U8));
            }
            b.place(primitive);
            let model = parse(&b.glb());
            assert_eq!(model.primitives[0].indices.len(), 9);
            assert_eq!(faces(&model), vec![Vec3::Z; 3], "mode {mode}");
        }
    }
}

#[test]
fn index_widths() {
    for component in [U8, U16, U32] {
        let mut b = Builder::new();
        let positions = b.vec3(&TRIANGLE);
        let normals = b.vec3(&[[0.0, 0.0, 1.0]; 3]);
        let indices = b.indices(&[2, 0, 1], component);
        b.place(json!({
            "attributes": {"POSITION": positions, "NORMAL": normals}, "indices": indices,
        }));
        assert_eq!(parse(&b.glb()).primitives[0].indices, [2, 0, 1]);
    }
}

#[test]
fn interleaved_stride_and_normalized_uvs() {
    for (component, max) in [(U8, 255u32), (U16, 65535)] {
        let width = if component == U8 { 1 } else { 2 };
        let mut bytes = Vec::new();
        for (i, p) in TRIANGLE.iter().enumerate() {
            bytes.extend(floats(p));
            for v in [i as u32 * max / 2, max] {
                bytes.extend(&v.to_le_bytes()[..width]);
            }
            bytes.resize((i + 1) * 20, 0xAA);
        }
        // The last element does not need the padding after it.
        bytes.truncate(2 * 20 + 12 + 2 * width);
        let mut b = Builder::new();
        let view = b.view(&bytes, Some(20));
        let positions = b.push(
            "accessors",
            json!({"bufferView": view, "componentType": F32, "type": "VEC3", "count": 3}),
        );
        let uvs = b.push(
            "accessors",
            json!({"bufferView": view, "byteOffset": 12, "componentType": component,
                "normalized": true, "type": "VEC2", "count": 3}),
        );
        b.place(json!({"attributes": {"POSITION": positions, "TEXCOORD_0": uvs}}));
        let primitive = &parse(&b.glb()).primitives[0];
        assert_eq!(primitive.positions, TRIANGLE.map(Vec3::from));
        assert_eq!(primitive.uvs[0], Vec2::new(0.0, 1.0));
        assert!((primitive.uvs[1].x - 0.5).abs() < 0.01);
        assert_eq!(primitive.uvs[2], Vec2::new(1.0, 1.0));
    }
}

#[test]
fn flat_normals_unshare_vertices() {
    let mut b = Builder::new();
    let positions = b.vec3(&[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
    // Two faces sharing an edge, and one degenerate triangle.
    let indices = b.indices(&[0, 1, 2, 0, 3, 1, 1, 1, 1], U16);
    b.place(json!({"attributes": {"POSITION": positions}, "indices": indices}));
    let primitive = &parse(&b.glb()).primitives[0];
    assert_eq!(primitive.positions.len(), 9);
    assert_eq!(primitive.uvs, vec![Vec2::ZERO; 9]);
    assert_eq!(primitive.indices, (0..9).collect::<Vec<_>>());
    assert_eq!(primitive.normals[..3], [Vec3::Z; 3]);
    assert_eq!(primitive.normals[3..6], [Vec3::Y; 3]);
    assert!(primitive.normals.iter().all(|n| n.is_normalized()));
}

#[test]
fn file_normals_are_normalized() {
    let mut b = Builder::new();
    let positions = b.vec3(&TRIANGLE);
    let normals = b.vec3(&[[3e38, 0.0, 0.0], [0.0; 3], [f32::NAN, 0.0, 0.0]]);
    b.place(json!({"attributes": {"POSITION": positions, "NORMAL": normals}}));
    let primitive = &parse(&b.glb()).primitives[0];
    assert_eq!(primitive.normals, [Vec3::X, Vec3::Y, Vec3::Y]);
}

#[test]
fn mirrored_scale_is_kept_in_the_transform() {
    let mut b = Builder::new();
    let positions = b.vec3(&TRIANGLE);
    let indices = b.indices(&[0, 1, 2], U16);
    let node = b.place(json!({"attributes": {"POSITION": positions}, "indices": indices}));
    b.doc["nodes"][node]["scale"] = json!([-1, 1, 1]);
    let model = parse(&b.glb());
    assert!(model.instances[0].transform.determinant() < 0.0);
    assert_eq!(faces(&model), [Vec3::Z], "local winding is untouched");
    close(model.bounds().expect("bounds").0, Vec3::new(-1.0, 0.0, 0.0));
}

#[test]
fn sparse_and_viewless_accessors() {
    let mut b = Builder::new();
    let indices = b.view(&[1, 0, 2, 0], None);
    let values = b.view(&floats(&[5.0, 0.0, 0.0, 0.0, 6.0, 0.0]), None);
    let positions = b.push(
        "accessors",
        json!({"componentType": F32, "type": "VEC3", "count": 3, "sparse": {
            "count": 2,
            "indices": {"bufferView": indices, "componentType": U16},
            "values": {"bufferView": values},
        }}),
    );
    let normals = b.push(
        "accessors",
        json!({"componentType": F32, "type": "VEC3", "count": 3}),
    );
    b.place(json!({"attributes": {"POSITION": positions, "NORMAL": normals}}));
    let primitive = &parse(&b.glb()).primitives[0];
    assert_eq!(
        primitive.positions,
        [
            Vec3::ZERO,
            Vec3::new(5.0, 0.0, 0.0),
            Vec3::new(0.0, 6.0, 0.0)
        ]
    );
    assert_eq!(primitive.normals, [Vec3::Y; 3]);
}

#[test]
fn very_deep_hierarchy() {
    let mut b = Builder::new();
    let positions = b.vec3(&TRIANGLE);
    let mesh = b.push(
        "meshes",
        json!({"primitives": [{"attributes": {"POSITION": positions}}]}),
    );
    let depth = 100_000;
    let nodes: Vec<_> = (0..depth)
        .map(|i| {
            if i + 1 < depth {
                json!({"children": [i + 1], "translation": [1, 0, 0]})
            } else {
                json!({"mesh": mesh})
            }
        })
        .collect();
    b.doc["nodes"] = nodes.into();
    b.root(0);
    let model = parse(&b.glb());
    close(
        model.instances[0].transform.transform_point3(Vec3::ZERO),
        Vec3::new((depth - 1) as f32, 0.0, 0.0),
    );
}

/// The specification allows any JSON value there, not only objects.
#[test]
fn application_data_can_be_anything() {
    let mut b = Builder::new();
    let positions = b.vec3(&TRIANGLE);
    let mesh = b.push(
        "meshes",
        json!({"extras": 5, "primitives": [{"attributes": {"POSITION": positions}}]}),
    );
    let node = b.push("nodes", json!({"mesh": mesh, "extras": ["a", null]}));
    b.root(node);
    assert_eq!(parse(&b.glb()).instances.len(), 1);
}

/// Blender does this for every file with a light.
#[test]
fn required_extensions_that_only_change_the_look_are_ignored() {
    let file = |extension: &str| {
        let document = json!({
            "asset": {"version": "2.0"},
            "extensionsUsed": [extension], "extensionsRequired": [extension],
        });
        parse_gltf(document.to_string().as_bytes(), None)
    };
    assert!(file("KHR_lights_punctual").is_ok());
    assert!(file("KHR_materials_ior").is_ok());
    assert!(file("KHR_materials_pbrSpecularGlossiness").is_err());
    assert!(file("KHR_texture_transform").is_err());
}

/// Common when a mesh is split by material.
#[test]
fn primitives_keep_only_the_vertices_they_use() {
    let mut b = Builder::new();
    let positions: Vec<_> = (0..6).map(|i| [i as f32, (i % 2) as f32, 0.0]).collect();
    let positions = b.vec3(&positions);
    let normals = b.vec3(&[[0.0, 0.0, 1.0]; 6]);
    let mut primitives = Vec::new();
    for corners in [[0, 1, 2], [5, 3, 4]] {
        primitives.push(json!({
            "attributes": {"POSITION": positions, "NORMAL": normals},
            "indices": b.indices(&corners, U16),
        }));
    }
    let mesh = b.push("meshes", json!({"primitives": primitives}));
    let node = b.push("nodes", json!({"mesh": mesh}));
    b.root(node);
    let model = parse(&b.glb());
    let second = &model.primitives[1];
    let x: Vec<_> = second.positions.iter().map(|p| p.x).collect();
    assert_eq!(x, [3.0, 4.0, 5.0]);
    assert_eq!(second.indices, [2, 0, 1]);
    assert_eq!((second.normals.len(), second.uvs.len()), (3, 3));
}

/// Valid parts that are not used must not spoil the rest of the file.
#[test]
fn ignored_parts_do_not_refuse_the_file() {
    let mut b = textured();
    b.doc["animations"] = json!([{
        "channels": [{"sampler": 0, "target": {"path": "pointer", "extensions": {}}}],
        "samplers": [],
    }]);
    b.push("scenes", json!({"name": "empty"}));
    b.push(
        "materials",
        json!({"emissiveTexture": {"index": 99, "texCoord": 1}}),
    );
    b.doc["materials"][0]["normalTexture"]["texCoord"] = json!(1);
    let model = parse(&b.glb());
    assert_eq!(model.instances.len(), 1);
    assert_eq!(model.materials.len(), 1);
    assert_eq!(model.materials[0].normal_texture, None);
    assert!(model.materials[0].base_color_texture.is_some());
}

#[test]
fn the_fingerprint_of_a_file_is_fixed() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/model/assets/boat.glb");
    let boat = load_gltf(&path).expect("the demo boat loads");
    assert_eq!(boat.fingerprint(), 0xd8dd_7fd2_39b8_a636);
}

#[test]
fn the_fingerprint_follows_the_content() {
    let model = parse(&textured().glb());
    let number = model.fingerprint();
    let changed = |change: fn(&mut Model)| {
        let mut other = model.clone();
        change(&mut other);
        other.fingerprint() != number
    };
    assert!(changed(|m| m.primitives[0].positions[0].x += 0.5), "vertex");
    assert!(
        changed(|m| m.images[0].get_pixel_mut(1, 2).0[3] ^= 1),
        "texel"
    );
    assert!(changed(|m| m.materials[0].roughness *= 0.5), "material");
    assert!(
        changed(|m| m.instances[0].transform.w_axis.y += 1.0),
        "place"
    );
    assert!(!changed(|m| m.materials[0].name = Some("other".into())));
}

/// The second float of a pair holds the top bit of its word, and a product only
/// carries upwards: two signs flipped there must not cancel out.
#[test]
fn flipped_signs_do_not_cancel_in_the_fingerprint() {
    let mut model = parse(&textured().glb());
    let number = |model: &mut Model, v: f32| {
        for uv in &mut model.primitives[0].uvs[..2] {
            uv.y = v;
        }
        model.fingerprint()
    };
    assert_ne!(number(&mut model, 1.0), number(&mut model, -1.0));
}
