//! Clips that go from a skeleton to another. Both are made here: a person in a
//! T, as Unreal names it, and another in an A, as Mixamo does, with other
//! proportions and bones turned another way, that faces another side.

use std::f32::consts::{FRAC_PI_2, PI};

use quilha_assets::{
    AdaptError, Bones, Channel, Clip, ClipSet, HumanBone as B, Influence, Instance, Mat4, Material,
    Model, Node, Placement, Primitive, Quat, Skin, Values, Vec2, Vec3, Vec4, Whose, adapt,
    bones_path, load_bones, load_clips, load_gltf, parse_clips, reduce, write_clips, write_model,
};

/// Name for Unreal, for Mixamo, bone above and where it is from there, for a
/// person that looks at `+Z`.
type Part = (&'static str, &'static str, Option<usize>, [f32; 3]);

const PERSON: [Part; 22] = [
    ("root", "Armature", None, [0.0, 0.0, 0.0]),
    ("pelvis", "mixamorig:Hips", Some(0), [0.0, 0.95, 0.0]),
    ("spine_01", "mixamorig:Spine", Some(1), [0.0, 0.12, 0.0]),
    ("spine_02", "mixamorig:Spine1", Some(2), [0.0, 0.14, 0.01]),
    ("spine_03", "mixamorig:Spine2", Some(3), [0.0, 0.14, 0.0]),
    ("neck_01", "mixamorig:Neck", Some(4), [0.0, 0.16, 0.0]),
    ("head", "mixamorig:Head", Some(5), [0.0, 0.1, 0.0]),
    (
        "clavicle_l",
        "mixamorig:LeftShoulder",
        Some(4),
        [0.03, 0.1, 0.0],
    ),
    ("upperarm_l", "mixamorig:LeftArm", Some(7), [0.14, 0.0, 0.0]),
    (
        "lowerarm_l",
        "mixamorig:LeftForeArm",
        Some(8),
        [0.28, 0.0, 0.0],
    ),
    ("hand_l", "mixamorig:LeftHand", Some(9), [0.26, 0.0, 0.0]),
    (
        "clavicle_r",
        "mixamorig:RightShoulder",
        Some(4),
        [-0.03, 0.1, 0.0],
    ),
    (
        "upperarm_r",
        "mixamorig:RightArm",
        Some(11),
        [-0.14, 0.0, 0.0],
    ),
    (
        "lowerarm_r",
        "mixamorig:RightForeArm",
        Some(12),
        [-0.28, 0.0, 0.0],
    ),
    ("hand_r", "mixamorig:RightHand", Some(13), [-0.26, 0.0, 0.0]),
    ("thigh_l", "mixamorig:LeftUpLeg", Some(1), [0.1, -0.03, 0.0]),
    ("calf_l", "mixamorig:LeftLeg", Some(15), [0.0, -0.42, 0.0]),
    ("foot_l", "mixamorig:LeftFoot", Some(16), [0.0, -0.42, 0.0]),
    (
        "ball_l",
        "mixamorig:LeftToeBase",
        Some(17),
        [0.0, -0.05, 0.14],
    ),
    (
        "thigh_r",
        "mixamorig:RightUpLeg",
        Some(1),
        [-0.1, -0.03, 0.0],
    ),
    ("calf_r", "mixamorig:RightLeg", Some(19), [0.0, -0.42, 0.0]),
    ("foot_r", "mixamorig:RightFoot", Some(20), [0.0, -0.42, 0.0]),
];

const LIMBS: [(B, B); 8] = [
    (B::LeftUpperArm, B::LeftLowerArm),
    (B::LeftLowerArm, B::LeftHand),
    (B::RightUpperArm, B::RightLowerArm),
    (B::RightLowerArm, B::RightHand),
    (B::LeftUpperLeg, B::LeftLowerLeg),
    (B::LeftLowerLeg, B::LeftFoot),
    (B::RightUpperLeg, B::RightLowerLeg),
    (B::RightLowerLeg, B::RightFoot),
];

struct Look {
    mixamo: bool,
    /// How far down the arms are.
    arms: f32,
    /// How far apart the legs are.
    legs: f32,
    arm_length: f32,
    leg_length: f32,
    facing: Quat,
    /// Turns the axes of each bone, more in some than in others.
    axes: f32,
}

const T: Look = Look {
    mixamo: false,
    arms: 0.0,
    legs: 0.0,
    arm_length: 1.0,
    leg_length: 1.0,
    facing: Quat::IDENTITY,
    axes: 0.0,
};

