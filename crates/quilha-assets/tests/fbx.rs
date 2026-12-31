//! An FBX as other programs write it: centimeters, `+Z` up, pre-rotated bones,
//! one of them with a scale, a mesh with a skin and a clip. It is text, so that
//! it can be read here.
#![cfg(feature = "fbx")]

use std::path::PathBuf;

use quilha_assets::{
    AssetError, Bones, HumanBone, Mat4, Model, Placement, Quat, Vec3, adapt, bones_path,
    load_model, load_motion, parse_fbx, parse_gltf, write_model,
};

const HIPS: Vec3 = Vec3::new(10.0, 0.0, 100.0);
const HIPS_TURN: Vec3 = Vec3::new(90.0, 0.0, 30.0);
const HIPS_SCALE: f32 = 2.0;
const SPINE: Vec3 = Vec3::new(5.0, 20.0, 0.0);
const SPINE_TURN: Vec3 = Vec3::new(0.0, 40.0, 0.0);
/// Where the mesh is.
const MESH: Vec3 = Vec3::new(0.0, 0.0, 50.0);
const VERTICES: [Vec3; 4] = [
    Vec3::new(0.0, 0.0, 0.0),
    Vec3::new(30.0, 0.0, 0.0),
    Vec3::new(30.0, 0.0, 90.0),
    Vec3::new(0.0, 10.0, 90.0),
];
/// How much the spine turns around its own Z, from the start to the end.
const SWING: f32 = 80.0;
const SECOND: u64 = 46_186_158_000;

/// The angles of FBX: X first, then Y, then Z.
fn turn(degrees: Vec3) -> Mat4 {
    let [x, y, z] = degrees.to_array().map(f32::to_radians);
    Mat4::from_rotation_z(z) * Mat4::from_rotation_y(y) * Mat4::from_rotation_x(x)
}

/// Of both bones, in the units and axes of the file.
fn bones_at(angle: f32) -> [Mat4; 2] {
    let hips = Mat4::from_translation(HIPS) * turn(HIPS_TURN) * Mat4::from_scale(Vec3::splat(2.0));
    let spine = Mat4::from_translation(SPINE)
        * turn(SPINE_TURN)
        * Mat4::from_rotation_z(angle.to_radians());
    [hips, hips * spine]
}

fn matrix(matrix: Mat4) -> String {
    let parts = matrix.to_cols_array().map(|part| part.to_string());
    format!("*16 {{ a: {} }}", parts.join(","))
}

fn bone(id: u32, name: &str, at: Vec3, pre: Vec3, scale: f32) -> String {
    format!(
        r#"Model: {id}, "Model::{name}", "LimbNode" {{
            Version: 232
            Properties70: {{
                P: "RotationActive", "bool", "", "",1
                P: "InheritType", "enum", "", "",1
                P: "PreRotation", "Vector3D", "Vector", "",{},{},{}
                P: "Lcl Translation", "Lcl Translation", "", "A",{},{},{}
                P: "Lcl Scaling", "Lcl Scaling", "", "A",{scale},{scale},{scale}
            }}
        }}
        "#,
        pre.x, pre.y, pre.z, at.x, at.y, at.z
    )
}

