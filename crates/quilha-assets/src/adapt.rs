//! Clips of one skeleton played by another.
//!
//! Both skeletons are taken in the pose that their meshes were made in. What a
//! clip gives is how much each bone turned from there, and the same turn is given
//! to the bone of the other person: names, axes of the bones, proportions and the
//! pose of reference (arms in a T or in an A) may all differ.

use std::collections::HashMap;

use glam::{Mat4, Quat, Vec3};

use crate::bones::{Bones, HumanBone as B, LIMBS};
use crate::motion::{binds, bound, kind};
use crate::reduce::{angle, lasting, reduce_channels};
use crate::{Channel, Clip, ClipSet, Node, Placement, Skin, Values};

/// Where a key per frame of the source is not enough, for a bone follows several.
const SAMPLES: f32 = 60.0;
const MAX_SAMPLES: usize = 1 << 16;
/// Bones that adapting a file may look at, over all of its moments: a few seconds
/// of work. A pack of 46 clips takes some millions.
const MAX_WORK: usize = 200_000_000;

/// Why the clips of a skeleton cannot be played by another.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdaptError {
    /// Essential bones that were not found (see [`HumanBone::is_essential`](B::is_essential)).
    #[error(
        "these bones were not found in {whose}: {}. Tell which ones they are in the file of bones \
         beside it",
        names(bones)
    )]
    Missing { whose: Whose, bones: Vec<B> },
    #[error(
        "{whose} has a bone with a negative or null scale. Apply the scale in the program that \
         made it and export again"
    )]
    Mirrored { whose: Whose },
    #[error("{whose} is not standing with +Y up. Stand it up and export again")]
    Lying { whose: Whose },
    #[error("the clips are too long or their skeleton has too many bones. Split the file")]
    TooMuch,
}

fn names(bones: &[B]) -> String {
    let names: Vec<_> = bones.iter().map(|bone| bone.name()).collect();
    names.join(", ")
}

/// The two sides of an adaptation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    Clip,
    Model,
}

impl std::fmt::Display for Whose {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Clip => "the skeleton of the animation",
            Self::Model => "the skeleton of the model",
        })
    }
}

/// The clips of a set, for the nodes of another skeleton.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Adapted {
    pub clips: Vec<Clip>,
    /// Bones that only one of the skeletons has, without fingers and other
    /// details. Empty when the skeletons are the same.
    pub unmatched: Vec<B>,
}

/// Makes the clips of `source` move `nodes`, the ones of a model with `skins`,
/// where `bones` are. The clips of the same skeleton only change numbers of
/// nodes.
pub fn adapt(
    source: &ClipSet,
    nodes: &[Node],
    skins: &[Skin],
    bones: &Bones,
) -> Result<Adapted, AdaptError> {
    let rest: Vec<Placement> = nodes.iter().map(|node| node.rest).collect();
    let reference = bound(&rest, nodes, &binds(nodes.len(), skins), bones);
    let target = Body::new(nodes, reference, bones);
    if let Some(same) = same_nodes(source, &target) {
        let clips = source.clips.iter().map(|clip| {
            let channels = clip.channels.iter().map(|channel| Channel {
                node: same[&channel.node],
                ..channel.clone()
            });
            let mut clip = Clip {
                channels: channels.collect(),
                ..clip.clone()
            };
            hold(&mut clip, &target);
            clip
        });
        return Ok(Adapted {
            clips: clips.collect(),
            unmatched: Vec::new(),
        });
    }

    let places = source.nodes.iter().map(|node| node.rest).collect();
    let source_body = Body::new(&source.nodes, places, &source.bones);
    source_body.check(Whose::Clip)?;
    target.check(Whose::Model)?;
    let solver = Solver::new(source_body, target);
    let mut unmatched: Vec<B> = B::ALL.to_vec();
    unmatched.retain(|&bone| {
        !bone.is_detail() && source.bones.get(bone).is_some() != bones.get(bone).is_some()
    });
    let mut left = MAX_WORK;
    let clips = source.clips.iter().map(|clip| solver.clip(clip, &mut left));
    Ok(Adapted {
        clips: clips.collect::<Result<_, _>>()?,
        unmatched,
    })
}