fn person(look: &Look) -> Vec<Node> {
    let mut worlds: Vec<Mat4> = Vec::new();
    let mut nodes = Vec::new();
    for (index, (unreal, mixamo, parent, [x, y, z])) in PERSON.into_iter().enumerate() {
        let mut offset = Vec3::new(x, y, z);
        let side = if unreal.ends_with("_l") { 1.0 } else { -1.0 };
        if unreal.starts_with("lowerarm") || unreal.starts_with("hand") {
            offset = Quat::from_rotation_z(-side * look.arms) * offset * look.arm_length;
        } else if unreal.starts_with("calf") || unreal.starts_with("foot") {
            offset = Quat::from_rotation_z(side * look.legs) * offset * look.leg_length;
        } else if unreal == "pelvis" {
            // The feet stay on the floor.
            offset.y = 0.03 + 0.08 + 0.84 * look.leg_length * look.legs.cos();
        }
        let above = parent.map_or(Vec3::ZERO, |parent| {
            look.facing.inverse() * worlds[parent].w_axis.truncate()
        });
        let at = look.facing * (above + offset);
        let angle = look.axes * (index as f32 * 1.7 + 0.4);
        let axis = Vec3::new(1.0, index as f32 % 3.0, -0.5).normalize();
        let turn = Quat::from_axis_angle(axis, if index == 0 { 0.0 } else { angle });
        let world = Mat4::from_rotation_translation(turn, at);
        let local = parent.map_or(world, |parent| worlds[parent].inverse() * world);
        let (_, rotation, translation) = local.to_scale_rotation_translation();
        worlds.push(world);
        nodes.push(Node {
            name: (if look.mixamo { mixamo } else { unreal }).to_owned(),
            parent,
            rest: Placement {
                translation,
                rotation,
                ..Placement::IDENTITY
            },
        });
    }
    nodes
}

fn channel(node: usize, values: Values) -> Channel {
    let count = match &values {
        Values::Translation(keys) | Values::Scale(keys) => keys.len(),
        Values::Rotation(keys) => keys.len(),
    };
    Channel {
        node,
        times: (0..count).map(|key| key as f32 / 10.0).collect(),
        values,
        steps: false,
    }
}

/// Every bone turns its own way, and the hips go forward and down.
fn dance(nodes: &[Node]) -> Clip {
    let mut channels = Vec::new();
    for (index, node) in nodes.iter().enumerate().skip(1) {
        let turns = (0..=10).map(|key| {
            let phase = key as f32 * 0.6 + index as f32;
            let axis = Vec3::new(phase.sin(), 0.5, (index as f32).cos()).normalize();
            node.rest.rotation * Quat::from_axis_angle(axis, 0.5 * phase.cos())
        });
        channels.push(channel(index, Values::Rotation(turns.collect())));
    }
    let hips = nodes[1].rest.translation;
    let goes = (0..=10).map(|key| hips + Vec3::new(0.0, -0.01, 0.1) * key as f32);
    channels.push(channel(1, Values::Translation(goes.collect())));
    Clip {
        name: "dance".into(),
        duration: 1.0,
        channels,
    }
}

fn set(nodes: Vec<Node>, clip: Clip) -> ClipSet {
    ClipSet {
        bones: Bones::recognize(&nodes),
        nodes,
        clips: vec![clip],
    }
}

fn worlds(nodes: &[Node], clip: Option<(&Clip, f32)>) -> Vec<Mat4> {
    let mut places: Vec<Placement> = nodes.iter().map(|node| node.rest).collect();
    if let Some((clip, time)) = clip {
        clip.apply(&mut places, time);
    }
    let mut worlds: Vec<Mat4> = Vec::new();
    for (node, place) in nodes.iter().zip(&places) {
        let above = node.parent.map_or(Mat4::IDENTITY, |parent| worlds[parent]);
        worlds.push(above * place.matrix());
    }
    worlds
}

fn at(worlds: &[Mat4], bones: &Bones, bone: B) -> Vec3 {
    worlds[bones.get(bone).expect("the bone is known")]
        .w_axis
        .truncate()
}

