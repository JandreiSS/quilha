//! A clip as lines, to be seen without a model and without the GPU.

use std::collections::BTreeMap;

use quilha_engine::assets::{Clip, ClipSet, HumanBone, Node, Placement};
use quilha_engine::glam::{Mat4, Vec2, Vec3};

/// Radians that the body is turned to the side, to show the steps.
const TURN: f32 = 0.7;
/// Of the height of the picture that a standing body takes. Arms go above it.
const TALL: f32 = 0.74;
/// Where the feet are, from the top.
const FLOOR: f32 = 0.92;

pub struct Film {
    set: ClipSet,
    /// The nodes at the ends of each line.
    lines: Vec<(usize, usize)>,
    /// Stays in the middle of the picture, wherever the clip goes.
    middle: usize,
    floor: f32,
    scale: f32,
}

impl Film {
    /// `None` if there is no skeleton to show.
    pub fn new(set: ClipSet) -> Option<Self> {
        let mut lines = human_lines(&set);
        if lines.is_empty() {
            let nodes = set.nodes.iter().enumerate();
            lines = nodes
                .filter_map(|(node, it)| Some((it.parent?, node)))
                .collect();
        }
        let first = lines.first()?.0;
        let middle = set.bones.get(HumanBone::Hips).unwrap_or(first);
        let rest: Vec<Placement> = set.nodes.iter().map(|node| node.rest).collect();
        let places = worlds(&set.nodes, &rest);
        let heights = lines.iter().flat_map(|&(a, b)| [places[a].y, places[b].y]);
        let (low, high) = heights.fold((f32::MAX, f32::MIN), |(low, high), y| {
            (low.min(y), high.max(y))
        });
        Some(Self {
            scale: TALL / (high - low).max(1e-3),
            floor: low,
            set,
            lines,
            middle,
        })
    }

    pub fn clips(&self) -> &[Clip] {
        &self.set.clips
    }

    /// The body at a time of a clip, in heights of the picture: X from its
    /// middle, and Y from its top.
    pub fn lines(&self, clip: &Clip, time: f32) -> Vec<[Vec2; 2]> {
        let mut nodes: Vec<Placement> = self.set.nodes.iter().map(|node| node.rest).collect();
        clip.apply(&mut nodes, time);
        let places = worlds(&self.set.nodes, &nodes);
        let right = Vec3::new(TURN.cos(), 0.0, -TURN.sin());
        let middle = places[self.middle].dot(right);
        let seen = |node: usize| {
            let at = places[node];
            let x = (at.dot(right) - middle) * self.scale;
            Vec2::new(x, FLOOR - (at.y - self.floor) * self.scale)
        };
        let lines = self.lines.iter().map(|&(a, b)| [seen(a), seen(b)]);
        lines
            .filter(|line| line.iter().all(|at| at.is_finite()))
            .collect()
    }
}

/// From each bone to the closest one above it. Fingers would be a blot.
fn human_lines(set: &ClipSet) -> Vec<(usize, usize)> {
    let toes = |bone| matches!(bone, HumanBone::LeftToes | HumanBone::RightToes);
    let bones = set.bones.iter();
    let bones = bones.filter(|&(bone, _)| !bone.is_detail() || toes(bone));
    let nodes: BTreeMap<usize, HumanBone> = bones.map(|(bone, node)| (node, bone)).collect();
    let mut lines = Vec::new();
    for &node in nodes.keys() {
        let mut above = set.nodes[node].parent;
        while let Some(parent) = above {
            if nodes.contains_key(&parent) {
                lines.push((parent, node));
                break;
            }
            above = set.nodes[parent].parent;
        }
    }
    lines
}

fn worlds(nodes: &[Node], places: &[Placement]) -> Vec<Vec3> {
    let mut all: Vec<Mat4> = Vec::with_capacity(nodes.len());
    for (node, place) in nodes.iter().zip(places) {
        // It always comes before.
        let above = node.parent.map_or(Mat4::IDENTITY, |parent| all[parent]);
        all.push(above * place.matrix());
    }
    all.iter().map(|matrix| matrix.w_axis.truncate()).collect()
}

#[cfg(test)]
mod tests {
    use quilha_engine::assets::parse_clips;

    use super::*;

    #[test]
    fn a_body_stands_in_the_picture_and_moves() {
        let bytes = include_bytes!("../tests/data/packs/quaternius-1.clip");
        let film = Film::new(parse_clips(bytes).unwrap()).unwrap();
        let [walk, nod] = film.clips() else {
            panic!("two clips");
        };
        assert_eq!([&*walk.name, &*nod.name], ["Walk_Loop", "Nod"]);
        let still = film.lines(walk, 0.0);
        assert_eq!(still.len(), 2);
        let ys = still.iter().flatten().map(|at| at.y);
        let (low, high) = ys.fold((1.0_f32, 0.0_f32), |(a, b), y| (a.min(y), b.max(y)));
        assert!((high - FLOOR).abs() < 1e-3 && (high - low - TALL).abs() < 1e-3);
        assert!(still.iter().flatten().all(|at| at.x.abs() < 1e-3));
        assert_ne!(film.lines(walk, 0.5), still);
        assert!(Film::new(ClipSet::default()).is_none());
    }
}