/// A skeleton in its pose of reference.
struct Body<'a> {
    nodes: &'a [Node],
    bones: &'a Bones,
    places: Vec<Placement>,
    worlds: Vec<Mat4>,
    /// From each node to the root, without scales.
    turns: Vec<Quat>,
}

impl<'a> Body<'a> {
    fn new(nodes: &'a [Node], places: Vec<Placement>, bones: &'a Bones) -> Self {
        let mut worlds = Vec::with_capacity(nodes.len());
        crate::reduce::connect(nodes, &places, &mut worlds);
        let mut turns: Vec<Quat> = Vec::with_capacity(nodes.len());
        for (node, place) in nodes.iter().zip(&places) {
            let above = node.parent.map_or(Quat::IDENTITY, |parent| turns[parent]);
            turns.push((above * place.rotation).normalize());
        }
        Self {
            nodes,
            bones,
            places,
            worlds,
            turns,
        }
    }

    fn at(&self, node: usize) -> Vec3 {
        self.worlds[node].w_axis.truncate()
    }

    fn bone(&self, bone: B) -> Option<Vec3> {
        self.bones.get(bone).map(|node| self.at(node))
    }

    fn check(&self, whose: Whose) -> Result<(), AdaptError> {
        let missing: Vec<B> = B::ALL
            .iter()
            .copied()
            .filter(|&bone| bone.is_essential() && self.bones.get(bone).is_none())
            .collect();
        if !missing.is_empty() {
            return Err(AdaptError::Missing {
                whose,
                bones: missing,
            });
        }
        let used = self.bones.iter().flat_map(|(_, node)| self.up(node));
        if used
            .map(|node| self.places[node].scale)
            .any(|scale| scale.min_element() <= 0.0)
        {
            return Err(AdaptError::Mirrored { whose });
        }
        let hips = self.bone(B::Hips).unwrap_or_default();
        if self.leg() < 1e-3 * hips.length() {
            return Err(AdaptError::Lying { whose });
        }
        for foot in [B::LeftFoot, B::RightFoot] {
            let leg = hips - self.bone(foot).unwrap_or_default();
            // Also false for a leg without length.
            if leg.y.partial_cmp(&(0.7 * leg.length())) != Some(std::cmp::Ordering::Greater) {
                return Err(AdaptError::Lying { whose });
            }
        }
        Ok(())
    }

    /// The node and all above it.
    fn up(&self, node: usize) -> impl Iterator<Item = usize> + use<'a> {
        let nodes = self.nodes;
        std::iter::successors(Some(node), move |&node| nodes[node].parent)
    }

    /// From a hip to the foot, along the bones.
    fn leg(&self) -> f32 {
        let [_, _, leg, _] = LIMBS;
        let joints = leg.map(|bone| self.bone(bone).unwrap_or_default());
        joints[0].distance(joints[1]) + joints[1].distance(joints[2])
    }

    /// From the left to the right of the person, level.
    fn side(&self) -> Vec3 {
        let hip = |bone| self.bone(bone).unwrap_or_default();
        let side = hip(B::RightUpperLeg) - hip(B::LeftUpperLeg);
        side.with_y(0.0).normalize_or(Vec3::NEG_X)
    }

    /// Nodes by name, for the names that only one has.
    fn by_name(&self) -> HashMap<&'a str, usize> {
        let mut all: HashMap<&str, Option<usize>> = HashMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            all.entry(&node.name)
                .and_modify(|found| *found = None)
                .or_insert(Some(index));
        }
        all.remove("");
        let single = all
            .into_iter()
            .filter_map(|(name, index)| Some((name, index?)));
        single.collect()
    }
}