/// The limbs of both point the same way, at the keys of the clip and between
/// them, and the feet turn alike.
#[track_caller]
fn same_pose(source: &ClipSet, target: &[Node], facing: Quat, tolerance: f32) -> Clip {
    let bones = Bones::recognize(target);
    let adapted = adapt(source, target, &[], &bones).expect("the clip fits");
    assert_eq!(adapted.unmatched, []);
    let (before, after) = (&source.clips[0], &adapted.clips[0]);
    assert_eq!(after.duration, before.duration);
    let rest = [worlds(&source.nodes, None), worlds(target, None)];
    let leg = |worlds: &[Mat4], bones: &Bones| {
        at(worlds, bones, B::LeftUpperLeg).distance(at(worlds, bones, B::LeftLowerLeg))
    };
    let size = leg(&rest[1], &bones) / leg(&rest[0], &source.bones);
    let start = worlds(target, Some((after, 0.0)));
    let source_start = worlds(&source.nodes, Some((before, 0.0)));
    for step in 0..=40 {
        let time = step as f32 / 40.0;
        let one = worlds(&source.nodes, Some((before, time)));
        let other = worlds(target, Some((after, time)));
        for (from, to) in LIMBS {
            let along =
                |worlds, bones| (at(worlds, bones, to) - at(worlds, bones, from)).normalize();
            let (a, b) = (facing * along(&one, &source.bones), along(&other, &bones));
            assert!(a.distance(b) < tolerance, "{from:?} at {time}: {a} and {b}");
        }
        for foot in [B::LeftFoot, B::RightFoot, B::Head] {
            let turned = |worlds: &[Mat4], rest: &[Mat4], bones: &Bones| {
                let node = bones.get(foot).expect("the bone is known");
                let turn = |world: &Mat4| world.to_scale_rotation_translation().1;
                turn(&worlds[node]) * turn(&rest[node]).inverse()
            };
            let a = turned(&one, &rest[0], &source.bones);
            let a = facing * a * facing.inverse();
            let b = turned(&other, &rest[1], &bones);
            let apart = (a - b).length().min((a + b).length());
            assert!(apart < tolerance, "{foot:?} at {time}: {apart}");
        }
        let went = at(&one, &source.bones, B::Hips) - at(&source_start, &source.bones, B::Hips);
        let goes = at(&other, &bones, B::Hips) - at(&start, &bones, B::Hips);
        assert!((facing * went * size).distance(goes) < tolerance);
        // And no bone gets longer.
        for (index, node) in target.iter().enumerate().skip(2) {
            let above = other[node.parent.expect("the bone has a parent")]
                .w_axis
                .distance(other[index].w_axis);
            assert!((above - node.rest.translation.length()).abs() < 1e-4);
        }
    }
    after.clone()
}

fn other() -> Look {
    Look {
        mixamo: true,
        arms: 0.8,
        legs: 0.15,
        arm_length: 0.8,
        leg_length: 1.3,
        facing: Quat::from_rotation_y(FRAC_PI_2),
        axes: 0.9,
    }
}

#[test]
fn a_t_plays_on_an_a_and_the_reverse() {
    let (one, two) = (person(&T), person(&other()));
    let facing = other().facing;
    let clip = same_pose(&set(one.clone(), dance(&one)), &two, facing, 1e-3);
    // Each bone keeps the keys it had.
    assert!(
        clip.channels
            .iter()
            .all(|channel| channel.times.len() == 11)
    );
    same_pose(&set(two.clone(), dance(&two)), &one, facing.inverse(), 1e-3);
}

#[test]
fn someone_who_faces_the_other_way_turns_around() {
    let one = person(&T);
    let back = Look {
        facing: Quat::from_rotation_y(PI),
        ..other()
    };
    let source = set(one.clone(), dance(&one));
    same_pose(&source, &person(&back), back.facing, 1e-3);
}

/// Standing still, the soles stay where they were, whatever the pose of the legs.
#[test]
fn standing_keeps_the_feet_on_the_floor() {
    for (from, to) in [(T, other()), (other(), T)] {
        let (from, to) = (person(&from), person(&to));
        let still = Values::Rotation(vec![from[1].rest.rotation; 2]);
        let clip = Clip {
            name: "still".into(),
            duration: 0.1,
            channels: vec![channel(1, still)],
        };
        let bones = Bones::recognize(&to);
        let adapted = adapt(&set(from, clip), &to, &[], &bones).unwrap();
        let (rest, now) = (
            worlds(&to, None),
            worlds(&to, Some((&adapted.clips[0], 0.05))),
        );
        for foot in [B::LeftFoot, B::RightFoot] {
            let (a, b) = (at(&rest, &bones, foot), at(&now, &bones, foot));
            assert!((a.y - b.y).abs() < 1e-3, "{a} and {b}");
        }
    }
}

