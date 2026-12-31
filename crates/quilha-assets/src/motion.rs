//! Clips with the skeleton they were made for, apart from any mesh.

use std::path::Path;

use glam::{Mat4, Quat, Vec3};

use crate::bones::{Bones, HumanBone, correct_from};
use crate::error::{AssetError, Fail};
use crate::reduce::angle;
use crate::skin::worlds;
use crate::{Clip, Node, Placement, Skin, Values, gltf_import, source};

/// What a file of clips has.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClipSet {
    /// At rest they are in the pose that the mesh was made in, or close to it.
    pub nodes: Vec<Node>,
    pub bones: Bones,
    /// Their channels move `nodes`.
    pub clips: Vec<Clip>,
}

/// What a file has before the pose of its nodes is settled.
#[derive(Default)]
pub(crate) struct Motion {
    pub nodes: Vec<Node>,
    /// Where each node was when it was bound to a mesh, if known.
    pub binds: Vec<Option<Mat4>>,
    pub clips: Vec<Clip>,
    /// Written by Quilha along with the clips.
    pub bones: Option<Bones>,
}

/// Loads the clips of a `.clip`, `.gltf` or `.glb` file. A mesh is not needed.
/// The map of bones beside the file counts (see [`bones_path`](crate::bones_path)).
pub fn load_clips(path: &Path) -> Result<ClipSet, AssetError> {
    load(path, |bytes, base| gltf_import::motion(bytes, Some(base)))
}

/// [`load_clips`] that also takes an `.fbx`. It is for tools: apart, so that a
/// game that only calls the other does not bring the code that reads FBX.
#[cfg(feature = "fbx")]
pub fn load_motion(path: &Path) -> Result<ClipSet, AssetError> {
    if crate::is_fbx(path) {
        load(path, |bytes, _| crate::fbx_import::motion(bytes))
    } else {
        load_clips(path)
    }
}

fn load(
    path: &Path,
    read: impl FnOnce(&[u8], &Path) -> Result<Motion, Fail>,
) -> Result<ClipSet, AssetError> {
    let name = path.display().to_string();
    let _span = tracing::warn_span!("clips", file = %name).entered();
    let bytes = source::read_file(path, source::MAX_BYTES).map_err(|cause| AssetError::Read {
        file: name.clone(),
        path: name.clone(),
        cause,
    })?;
    let base = path.parent().unwrap_or(Path::new(""));
    let mut motion = read(&bytes, base).map_err(|fail| fail.in_file(name))?;
    // The pose of reference depends on which bones are the ones of a person.
    let mut bones = motion.take_bones();
    correct_from(path, &motion.nodes, &mut bones)?;
    Ok(settle(motion, bones))
}

/// Parses a `.clip`, `.gltf` or `.glb` already in memory.
pub fn parse_clips(bytes: &[u8]) -> Result<ClipSet, AssetError> {
    let motion = gltf_import::motion(bytes, None);
    let mut motion = motion.map_err(|fail| fail.in_file("<clips in memory>".into()))?;
    let bones = motion.take_bones();
    Ok(settle(motion, bones))
}

impl Motion {
    fn take_bones(&mut self) -> Bones {
        let written = self.bones.take();
        written.unwrap_or_else(|| Bones::recognize(&self.nodes))
    }
}

fn settle(motion: Motion, bones: Bones) -> ClipSet {
    let Motion {
        mut nodes,
        binds,
        mut clips,
        ..
    } = motion;
    let before: Vec<Placement> = nodes.iter().map(|node| node.rest).collect();
    let places = bound(&before, &nodes, &binds, &bones);
    for (node, place) in nodes.iter_mut().zip(places) {
        node.rest = place;
    }
    // What a clip does not move stays where it was, not where it was bound.
    for clip in &mut clips {
        let mut has = vec![[false; 3]; nodes.len()];
        for channel in &clip.channels {
            has[channel.node][kind(&channel.values)] = true;
        }
        let mut still = Vec::new();
        for (index, (node, before)) in nodes.iter().zip(&before).enumerate() {
            let now = &node.rest;
            let mut keep = |moved: bool, values: Values| {
                if moved && !has[index][kind(&values)] {
                    still.push(crate::Channel {
                        node: index,
                        times: vec![0.0],
                        values,
                        steps: false,
                    });
                }
            };
            keep(
                !now.translation.abs_diff_eq(before.translation, 1e-5),
                Values::Translation(vec![before.translation]),
            );
            keep(
                angle(now.rotation, before.rotation) > 1e-3,
                Values::Rotation(vec![before.rotation]),
            );
            keep(
                !now.scale.abs_diff_eq(before.scale, 1e-5),
                Values::Scale(vec![before.scale]),
            );
        }
        clip.channels.extend(still);
        clip.channels.sort_by_key(|channel| channel.node);
    }
    ClipSet {
        nodes,
        bones,
        clips,
    }
}