/// Where each node that `source` moves is in `target`, if they are the same.
fn same_nodes(source: &ClipSet, target: &Body<'_>) -> Option<HashMap<usize, usize>> {
    let names = target.by_name();
    let mut same: HashMap<usize, usize> = HashMap::new();
    let moved = source.clips.iter().flat_map(|clip| &clip.channels);
    // The bones that no clip moves have to be in the same pose too.
    let human = source.bones.iter().map(|(_, node)| node);
    for node in moved.map(|channel| channel.node).chain(human) {
        // All that holds it counts too.
        let mut next = Some(node);
        while let Some(index) = next
            && !same.contains_key(&index)
        {
            let own = &source.nodes[index];
            let found = *names.get(own.name.as_str())?;
            let (a, b) = (&own.rest, &target.places[found]);
            let near = a.translation.abs_diff_eq(b.translation, 1e-3)
                && angle(a.rotation, b.rotation) < 2e-3
                && a.scale.abs_diff_eq(b.scale, 1e-3);
            if !near || own.parent.is_some() != target.nodes[found].parent.is_some() {
                return None;
            }
            same.insert(index, found);
            next = own.parent;
        }
    }
    let connected = same.iter().all(|(&from, &to)| {
        let above = source.nodes[from].parent.map(|parent| same[&parent]);
        above == target.nodes[to].parent
    });
    connected.then_some(same)
}

/// Keeps in the pose of reference what `clip` does not move, where the model
/// rests in another.
fn hold(clip: &mut Clip, target: &Body<'_>) {
    let mut has = vec![[false; 3]; target.nodes.len()];
    for channel in &clip.channels {
        has[channel.node][kind(&channel.values)] = true;
    }
    for (index, node) in target.nodes.iter().enumerate() {
        let (now, rest) = (&target.places[index], &node.rest);
        for (moved, values) in [
            (
                now.translation != rest.translation,
                Values::Translation(vec![now.translation]),
            ),
            (
                now.rotation != rest.rotation,
                Values::Rotation(vec![now.rotation]),
            ),
            (now.scale != rest.scale, Values::Scale(vec![now.scale])),
        ] {
            if moved && !has[index][kind(&values)] {
                clip.channels.push(Channel {
                    node: index,
                    times: vec![0.0],
                    values,
                    steps: false,
                });
            }
        }
    }
}

/// A node of the model that follows one of the source.
struct Pair {
    target: usize,
    source: usize,
    /// The closest pair above, in the model.
    above: Option<usize>,
    /// From the node above to that pair, or to the root: turn and matrix, at
    /// reference.
    between: (Quat, Mat4),
    /// What turns the source into the target.
    fit: Quat,
    /// It also moves: the hips, and what holds them.
    carries: bool,
    /// Where it is, at reference.
    at: Vec3,
}

struct Solver<'a> {
    source: Body<'a>,
    target: Body<'a>,
    pairs: Vec<Pair>,
    /// Turns the directions of the source into those of the target.
    facing: Quat,
    /// Of the legs of the target to those of the source.
    size: f32,
}