/// A bone that moves and that the other skeleton does not have.
#[test]
fn what_moves_between_two_bones_counts() {
    let mut one = person(&T);
    // A joint in the middle of the thigh takes the place of the calf above.
    let middle = Node {
        name: "thigh_twist_01_l".into(),
        parent: Some(15),
        rest: Placement {
            translation: Vec3::Y * -0.2,
            ..Placement::IDENTITY
        },
    };
    one[16].rest.translation = Vec3::Y * -0.22;
    one.insert(16, middle);
    for node in &mut one[17..] {
        node.parent = node.parent.map(|p| if p > 15 { p + 1 } else { p });
    }
    one[17].parent = Some(16);
    let mut clip = dance(&one);
    // The bone bends there, so the direction of the thigh is not kept: the calf
    // and the foot are.
    clip.channels.retain(|channel| channel.node != 1);
    let source = set(one, clip);
    let two = person(&other());
    let bones = Bones::recognize(&two);
    let adapted = adapt(&source, &two, &[], &bones).unwrap();
    for step in 0..=20 {
        let time = step as f32 / 20.0;
        let one = worlds(&source.nodes, Some((&source.clips[0], time)));
        let other_one = worlds(&two, Some((&adapted.clips[0], time)));
        let along = |worlds: &[Mat4], bones: &Bones| {
            let calf = at(worlds, bones, B::LeftLowerLeg);
            (at(worlds, bones, B::LeftFoot) - calf).normalize()
        };
        let a = other().facing * along(&one, &source.bones);
        let b = along(&other_one, &bones);
        assert!(a.distance(b) < 5e-3, "{a} and {b} at {time}");
    }
}

#[test]
fn the_same_skeleton_keeps_its_clip() {
    let nodes = person(&T);
    let source = set(nodes.clone(), dance(&nodes));
    // With one more bone at the start, every number changes.
    let mut more = nodes.clone();
    more.push(Node {
        name: "weapon".into(),
        parent: Some(10),
        rest: Placement::IDENTITY,
    });
    let bones = Bones::recognize(&more);
    let adapted = adapt(&source, &more, &[], &bones).unwrap();
    assert_eq!(adapted.clips, source.clips);
}

#[test]
fn a_clip_file_gives_back_what_it_was_given() {
    let nodes = person(&other());
    let mut source = set(nodes.clone(), dance(&nodes));
    let (reduced, report) = reduce(&nodes, &source.clips[0]);
    assert!(report.max_error <= 1e-3, "{report:?}");
    source.clips = vec![reduced];
    let read = parse_clips(&write_clips(&source).unwrap()).unwrap();
    assert_eq!(read.bones.iter().count(), source.bones.iter().count());
    for step in 0..=20 {
        let time = step as f32 / 20.0;
        let one = worlds(&source.nodes, Some((&source.clips[0], time)));
        let two = worlds(&read.nodes, Some((&read.clips[0], time)));
        for (bone, node) in source.bones.iter() {
            let (a, b) = (one[node], two[read.bones.get(bone).unwrap()]);
            assert!(a.abs_diff_eq(b, 1e-4), "{bone:?} at {time}");
        }
    }
}

#[test]
fn a_clip_file_of_a_newer_version_is_refused() {
    let nodes = person(&T);
    let bytes = write_clips(&set(nodes.clone(), dance(&nodes))).unwrap();
    let change = |mut bytes: Vec<u8>, from: &str, to: &str| {
        let at = bytes.windows(from.len());
        let at = at.clone().position(|part| part == from.as_bytes()).unwrap();
        bytes[at..at + to.len()].copy_from_slice(to.as_bytes());
        bytes
    };
    // Even if what else it has is written in another way.
    let newer = change(bytes, "\"version\":1", "\"version\":9");
    let newer = change(newer, "\"bones\":", "\"parts\":");
    let error = parse_clips(&newer).unwrap_err().to_string();
    assert!(error.contains("newer version of Quilha"), "{error}");
}

