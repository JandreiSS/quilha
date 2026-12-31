//! Fits the clips of a file to the skeleton of a model and tells how far apart
//! the two then are, in the worst clip and moment:
//!
//! `cargo run --release -p quilha-assets --example compare_poses -- walk.clip hero.glb`
//!
//! The limbs are compared by where they point, and the ankles and toes by how
//! high they are over where they stand at rest. Legs of another size change the
//! height of a foot in the air, but not of one on the ground.

use std::error::Error;
use std::path::Path;

use glam::{Mat4, Vec3};
use quilha_assets::HumanBone as B;
use quilha_assets::{Bones, Clip, Node, Placement, adapt, load_bones, load_clips, load_gltf};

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
const FEET: [B; 4] = [B::LeftFoot, B::RightFoot, B::LeftToes, B::RightToes];

/// The worst of something, with the clip and the second.
type Worst = (f32, String, f32);

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [clips, model] = arguments.as_slice() else {
        return Err("usage: compare_poses CLIPS MODEL.glb".into());
    };
    let set = load_clips(Path::new(clips))?;
    let model_path = Path::new(model);
    let model = load_gltf(model_path)?;
    let bones = load_bones(model_path, &model.nodes)?;
    let adapted = adapt(&set, &model.nodes, &model.skins, &bones)?;

    let rest = [place(&set.nodes, None), place(&model.nodes, None)];
    let (mut limb, mut foot, mut low) = (Worst::default(), Worst::default(), Worst::default());
    for (before, after) in set.clips.iter().zip(&adapted.clips) {
        let steps = (before.duration * 60.0).ceil().max(1.0) as u32;
        for step in 0..=steps {
            let time = before.duration * step as f32 / steps as f32;
            let one = place(&set.nodes, Some((before, time)));
            let other = place(&model.nodes, Some((after, time)));
            let keep = |worst: &mut Worst, value: f32| {
                if value > worst.0 {
                    *worst = (value, before.name.clone(), time);
                }
            };
            for (from, to) in LIMBS {
                let along = |worlds: &[Mat4], bones: &Bones| {
                    let ends = at(worlds, bones, from).zip(at(worlds, bones, to));
                    ends.map(|(from, to)| (to - from).normalize_or_zero())
                };
                if let Some((a, b)) = along(&one, &set.bones).zip(along(&other, &bones)) {
                    keep(&mut limb, a.angle_between(b).to_degrees());
                }
            }
            for bone in FEET {
                let over = |worlds: &[Mat4], rest: &[Mat4], bones: &Bones| {
                    let ends = at(worlds, bones, bone).zip(at(rest, bones, bone));
                    ends.map(|(now, rest)| now.y - rest.y)
                };
                let (a, b) = (
                    over(&one, &rest[0], &set.bones),
                    over(&other, &rest[1], &bones),
                );
                if let Some((a, b)) = a.zip(b) {
                    keep(&mut foot, (a - b).abs() * 1000.0);
                    // Only what goes under the ground more than it did.
                    keep(&mut low, (a.min(0.0) - b) * 1000.0);
                }
            }
        }
    }
    println!("{} clips", adapted.clips.len());
    for (name, (value, clip, time), unit) in [
        ("limbs apart", limb, "degrees"),
        ("feet higher or lower", foot, "mm"),
        ("feet deeper", low, "mm"),
    ] {
        println!("{name}: {value:.2} {unit} at most, in `{clip}` at {time:.2} s");
    }
    Ok(())
}

fn place(nodes: &[Node], clip: Option<(&Clip, f32)>) -> Vec<Mat4> {
    let mut places: Vec<Placement> = nodes.iter().map(|node| node.rest).collect();
    if let Some((clip, time)) = clip {
        clip.apply(&mut places, time);
    }
    let mut worlds: Vec<Mat4> = Vec::with_capacity(nodes.len());
    for (node, place) in nodes.iter().zip(&places) {
        let above = node.parent.map_or(Mat4::IDENTITY, |parent| worlds[parent]);
        worlds.push(above * place.matrix());
    }
    worlds
}

fn at(worlds: &[Mat4], bones: &Bones, bone: B) -> Option<Vec3> {
    bones.get(bone).map(|node| worlds[node].w_axis.truncate())
}