impl<'a> Solver<'a> {
    fn new(source: Body<'a>, target: Body<'a>) -> Self {
        let facing = Quat::from_rotation_arc(source.side(), target.side());
        // Both are level, and so is the turn, unless they are opposite: then
        // any axis would do for it.
        let facing = if source.side().dot(target.side()) < -0.9999 {
            Quat::from_rotation_y(std::f32::consts::PI)
        } else {
            facing
        };
        let mut from: HashMap<usize, usize> = HashMap::new();
        for (bone, node) in target.bones.iter() {
            if let Some(source) = source.bones.get(bone) {
                from.insert(node, source);
            }
        }
        // Weapons, twists and other bones that both call the same.
        let human: Vec<usize> = source.bones.iter().map(|(_, node)| node).collect();
        let named = source.by_name();
        for (name, node) in target.by_name() {
            if let Some(&source) = named.get(name)
                && !human.contains(&source)
                && !target.bones.iter().any(|(_, bone)| bone == node)
            {
                from.insert(node, source);
            }
        }

        // How much each bone turns to have the pose of reference of the source.
        let bone_of: HashMap<usize, B> = target.bones.iter().map(|(b, node)| (node, b)).collect();
        let mut aligned: Vec<Quat> = Vec::with_capacity(target.nodes.len());
        for (index, node) in target.nodes.iter().enumerate() {
            let above = node.parent.map_or(Quat::IDENTITY, |parent| aligned[parent]);
            aligned.push(match bone_of.get(&index) {
                // The soles stay as flat as they were, whatever the legs do.
                Some(B::LeftFoot | B::RightFoot) => Quat::IDENTITY,
                Some(bone) => {
                    let next = LIMBS.iter().find_map(|[upper, lower, end]| {
                        let along = [(upper, lower), (lower, end)];
                        along
                            .iter()
                            .find(|(from, _)| *from == bone)
                            .map(|&(_, to)| *to)
                    });
                    let along = |body: &Body<'_>| {
                        let to = body.bone(next?)? - body.bone(*bone)?;
                        to.try_normalize()
                    };
                    match (along(&source), along(&target)) {
                        (Some(from), Some(to)) => {
                            Quat::from_rotation_arc((above * to).normalize(), facing * from) * above
                        }
                        _ => above,
                    }
                }
                None => above,
            });
        }

