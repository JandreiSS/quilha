//! Compares two exports of the same character, such as the FBX and the GLB of a
//! pack: `cargo run --release -p quilha-assets --example compare_models -- a.fbx b.glb`

use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;
use std::time::Instant;

use quilha_assets::{Clip, Mat4, Model, Placement, Values, Vec3, load_model};

/// Moments of each clip that are compared.
const SAMPLES: usize = 20;

fn main() -> Result<(), Box<dyn Error>> {
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [one, two] = &paths[..] else {
        return Err("give the two files to compare".into());
    };
    let mut models = Vec::new();
    for path in [one, two] {
        let start = Instant::now();
        let model = load_model(path)?;
        println!(
            "{}\n  {:?}; {} nodes, {} joints, {} clips, {} primitives, {} vertices, {} triangles; \
             bounds {:?}",
            path.display(),
            start.elapsed(),
            model.nodes.len(),
            model
                .skins
                .iter()
                .map(|skin| skin.joints.len())
                .sum::<usize>(),
            model.clips.len(),
            model.primitives.len(),
            model
                .primitives
                .iter()
                .map(|p| p.positions.len())
                .sum::<usize>(),
            model
                .primitives
                .iter()
                .map(|p| p.indices.len() / 3)
                .sum::<usize>(),
            model.bounds(),
        );
        for material in &model.materials {
            println!(
                "  {:?}: color {}, rough {}, metal {}, double {}",
                material.name,
                material.base_color,
                material.roughness,
                material.metallic,
                material.double_sided
            );
        }
        models.push(model);
    }
    let [one, two] = &models[..] else {
        unreachable!()
    };

    let of_two: HashMap<&str, usize> = two
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.name.as_str(), index))
        .collect();
    let pairs: Vec<(usize, usize)> = one
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| Some((index, *of_two.get(node.name.as_str())?)))
        .collect();
    let missing: Vec<&str> = one
        .nodes
        .iter()
        .map(|node| node.name.as_str())
        .filter(|name| !of_two.contains_key(name))
        .collect();
    println!(
        "{} nodes in both; only in the first: {missing:?}",
        pairs.len()
    );

    let rest = |model: &Model| -> Vec<Placement> { model.nodes.iter().map(|n| n.rest).collect() };
    println!(
        "at rest: {}",
        difference(&pairs, one, two, &rest(one), &rest(two))
    );
    let mut worst = (0.0, String::new());
    for clip in &one.clips {
        let Some(other) = two.clips.iter().find(|other| other.name == clip.name) else {
            println!("`{}` is only in the first", clip.name);
            continue;
        };
        if (clip.duration - other.duration).abs() > 1e-3 {
            println!(
                "`{}` lasts {} s and {} s",
                clip.name, clip.duration, other.duration
            );
        }
        for sample in 0..=SAMPLES {
            let time = clip.duration * sample as f32 / SAMPLES as f32;
            let (a, b) = (pose(one, clip, time), pose(two, other, time));
            let found = difference(&pairs, one, two, &a, &b);
            if found.meters > 1e-3 {
                println!("`{}` at {time:.3} s: {found}", clip.name);
            }
            if found.meters > worst.0 {
                worst = (
                    found.meters,
                    format!("`{}` at {time:.3} s: {found}", clip.name),
                );
            }
        }
    }
    println!("largest difference in motion: {}", worst.1);
    Ok(())
}

struct Difference {
    meters: f32,
    node: String,
    degrees: f32,
}

impl std::fmt::Display for Difference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:.3} mm at {:?}; largest turn {:.3} degrees",
            self.meters * 1000.0,
            self.node,
            self.degrees
        )
    }
}

/// How far the same bones are from each other, and how much their skin turns.
fn difference(
    pairs: &[(usize, usize)],
    one: &Model,
    two: &Model,
    a: &[Placement],
    b: &[Placement],
) -> Difference {
    let (a, b) = (worlds(one, a), worlds(two, b));
    let (rest_a, rest_b) = (
        worlds(one, &one.nodes.iter().map(|n| n.rest).collect::<Vec<_>>()),
        worlds(two, &two.nodes.iter().map(|n| n.rest).collect::<Vec<_>>()),
    );
    let mut worst = Difference {
        meters: 0.0,
        node: String::new(),
        degrees: 0.0,
    };
    for &(i, j) in pairs {
        let meters = a[i].w_axis.distance(b[j].w_axis);
        if meters > worst.meters {
            worst.meters = meters;
            worst.node.clone_from(&one.nodes[i].name);
        }
        // Exporters choose the axes of the bones, so only the turn from the
        // rest is compared.
        let turn = |now: Mat4, rest: Mat4| (now * rest.inverse()).to_scale_rotation_translation().1;
        let angle = turn(a[i], rest_a[i]).angle_between(turn(b[j], rest_b[j]));
        worst.degrees = worst.degrees.max(angle.to_degrees());
    }
    worst
}

fn worlds(model: &Model, places: &[Placement]) -> Vec<Mat4> {
    let mut worlds: Vec<Mat4> = Vec::new();
    for (node, place) in model.nodes.iter().zip(places) {
        let local = place.matrix();
        worlds.push(node.parent.map_or(local, |parent| worlds[parent] * local));
    }
    worlds
}

fn pose(model: &Model, clip: &Clip, time: f32) -> Vec<Placement> {
    let mut places: Vec<Placement> = model.nodes.iter().map(|node| node.rest).collect();
    for channel in &clip.channels {
        let after = channel.times.partition_point(|&key| key <= time);
        let from = after.saturating_sub(1);
        let to = after.min(channel.times.len() - 1);
        let part = if from == to {
            0.0
        } else {
            (time - channel.times[from]) / (channel.times[to] - channel.times[from])
        };
        let mix = |keys: &[Vec3]| keys[from].lerp(keys[to], part);
        let place = &mut places[channel.node];
        match &channel.values {
            Values::Translation(keys) => place.translation = mix(keys),
            Values::Rotation(keys) => place.rotation = keys[from].slerp(keys[to], part),
            Values::Scale(keys) => place.scale = mix(keys),
        }
    }
    places
}