/// Move, turn or scale.
pub(crate) fn kind(values: &Values) -> usize {
    match values {
        Values::Translation(_) => 0,
        Values::Rotation(_) => 1,
        Values::Scale(_) => 2,
    }
}

/// Where `skins` say that the nodes were when the mesh was made.
pub(crate) fn binds(count: usize, skins: &[Skin]) -> Vec<Option<Mat4>> {
    let mut binds = vec![None; count];
    for skin in skins {
        for (&joint, inverse) in skin.joints.iter().zip(&skin.inverse_binds) {
            let bind = inverse.inverse();
            if binds[joint].is_none() && bind.is_finite() {
                binds[joint] = Some(bind);
            }
        }
    }
    binds
}

/// The nodes as they were bound to the mesh, relative to their parents. A file
/// may keep its skeleton in the middle of a movement instead. Where the binds do
/// not stand like a person, or at another size, it is the rest of the file.
pub(crate) fn bound(
    rest: &[Placement],
    nodes: &[Node],
    binds: &[Option<Mat4>],
    bones: &Bones,
) -> Vec<Placement> {
    if binds.iter().all(Option::is_none) {
        return rest.to_vec();
    }
    let mut places = Vec::with_capacity(rest.len());
    let mut all: Vec<Mat4> = Vec::with_capacity(rest.len());
    for (index, node) in nodes.iter().enumerate() {
        let above = node.parent.map_or(Mat4::IDENTITY, |parent| all[parent]);
        let bind = binds.get(index).copied().flatten();
        let local = bind.map(|bind| above.inverse() * bind);
        let place = local.and_then(|local| place_of(local, &rest[index]));
        let place = place.unwrap_or(rest[index]);
        all.push(above * place.matrix());
        places.push(place);
    }
    let old = worlds(nodes);
    let height = |all: &[Mat4]| {
        let at = |bone| Some(all[bones.get(bone)?].w_axis.truncate());
        let (hips, foot) = (at(HumanBone::Hips)?, at(HumanBone::LeftFoot)?);
        Some(hips - foot)
    };
    let stands = match (height(&all), height(&old)) {
        (Some(new), Some(old)) => {
            let ratio = new.length() / old.length();
            new.y > 0.85 * new.length() && (0.5..2.0).contains(&ratio)
        }
        // It is not a person: nothing will be adapted.
        _ => false,
    };
    if stands { places } else { rest.to_vec() }
}

/// `None` if `local` is not a move, a turn and a scale. Where it only differs
/// from `rest` by rounding, it is `rest`.
fn place_of(local: Mat4, rest: &Placement) -> Option<Placement> {
    if local.abs_diff_eq(rest.matrix(), 1e-4) {
        return Some(*rest);
    }
    let (scale, rotation, translation) = local.to_scale_rotation_translation();
    let place = Placement {
        translation,
        rotation: rotation.normalize(),
        scale,
    };
    let exact = place.matrix().is_finite() && place.matrix().abs_diff_eq(local, 1e-2);
    exact.then_some(place)
}

impl Placement {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
}

impl Clip {
    /// Moves what the clip moves, at `time` seconds. Before the first key of a
    /// channel and after the last one, the value is the nearest.
    pub fn apply(&self, nodes: &mut [Placement], time: f32) {
        for channel in &self.channels {
            channel.apply(&mut nodes[channel.node], time);
        }
    }
}

impl crate::Channel {
    pub(crate) fn apply(&self, node: &mut Placement, time: f32) {
        let Self { times, steps, .. } = self;
        let after = times.partition_point(|&key| key <= time);
        let from = after.saturating_sub(1);
        let to = if after == 0 || *steps || after == times.len() {
            from
        } else {
            after
        };
        let part = if to == from {
            0.0
        } else {
            (time - times[from]) / (times[to] - times[from])
        };
        match &self.values {
            Values::Translation(keys) => node.translation = keys[from].lerp(keys[to], part),
            Values::Rotation(keys) => node.rotation = keys[from].slerp(keys[to], part),
            Values::Scale(keys) => node.scale = keys[from].lerp(keys[to], part),
        }
    }
}