/// A file may keep its skeleton in the middle of a movement: the skin says where
/// it stood, if the bones of the person are known.
#[test]
fn the_pose_of_the_skin_counts_with_a_map_of_bones() {
    let standing = person(&other());
    let mut nodes = standing.clone();
    let mut map = String::from("(version: 1, bones: {");
    for (bone, index) in Bones::recognize(&standing).iter() {
        map += &format!("\"{}\": \"osso {index}\", ", bone.name());
    }
    map += "})";
    for (index, node) in nodes.iter_mut().enumerate() {
        node.name = format!("osso {index}");
    }
    // A leg and an arm up.
    for index in [8, 15] {
        nodes[index].rest.rotation *= Quat::from_rotation_x(1.0);
    }
    let binds = worlds(&standing, None);
    let model = Model {
        primitives: vec![Primitive {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
            normals: vec![Vec3::Z; 3],
            uvs: vec![Vec2::ZERO; 3],
            influences: vec![
                Influence {
                    joints: [1, 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                };
                3
            ],
            indices: vec![0, 1, 2],
        }],
        materials: vec![Material {
            name: None,
            base_color: Vec4::ONE,
            base_color_texture: None,
            metallic: 0.0,
            roughness: 1.0,
            metallic_roughness_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            emissive: Vec3::ZERO,
            emissive_texture: None,
            alpha_cutoff: None,
            double_sided: false,
        }],
        instances: vec![Instance {
            name: None,
            primitive: 0,
            material: 0,
            transform: Mat4::IDENTITY,
            skin: Some(0),
        }],
        skins: vec![Skin {
            joints: (0..nodes.len()).collect(),
            inverse_binds: binds.iter().map(Mat4::inverse).collect(),
        }],
        nodes,
        ..Model::default()
    };
    let folder = std::env::temp_dir().join(format!("quilha-binds-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("hero.glb");
    std::fs::write(&path, write_model(&model).unwrap()).unwrap();
    std::fs::write(bones_path(&path), map).unwrap();
    let source = load_clips(&path).unwrap();
    let hero = load_gltf(&path).unwrap();
    let bones = load_bones(&path, &hero.nodes).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    for (a, b) in worlds(&source.nodes, None).iter().zip(&binds) {
        assert!(a.abs_diff_eq(*b, 1e-3), "{a} and {b}");
    }

    // The model side takes the same pose: a clip of a T fits it as it fits the
    // one that stands.
    let one = person(&T);
    let moves = set(one.clone(), dance(&one));
    let here = adapt(&moves, &hero.nodes, &hero.skins, &bones).unwrap();
    let there = adapt(&moves, &standing, &[], &Bones::recognize(&standing)).unwrap();
    for step in 0..=10 {
        let time = step as f32 / 10.0;
        let here = worlds(&hero.nodes, Some((&here.clips[0], time)));
        let there = worlds(&standing, Some((&there.clips[0], time)));
        for (a, b) in here.iter().zip(&there) {
            assert!(a.abs_diff_eq(*b, 2e-3), "{a} and {b} at {time}");
        }
    }
}

#[test]
fn a_mesh_with_the_name_of_a_bone_is_not_the_bone() {
    let mut nodes: Vec<Node> = ["Head", "LeftHand", "Hips"]
        .map(|name| Node {
            name: name.into(),
            parent: None,
            rest: Placement::IDENTITY,
        })
        .into();
    nodes.extend(person(&other()).into_iter().map(|mut node| {
        node.parent = node.parent.map(|parent| parent + 3);
        node
    }));
    let bones = Bones::recognize(&nodes);
    let alone = Bones::recognize(&person(&other()));
    let moved: Vec<_> = alone.iter().map(|(bone, node)| (bone, node + 3)).collect();
    assert_eq!(bones.iter().collect::<Vec<_>>(), moved);
}

#[test]
fn what_cannot_be_adapted_says_why() {
    let nodes = person(&T);
    let source = set(nodes.clone(), dance(&nodes));
    let refuse = |nodes: &[Node]| {
        let bones = Bones::recognize(nodes);
        adapt(&source, nodes, &[], &bones).unwrap_err()
    };

    let mut unknown = person(&other());
    unknown[8].name = "xyz".into();
    unknown[9].name = "zyx".into();
    let error = refuse(&unknown);
    assert!(
        matches!(&error, AdaptError::Missing { whose: Whose::Model, bones }
            if bones[..] == [B::LeftUpperArm, B::LeftLowerArm]),
        "{error}"
    );
    assert!(error.to_string().contains("LeftUpperArm, LeftLowerArm"));

    let mut mirrored = person(&other());
    mirrored[1].rest.scale.x = -1.0;
    let error = refuse(&mirrored);
    assert_eq!(
        error,
        AdaptError::Mirrored {
            whose: Whose::Model
        }
    );

    let mut lying = person(&other());
    lying[0].rest.rotation = Quat::from_rotation_x(FRAC_PI_2);
    assert_eq!(
        refuse(&lying),
        AdaptError::Lying {
            whose: Whose::Model
        }
    );
}