/// Without `body`, there is only the skeleton and the clip, as Mixamo gives it.
fn file(body: bool) -> String {
    let [hips, spine] = bones_at(0.0);
    let mesh = Mat4::from_translation(MESH);
    let points = VERTICES.map(|v| format!("{},{},{}", v.x, v.y, v.z));
    let mut objects = [
        bone(1, "mixamorig:Hips", HIPS, HIPS_TURN, HIPS_SCALE),
        bone(2, "mixamorig:Spine", SPINE, SPINE_TURN, 1.0),
        format!(
            r#"AnimationStack: 20, "AnimStack::mixamo.com", "" {{
            Properties70: {{
                P: "LocalStop", "KTime", "Time", "",{SECOND}
                P: "ReferenceStop", "KTime", "Time", "",{SECOND}
            }}
        }}
        AnimationLayer: 21, "AnimLayer::BaseLayer", "" {{ }}
        AnimationCurveNode: 22, "AnimCurveNode::R", "" {{
            Properties70: {{
                P: "d|X", "Number", "", "A",0
                P: "d|Y", "Number", "", "A",0
                P: "d|Z", "Number", "", "A",0
            }}
        }}
        AnimationCurve: 23, "AnimCurve::", "" {{
            Default: 0
            KeyVer: 4008
            KeyTime: *2 {{ a: 0,{SECOND} }}
            KeyValueFloat: *2 {{ a: 0,{SWING} }}
            KeyAttrFlags: *1 {{ a: 4 }}
            KeyAttrDataFloat: *4 {{ a: 0,0,0,0 }}
            KeyAttrRefCount: *1 {{ a: 2 }}
        }}
        "#
        ),
    ]
    .concat();
    let mut links = r#"C: "OO",1,0
        C: "OO",2,1
        C: "OO",21,20
        C: "OO",22,21
        C: "OP",22,2, "Lcl Rotation"
        C: "OP",23,22, "d|Z"
        "#
    .to_owned();
    if body {
        objects += &format!(
            r#"Geometry: 10, "Geometry::Coat", "Mesh" {{
            Vertices: *12 {{ a: {} }}
            PolygonVertexIndex: *4 {{ a: 0,1,2,-4 }}
            GeometryVersion: 124
            LayerElementUV: 0 {{
                Version: 101
                Name: "UVMap"
                MappingInformationType: "ByPolygonVertex"
                ReferenceInformationType: "Direct"
                UV: *8 {{ a: 0,0,1,0,1,1,0,0.75 }}
            }}
            Layer: 0 {{
                Version: 100
                LayerElement: {{ Type: "LayerElementUV" TypedIndex: 0 }}
            }}
        }}
        Model: 11, "Model::Coat", "Mesh" {{
            Version: 232
            Properties70: {{
                P: "Lcl Translation", "Lcl Translation", "", "A",{},{},{}
            }}
        }}
        Material: 12, "Material::Wool", "" {{
            Version: 102
            ShadingModel: "phong"
            Properties70: {{
                P: "DiffuseColor", "Color", "", "A",0.5,0.25,0.1
            }}
        }}
        Deformer: 30, "Deformer::", "Skin" {{ Version: 101 }}
        Deformer: 31, "SubDeformer::", "Cluster" {{
            Version: 100
            Indexes: *3 {{ a: 0,1,2 }}
            Weights: *3 {{ a: 1,1,0.25 }}
            Transform: {}
            TransformLink: {}
        }}
        Deformer: 32, "SubDeformer::", "Cluster" {{
            Version: 100
            Indexes: *2 {{ a: 2,3 }}
            Weights: *2 {{ a: 0.75,1 }}
            Transform: {}
            TransformLink: {}
        }}
        "#,
            points.join(","),
            MESH.x,
            MESH.y,
            MESH.z,
            matrix(hips.inverse() * mesh),
            matrix(hips),
            matrix(spine.inverse() * mesh),
            matrix(spine),
        );
        links += r#"C: "OO",11,0
        C: "OO",10,11
        C: "OO",12,11
        C: "OO",30,10
        C: "OO",31,30
        C: "OO",32,30
        C: "OO",1,31
        C: "OO",2,32
        "#;
    }
    format!(
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{
    FBXHeaderVersion: 1003
    FBXVersion: 7400
}}
GlobalSettings: {{
    Version: 1000
    Properties70: {{
        P: "UpAxis", "int", "Integer", "",2
        P: "UpAxisSign", "int", "Integer", "",1
        P: "FrontAxis", "int", "Integer", "",1
        P: "FrontAxisSign", "int", "Integer", "",-1
        P: "CoordAxis", "int", "Integer", "",0
        P: "CoordAxisSign", "int", "Integer", "",1
        P: "UnitScaleFactor", "double", "Number", "",1
    }}
}}
Objects: {{
    {objects}
}}
Connections: {{
    {links}
}}
"#
    )
}