        let hips = target.bones.get(B::Hips);
        let holds_hips: Vec<usize> = hips
            .map(|hips| target.up(hips).collect())
            .unwrap_or_default();
        let mut pairs: Vec<Pair> = Vec::new();
        let mut pair_of: HashMap<usize, usize> = HashMap::new();
        for (index, &aligned) in aligned.iter().enumerate() {
            let Some(&source_node) = from.get(&index) else {
                continue;
            };
            let parent = target.nodes[index].parent;
            let above = parent.and_then(|parent| {
                target
                    .up(parent)
                    .find_map(|node| pair_of.get(&node).copied())
            });
            let (turn, matrix) = parent.map_or((Quat::IDENTITY, Mat4::IDENTITY), |parent| {
                (target.turns[parent], target.worlds[parent])
            });
            let between = match above.map(|above: usize| pairs[above].target) {
                Some(above) => (
                    target.turns[above].inverse() * turn,
                    target.worlds[above].inverse() * matrix,
                ),
                None => (turn, matrix),
            };
            let fit = source.turns[source_node].inverse()
                * facing.inverse()
                * aligned
                * target.turns[index];
            pair_of.insert(index, pairs.len());
            pairs.push(Pair {
                target: index,
                source: source_node,
                above,
                between,
                fit: fit.normalize(),
                carries: holds_hips.contains(&index),
                at: target.at(index),
            });
        }
        let size = target.leg() / source.leg();
        let mut solver = Self {
            source,
            target,
            pairs,
            facing,
            size,
        };
        solver.lift();
        solver
    }

    /// Raises the hips by as much as changing the pose of the legs lowered them.
    fn lift(&mut self) {
        let Some(hips) = self.target.bones.get(B::Hips) else {
            return;
        };
        let still = Clip::new(String::new(), Vec::new());
        let moves = Moves::new(&self.source, &still);
        let mut places = self.target.places.clone();
        for index in 0..self.pairs.len() {
            places[self.pairs[index].target].rotation = self.turn(&moves, index, 0.0);
        }
        let mut worlds = Vec::new();
        crate::reduce::connect(self.target.nodes, &places, &mut worlds);
        let lowest = |worlds: &[Mat4]| {
            [B::LeftFoot, B::RightFoot]
                .iter()
                .filter_map(|&foot| self.target.bones.get(foot))
                .map(|node| worlds[node].w_axis.y)
                .fold(f32::INFINITY, f32::min)
        };
        let lift = lowest(&self.target.worlds) - lowest(&worlds);
        if lift.is_finite() {
            for pair in self.pairs.iter_mut().filter(|pair| pair.target == hips) {
                pair.at.y += lift;
            }
        }
    }

    /// Of a bone of the target, in the world.
    fn world_turn(&self, moves: &Moves<'_>, pair: usize, time: f32) -> Quat {
        let pair = &self.pairs[pair];
        self.facing * moves.turn(pair.source, time) * pair.fit
    }

    /// Of a bone of the target, from the node that holds it.
    fn turn(&self, moves: &Moves<'_>, index: usize, time: f32) -> Quat {
        let pair = &self.pairs[index];
        let held = match pair.above {
            Some(above) => self.world_turn(moves, above, time) * pair.between.0,
            None => pair.between.0,
        };
        (held.inverse() * self.world_turn(moves, index, time)).normalize()
    }

    fn world_place(&self, moves: &Moves<'_>, index: usize, time: f32) -> Vec3 {
        let pair = &self.pairs[index];
        let went = moves.at(pair.source, time) - self.source.at(pair.source);
        pair.at + self.facing * went * self.size
    }

    fn place(&self, moves: &Moves<'_>, index: usize, time: f32) -> Vec3 {
        let pair = &self.pairs[index];
        let held = match pair.above {
            Some(above) => {
                let over = &self.pairs[above];
                let (scale, _, _) = self.target.worlds[over.target].to_scale_rotation_translation();
                let world = Mat4::from_scale_rotation_translation(
                    scale,
                    self.world_turn(moves, above, time),
                    self.world_place(moves, above, time),
                );
                world * pair.between.1
            }
            None => pair.between.1,
        };
        held.inverse()
            .transform_point3(self.world_place(moves, index, time))
    }

    /// Takes from `left` the bones that it looks at.
    fn clip(&self, clip: &Clip, left: &mut usize) -> Result<Clip, AdaptError> {
        let moves = Moves::new(&self.source, clip);
        let mut channels = Vec::new();
        let mut sampled = false;
        for (index, pair) in self.pairs.iter().enumerate() {
            // What moves this bone against the one above it: the nodes from each
            // of them up to where they meet.
            let own: Vec<usize> = self.source.up(pair.source).collect();
            let above: Vec<usize> = pair
                .above
                .map(|above| self.source.up(self.pairs[above].source).collect())
                .unwrap_or_default();
            // Both go up to the root, and so they end in the same nodes.
            let ends = own.iter().rev().zip(above.iter().rev());
            let same = ends.take_while(|(a, b)| a == b).count();
            let between = [&own[..own.len() - same], &above[..above.len() - same]].concat();
            let mut spend = |times: &[f32]| {
                let work = times.len().saturating_mul(own.len() + above.len());
                *left = left.checked_sub(work).ok_or(AdaptError::TooMuch)?;
                Ok(())
            };
            let turning: Vec<&Channel> = between.iter().filter_map(|&n| moves.of(n, 1)).collect();
            let (times, steps, dense) = instants(&turning, clip.duration);
            sampled |= dense;
            spend(&times)?;
            let turns = times.iter().map(|&time| self.turn(&moves, index, time));
            channels.push(Channel {
                node: pair.target,
                values: Values::Rotation(turns.collect()),
                times,
                steps,
            });

            if pair.carries {
                let held = own[1..].iter().flat_map(|&node| moves.all(node));
                let moving: Vec<&Channel> =
                    moves.of(pair.source, 0).into_iter().chain(held).collect();
                let (times, steps, dense) = instants(&moving, clip.duration);
                sampled |= dense;
                spend(&times)?;
                let places = times.iter().map(|&time| self.place(&moves, index, time));
                channels.push(Channel {
                    node: pair.target,
                    values: Values::Translation(places.collect()),
                    times,
                    steps,
                });
            }
        }
        let mut adapted = Clip {
            name: clip.name.clone(),
            duration: clip.duration,
            channels,
        };
        if sampled {
            adapted.channels = reduce_channels(self.target.nodes, &adapted);
        } else {
            // Those that never leave the rest cost and give nothing.
            adapted.channels.retain(|channel| {
                let rest = &self.target.nodes[channel.node].rest;
                match &channel.values {
                    Values::Translation(keys) => {
                        !keys.iter().all(|k| k.abs_diff_eq(rest.translation, 1e-6))
                    }
                    Values::Rotation(keys) => !keys.iter().all(|k| angle(*k, rest.rotation) < 1e-4),
                    Values::Scale(_) => true,
                }
            });
        }
        // `hold` looks at the rest of the model, and so it only adds a channel
        // where the pose of reference is another.
        self.hold_others(&mut adapted);
        lasting(&mut adapted, self.target.nodes, clip.duration);
        Ok(adapted)
    }

    fn hold_others(&self, clip: &mut Clip) {
        // A pair whose channel was dropped is at rest, which may not be the
        // reference: only the others are held.
        let ours = |node, values: &Values| {
            let pair = self.pairs.iter().find(|pair| pair.target == node);
            pair.is_some_and(|pair| match values {
                Values::Rotation(_) => true,
                Values::Translation(_) => pair.carries,
                Values::Scale(_) => false,
            })
        };
        let before = clip.channels.len();
        hold(clip, &self.target);
        let mut index = 0;
        clip.channels.retain(|channel| {
            index += 1;
            index <= before || !ours(channel.node, &channel.values)
        });
    }
}

