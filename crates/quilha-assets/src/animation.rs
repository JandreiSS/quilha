//! Clips: how the nodes of a skeleton move over time.

use std::collections::HashMap;

use glam::{Quat, Vec3, Vec4};
use gltf::json::Index;
use gltf::json::accessor::{Accessor, ComponentType, Type};
use gltf::json::animation::{Animation, Interpolation, Property};
use gltf::json::validation::Checked;
use serde_json::value::RawValue;

use crate::accessor::Buffers;
use crate::error::{Fail, malformed, short, unsupported};
use crate::mesh::F32_ONLY;
use crate::scene::rotation;

pub(crate) const MAX_CLIPS: usize = 256;
pub(crate) const MAX_KEYS: usize = 1 << 22;
/// Rotations may be stored as normalized integers.
const ROTATION: [ComponentType; 5] = [
    ComponentType::F32,
    ComponentType::I8,
    ComponentType::U8,
    ComponentType::I16,
    ComponentType::U16,
];

#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub name: String,
    /// Time of the last key, in seconds. It is 0 for a clip that is a still pose.
    pub duration: f32,
    /// Never empty.
    pub channels: Vec<Channel>,
}

impl Clip {
    /// The duration is the time of the last key.
    pub(crate) fn new(name: String, channels: Vec<Channel>) -> Self {
        let duration = channels
            .iter()
            .filter_map(|channel| channel.times.last().copied())
            .fold(0.0, f32::max);
        Self {
            name,
            duration,
            channels,
        }
    }
}

/// Moves one property of a node, which stays at rest where no channel moves it.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// Index to [`Model::nodes`](crate::Model::nodes).
    pub node: usize,
    /// In seconds, increasing, not negative and never empty. Before the first
    /// one and after the last one, the value is the nearest.
    pub times: Vec<f32>,
    /// One value for each time.
    pub values: Values,
    /// Keep each value until the next time instead of blending them.
    pub steps: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Values {
    Translation(Vec<Vec3>),
    /// Unit quaternions.
    Rotation(Vec<Quat>),
    Scale(Vec<Vec3>),
}

/// Reads the clips that move `nodes`, a map from the nodes of the file to the
/// ones of the model.
pub(crate) fn load(
    buffers: &mut Buffers,
    animations: &RawValue,
    nodes: &HashMap<usize, usize>,
    max_name: usize,
) -> Result<Vec<Clip>, Fail> {
    let Ok(sources) = serde_json::from_str::<Vec<&RawValue>>(animations.get()) else {
        tracing::warn!("the list of animations is not valid and is ignored");
        return Ok(Vec::new());
    };
    let mut clips = Vec::new();
    let mut left = MAX_KEYS;
    for (i, source) in sources.into_iter().enumerate() {
        // Extensions may leave out what the specification requires.
        let source: Animation = match serde_json::from_str(source.get()) {
            Ok(source) => source,
            Err(error) => {
                let error = short(&error.to_string());
                tracing::warn!("animation {i} cannot be read and is ignored: {error}");
                continue;
            }
        };
        let name: String = match &source.name {
            Some(name) => name.chars().take(max_name).collect(),
            None => format!("animation {i}"),
        };
        let channels = channels(buffers, &source, nodes, &name, &mut left)?;
        if channels.is_empty() {
            tracing::warn!("animation `{name}` moves no joint and is ignored");
            continue;
        }
        if clips.len() == MAX_CLIPS {
            return Err(unsupported(format!(
                "the model has more than {MAX_CLIPS} animations; split it"
            )));
        }
        clips.push(Clip::new(name, channels));
    }
    Ok(clips)
}

fn channels(
    buffers: &mut Buffers,
    source: &Animation,
    nodes: &HashMap<usize, usize>,
    name: &str,
    left: &mut usize,
) -> Result<Vec<Channel>, Fail> {
    let mut channels = Vec::new();
    let (mut ignored, mut cubic) = (0, false);
    for channel in &source.channels {
        let node = nodes.get(&channel.target.node.value());
        let (Some(&node), Checked::Valid(property)) = (node, channel.target.path) else {
            ignored += 1;
            continue;
        };
        if property == Property::MorphTargetWeights {
            ignored += 1;
            continue;
        }
        let sampler = source
            .samplers
            .get(channel.sampler.value())
            .ok_or_else(|| {
                malformed(format!(
                    "animation `{name}` has no sampler {}",
                    channel.sampler
                ))
            })?;
        let Checked::Valid(interpolation) = sampler.interpolation else {
            return Err(malformed(format!(
                "animation `{name}` has an unknown interpolation"
            )));
        };

        let times: Vec<f32> = buffers
            .floats::<1>(sampler.input, "a key time", Type::Scalar, &F32_ONLY, *left)?
            .into_iter()
            .map(|[time]| time)
            .collect();
        *left -= times.len();
        if times[0] < 0.0 || !times.is_sorted_by(|a, b| a < b) {
            return Err(malformed(format!(
                "the key times of animation `{name}` are negative or do not increase"
            )));
        }

        // Each cubic key is a tangent, the value and another tangent.
        let (width, offset) = match interpolation {
            Interpolation::CubicSpline => (3, 1),
            Interpolation::Linear | Interpolation::Step => (1, 0),
        };
        cubic |= width == 3;
        let expected = times.len() * width;
        let found = buffers.accessor(sampler.output)?.count.0;
        if found != expected as u64 {
            return Err(malformed(format!(
                "a channel of animation `{name}` has {found} values where its key times need \
                 {expected}"
            )));
        }
        let mut vectors = |index: Index<Accessor>, what| -> Result<Vec<Vec3>, Fail> {
            let values = buffers.floats::<3>(index, what, Type::Vec3, &F32_ONLY, expected)?;
            let values = values.into_iter().skip(offset).step_by(width);
            Ok(values.map(Vec3::from).collect())
        };
        let values = match property {
            Property::Translation => {
                Values::Translation(vectors(sampler.output, "an animated translation")?)
            }
            Property::Scale => Values::Scale(vectors(sampler.output, "an animated scale")?),
            _ => {
                let what = "an animated rotation";
                let values =
                    buffers.floats::<4>(sampler.output, what, Type::Vec4, &ROTATION, expected)?;
                let values = values.into_iter().skip(offset).step_by(width);
                Values::Rotation(values.map(|value| rotation(Vec4::from(value))).collect())
            }
        };
        channels.push(Channel {
            node,
            times,
            values,
            steps: interpolation == Interpolation::Step,
        });
    }
    if ignored > 0 {
        tracing::warn!(
            "{ignored} channels of animation `{name}` are ignored: only the position, rotation \
             and scale of joints are supported"
        );
    }
    if cubic {
        tracing::warn!(
            "animation `{name}` has cubic curves, which are not supported yet: its keys are \
             joined by straight lines"
        );
    }
    Ok(channels)
}