/// Meters, `+Y` up.
fn ours(point: Vec3) -> Vec3 {
    Vec3::new(point.x, point.z, -point.y) / 100.0
}

fn worlds(model: &Model, time: f32) -> Vec<Mat4> {
    let mut places: Vec<Placement> = model.nodes.iter().map(|node| node.rest).collect();
    if let Some(clip) = model.clips.first() {
        clip.apply(&mut places, time);
    }
    let mut worlds: Vec<Mat4> = Vec::new();
    for (node, place) in model.nodes.iter().zip(&places) {
        let above = node.parent.map_or(Mat4::IDENTITY, |parent| worlds[parent]);
        worlds.push(above * place.matrix());
    }
    worlds
}

/// Where the mesh is, by the nodes of the model, in no order.
fn bent(model: &Model, worlds: &[Mat4]) -> Vec<Vec3> {
    let instance = &model.instances[0];
    let skin = &model.skins[instance.skin.expect("the mesh has a skin")];
    let primitive = &model.primitives[instance.primitive];
    let points = primitive.positions.iter().zip(&primitive.influences);
    let points = points.map(|(&point, influence)| {
        let parts = influence.joints.iter().zip(influence.weights);
        parts
            .map(|(&joint, weight)| {
                let joint = usize::from(joint);
                let matrix = worlds[skin.joints[joint]] * skin.inverse_binds[joint];
                matrix.transform_point3(point) * weight
            })
            .sum()
    });
    points.collect()
}

#[track_caller]
fn has_points(found: &[Vec3], expected: &[Vec3]) {
    assert_eq!(found.len(), expected.len());
    for point in expected {
        let near = found.iter().any(|f| f.abs_diff_eq(*point, 1e-4));
        assert!(near, "{point} is not in {found:?}");
    }
}

#[test]
fn a_character_comes_in_as_it_was() {
    let model = parse_fbx(file(true).as_bytes(), None).unwrap();
    let names: Vec<_> = model.nodes.iter().map(|node| node.name.as_str()).collect();
    assert_eq!(names, ["mixamorig:Hips", "mixamorig:Spine"]);
    assert_eq!(model.clips.len(), 1);
    assert_eq!(model.clips[0].name, "mixamo.com");
    assert!((model.clips[0].duration - 1.0).abs() < 1e-4);

    // The file and what `quilha import` makes of it.
    let written = parse_gltf(&write_model(&model).unwrap(), None).unwrap();
    assert_eq!(written.materials, model.materials);
    let mut written = Model {
        nodes: written.nodes,
        ..written
    };
    written.clips = model.clips.clone();
    for model in [&model, &written] {
        for step in 0..=10 {
            let time = step as f32 / 10.0;
            let bones = bones_at(SWING * time);
            let found = worlds(model, time);
            for (found, bone) in found.iter().zip(&bones) {
                let (a, b) = (found.w_axis.truncate(), ours(bone.w_axis.truncate()));
                assert!(a.abs_diff_eq(b, 1e-4), "{a} and {b} at {time}");
            }
            let weights = [[1.0, 0.0], [1.0, 0.0], [0.25, 0.75], [0.0, 1.0]];
            let binds = bones_at(0.0);
            let expected = VERTICES.iter().zip(weights).map(|(&vertex, weights)| {
                let parts = (0..2).map(|bone| {
                    let matrix = bones[bone] * binds[bone].inverse();
                    matrix.transform_point3(vertex + MESH) * weights[bone]
                });
                ours(parts.sum())
            });
            has_points(&bent(model, &found), &expected.collect::<Vec<_>>());
        }
    }

    let primitive = &model.primitives[0];
    assert_eq!(primitive.indices.len(), 6);
    // Measured from the top of the image.
    let top = primitive.uvs.iter().filter(|uv| uv.y == 0.0).count();
    assert_eq!(top, 1);
    let [a, b, c] = [0, 1, 2].map(|i| primitive.positions[primitive.indices[i] as usize]);
    let front = (b - a).cross(c - a).normalize();
    assert!(front.dot(primitive.normals[primitive.indices[0] as usize]) > 0.9);
    let color = model.materials[0].base_color.truncate();
    assert!(color.abs_diff_eq(Vec3::new(0.5, 0.25, 0.1), 1e-5));
}