/// The moments to look at `channels` in, whether the value steps from one to the
/// other, and whether they are more than the keys of a single channel, which
/// carry over exactly.
fn instants(channels: &[&Channel], duration: f32) -> (Vec<f32>, bool, bool) {
    // A single key only sets a value.
    let mut moving = channels.iter().filter(|channel| channel.times.len() > 1);
    let (Some(first), second) = (moving.next(), moving.next()) else {
        return (vec![0.0], false, false);
    };
    if second.is_none() {
        return (first.times.clone(), first.steps, false);
    }
    let keys = channels.iter().flat_map(|channel| &channel.times).copied();
    let count = ((duration * SAMPLES).ceil() as usize).min(MAX_SAMPLES);
    let even = (0..=count).map(|sample| duration * (sample as f32 / count.max(1) as f32));
    let mut times: Vec<f32> = keys.chain(even).collect();
    times.sort_by(f32::total_cmp);
    times.dedup_by(|a, b| *a - *b < 1e-4);
    (times, false, true)
}

/// A skeleton that plays a clip.
struct Moves<'a> {
    body: &'a Body<'a>,
    /// Move, turn and scale of each node.
    channels: Vec<[Option<&'a Channel>; 3]>,
}

impl<'a> Moves<'a> {
    fn new(body: &'a Body<'a>, clip: &'a Clip) -> Self {
        let mut channels = vec![[None; 3]; body.nodes.len()];
        for channel in &clip.channels {
            channels[channel.node][kind(&channel.values)] = Some(channel);
        }
        Self { body, channels }
    }

    fn of(&self, node: usize, kind: usize) -> Option<&'a Channel> {
        self.channels[node][kind]
    }

    fn all(&self, node: usize) -> impl Iterator<Item = &'a Channel> + use<'a> {
        self.channels[node].into_iter().flatten()
    }

    fn local(&self, node: usize, time: f32) -> Placement {
        let mut place = self.body.places[node];
        for channel in self.all(node) {
            channel.apply(&mut place, time);
        }
        place
    }

    fn turn(&self, node: usize, time: f32) -> Quat {
        let mut turn = Quat::IDENTITY;
        for node in self.body.up(node) {
            turn = self.local(node, time).rotation * turn;
        }
        turn.normalize()
    }

    fn at(&self, node: usize, time: f32) -> Vec3 {
        let mut at = Vec3::ZERO;
        for node in self.body.up(node) {
            at = self.local(node, time).matrix().transform_point3(at);
        }
        at
    }
}