/// Exporters leave such a bone out of the skin, and the clip still moves it.
#[test]
fn a_bone_without_vertices_stays_in_the_character() {
    let tail = bone(3, "Tail", SPINE, Vec3::ZERO, 1.0);
    let text = file(true)
        .replace(
            "Objects: {",
            &format!(
                r#"Objects: {{ {tail}
        NodeAttribute: 33, "NodeAttribute::Tail", "LimbNode" {{ TypeFlags: "Skeleton" }}
        AnimationCurveNode: 24, "AnimCurveNode::R", "" {{
            Properties70: {{
                P: "d|X", "Number", "", "A",0
                P: "d|Y", "Number", "", "A",0
                P: "d|Z", "Number", "", "A",0
            }}
        }}"#
            ),
        )
        .replace(
            "Connections: {",
            r#"Connections: {
        C: "OO",3,1
        C: "OO",33,3
        C: "OO",24,21
        C: "OP",24,3, "Lcl Rotation"
        C: "OP",23,24, "d|Z""#,
        );
    let folder = folder("fbx-tail");
    let path = folder.join("dragon.fbx");
    std::fs::write(&path, &text).unwrap();
    let set = load_motion(&path).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let tail = set.nodes.iter().position(|node| node.name == "Tail");
    let moved = |node| set.clips[0].channels.iter().any(|c| Some(c.node) == node);
    let found = set.clips[0].channels.iter().map(|c| c.node);
    let found: Vec<_> = found.collect();
    assert!(tail.is_some() && moved(tail), "{tail:?}, {found:?}");

    let model = parse_fbx(text.as_bytes(), None).unwrap();
    let written = parse_gltf(&write_model(&model).unwrap(), None).unwrap();
    assert_eq!(written.nodes.len(), 3);
    assert_eq!(written.skins[0].joints.len(), 2);
    // It has no legs, so this only works on its own skeleton.
    let bones = Bones::recognize(&written.nodes);
    let adapted = adapt(&set, &written.nodes, &written.skins, &bones).unwrap();
    assert_eq!(adapted.clips[0].channels.len(), set.clips[0].channels.len());
}

#[test]
fn a_mirrored_mesh_is_not_inside_out() {
    let at = r#"P: "Lcl Translation", "Lcl Translation", "", "A",0,0,50"#;
    let text = file(true);
    assert!(text.contains(at));
    let mirror =
        format!("{at}\n                P: \"Lcl Scaling\", \"Lcl Scaling\", \"\", \"A\",-1,1,1");
    let model = parse_fbx(text.replace(at, &mirror).as_bytes(), None).unwrap();
    let primitive = &model.primitives[0];
    let [a, b, c] = [0, 1, 2].map(|i| primitive.positions[primitive.indices[i] as usize]);
    let front = (b - a).cross(c - a).normalize();
    assert!(front.dot(primitive.normals[primitive.indices[0] as usize]) > 0.9);
}

#[test]
fn an_image_of_another_kind_is_only_left_out() {
    let text = file(true)
        .replace(
            "Objects: {",
            r#"Objects: {
        Texture: 40, "Texture::Coat", "" {
            Type: "TextureVideoClip"
            RelativeFilename: "coat.png"
        }"#,
        )
        .replace(
            "Connections: {",
            r#"Connections: {
        C: "OP",40,12, "DiffuseColor""#,
        );
    let folder = folder("fbx-image");
    let path = folder.join("coat.fbx");
    std::fs::write(&path, text).unwrap();
    let image = quilha_assets::RgbaImage::new(2, 2);
    image.save(folder.join("coat.png")).unwrap();
    let good = load_model(&path).unwrap();
    assert!(good.materials[0].base_color_texture.is_some());
    std::fs::write(folder.join("coat.png"), "a TGA").unwrap();
    let model = load_model(&path).unwrap();
    assert_eq!(model.materials[0].base_color_texture, None);
    assert_eq!(model.instances.len(), 1);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A folder of its own for a test.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("quilha-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("the folder can be made");
    folder
}

#[test]
fn a_clip_without_a_body_comes_in() {
    let folder = folder("fbx-clip");
    let path = folder.join("dance.FBX");
    std::fs::write(&path, file(false)).unwrap();
    let set = load_motion(&path).unwrap();
    assert_eq!(set.clips.len(), 1);
    assert_eq!(set.bones.get(HumanBone::Hips), Some(0));
    let model = Model {
        nodes: set.nodes.clone(),
        clips: set.clips.clone(),
        ..Model::default()
    };
    let (found, expected) = (worlds(&model, 0.5), bones_at(SWING * 0.5));
    let at = found[1].w_axis.truncate();
    assert!(at.abs_diff_eq(ours(expected[1].w_axis.truncate()), 1e-4));

    // It also loads as a model, which has nothing to draw.
    assert!(load_model(&path).unwrap().instances.is_empty());

    // The map beside it corrects what was recognized, and says what is wrong.
    let map = bones_path(&path);
    let write = |bones: &str| {
        std::fs::write(&map, format!("(version: 1, bones: {{{bones}}})")).unwrap();
        load_motion(&path)
    };
    let set = write(r#""Hips": "", "Head": "mixamorig:Spine""#).unwrap();
    assert_eq!(set.bones.get(HumanBone::Hips), None);
    assert_eq!(set.bones.get(HumanBone::Head), Some(1));
    for (bones, text) in [
        (r#""Tail": "x""#, "`Tail` is not a bone"),
        (r#""Head": "x""#, "`x`, which the skeleton does not have"),
        ("Head", "bad map of bones"),
    ] {
        let error = write(bones).unwrap_err();
        assert!(matches!(error, AssetError::BadBones { .. }));
        assert!(error.to_string().contains(text), "{error}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_damaged_file_is_refused_or_makes_sense() {
    let file = file(true).into_bytes();
    let mut good = 0;
    let mut check = |bytes: &[u8]| {
        if let Ok(model) = parse_fbx(bytes, None) {
            good += 1;
            for instance in &model.instances {
                let primitive = &model.primitives[instance.primitive];
                let count = primitive.positions.len();
                assert!(primitive.indices.iter().all(|&i| (i as usize) < count));
                assert!(primitive.normals.iter().all(|n| n.is_normalized()));
                assert!(primitive.positions.iter().all(|p| p.is_finite()));
                if let Some(skin) = instance.skin {
                    let joints = model.skins[skin].joints.len();
                    let used = primitive.influences.iter().flat_map(|i| i.joints);
                    assert!(used.into_iter().all(|joint| usize::from(joint) < joints));
                }
            }
            for channel in model.clips.iter().flat_map(|clip| &clip.channels) {
                assert!(channel.node < model.nodes.len());
                assert!(channel.times.is_sorted_by(|a, b| a < b));
            }
        }
    };
    for end in (0..file.len()).step_by(97) {
        check(&file[..end]);
    }
    // Every digit in its turn becomes another, or something that is not one.
    let digits = (0..file.len()).filter(|&i| file[i].is_ascii_digit());
    for (turn, index) in digits.enumerate() {
        let mut bytes = file.clone();
        bytes[index] = [b'9', b'-', b'0', b'e', 0xff][turn % 5];
        check(&bytes);
    }
    assert!(good > 100, "{good}");

    let error = parse_fbx(b"not an FBX", None).unwrap_err();
    assert!(matches!(error, AssetError::Malformed { .. }), "{error}");
}

#[test]
fn angles_are_the_ones_of_fbx() {
    // The test would prove nothing with both sides wrong in the same way.
    let turned = turn(Vec3::new(90.0, 0.0, 90.0)).transform_vector3(Vec3::Y);
    assert!(turned.abs_diff_eq(Vec3::Z, 1e-6));
    let quat = Quat::from_mat4(&turn(HIPS_TURN));
    assert!(quat.is_normalized());
}
