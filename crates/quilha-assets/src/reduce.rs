//! Leaves out of a clip the channels that do not move and the keys that the
//! interpolation gives back.

use glam::{Mat4, Quat, Vec3};

use crate::{Channel, Clip, Node, Placement, Values};

/// The most that reducing a clip may move any point of the body.
const MAX_ERROR: f32 = 1e-3;
/// How far from a bone, at least, there is a mesh for it to move.
const MARGIN: f32 = 0.1;
/// What rotations are written in: a part of 32767.
const STEPS: f32 = 32767.0;

/// What [`reduce`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reduction {
    pub keys_before: usize,
    pub keys_after: usize,
    /// How far, in meters, a bone or a point 10 cm away from it got from where
    /// it was, over all the keys of the original and between them.
    pub max_error: f32,
}

/// Reduces `clip` so that nothing moves more than a millimeter, and measures it.
/// If that cannot be, all the keys stay and only the turns are rounded.
pub fn reduce(nodes: &[Node], clip: &Clip) -> (Clip, Reduction) {
    let reach = Reach::new(nodes);
    let keys = |clip: &Clip| clip.channels.iter().map(|c| c.times.len()).sum();
    // The errors of the bones of a chain add up.
    let mut allowed = MAX_ERROR / 4.0;
    loop {
        let reduced = reduce_by(nodes, clip, &reach, allowed);
        let max_error = error(nodes, clip, &reduced);
        if max_error <= MAX_ERROR || allowed == 0.0 {
            let reduction = Reduction {
                keys_before: keys(clip),
                keys_after: keys(&reduced),
                max_error,
            };
            return (reduced, reduction);
        }
        allowed = if allowed < 1e-5 { 0.0 } else { allowed / 2.0 };
    }
}

/// How much a change in a node shows, at rest.
struct Reach {
    /// From each node to the farthest one below it, and a bit more, in meters.
    arms: Vec<f32>,
    /// Meters in a unit of what holds each node.
    units: Vec<f32>,
}

impl Reach {
    fn new(nodes: &[Node]) -> Self {
        let mut units: Vec<f32> = Vec::with_capacity(nodes.len());
        for node in nodes {
            units.push(node.parent.map_or(1.0, |parent| {
                units[parent] * nodes[parent].rest.scale.abs().max_element()
            }));
        }
        let mut arms = vec![MARGIN; nodes.len()];
        for (index, node) in nodes.iter().enumerate().rev() {
            if let Some(parent) = node.parent {
                let far = arms[index] + node.rest.translation.length() * units[index];
                arms[parent] = arms[parent].max(far);
            }
        }
        Self { arms, units }
    }
}

/// Between two turns. The arc cosine of `Quat::angle_between` is off by half a
/// thousandth for small angles, which is more than what is looked for here.
pub(crate) fn angle(a: Quat, b: Quat) -> f32 {
    let b = if a.dot(b) < 0.0 { -b } else { b };
    4.0 * ((a - b).length() / 2.0).min(1.0).asin()
}

pub(crate) fn round(turn: Quat) -> [i16; 4] {
    turn.to_array()
        .map(|part| (part * STEPS).round().clamp(-STEPS, STEPS) as i16)
}

/// As it is read back.
fn rounded(turn: Quat) -> Quat {
    let [x, y, z, w] = round(turn).map(|part| f32::from(part) / STEPS);
    Quat::from_xyzw(x, y, z, w).normalize()
}

/// The channels of `clip` without what does not show, and without measuring it.
pub(crate) fn reduce_channels(nodes: &[Node], clip: &Clip) -> Vec<Channel> {
    reduce_by(nodes, clip, &Reach::new(nodes), MAX_ERROR / 8.0).channels
}

fn reduce_by(nodes: &[Node], clip: &Clip, reach: &Reach, allowed: f32) -> Clip {
    let mut channels = Vec::new();
    for channel in &clip.channels {
        let rest = &nodes[channel.node].rest;
        // Turning by an angle moves what is at the end of the bone by it.
        let arm = reach.arms[channel.node];
        let unit = reach.units[channel.node];
        let lerp = |a: Vec3, b: Vec3, part| a.lerp(b, part);
        let (times, values) = match &channel.values {
            Values::Translation(keys) => {
                let near = |a: Vec3, b: Vec3| a.distance(b) * unit <= allowed;
                let (times, keys) = thin(channel, keys, rest.translation, lerp, near);
                (times, Values::Translation(keys))
            }
            Values::Rotation(keys) => {
                let near = |a: Quat, b: Quat| angle(a, b) * arm <= allowed;
                let slerp = |a: Quat, b: Quat, part| a.slerp(b, part);
                let (times, keys) = thin(channel, keys, rest.rotation, slerp, near);
                let keys = keys.into_iter().map(rounded).collect();
                (times, Values::Rotation(keys))
            }
            Values::Scale(keys) => {
                let near = |a: Vec3, b: Vec3| a.distance(b) * arm <= allowed;
                let (times, keys) = thin(channel, keys, rest.scale, lerp, near);
                (times, Values::Scale(keys))
            }
        };
        if !times.is_empty() {
            channels.push(Channel {
                node: channel.node,
                times,
                values,
                steps: channel.steps,
            });
        }
    }
    let mut reduced = Clip::new(clip.name.clone(), channels);
    lasting(&mut reduced, nodes, clip.duration);
    reduced
}

/// The keys that matter. None at all if the value never leaves `rest`.
fn thin<T: Copy>(
    channel: &Channel,
    keys: &[T],
    rest: T,
    mix: impl Fn(T, T, f32) -> T,
    near: impl Fn(T, T) -> bool,
) -> (Vec<f32>, Vec<T>) {
    let times = &channel.times;
    if keys.iter().all(|&key| near(key, rest)) {
        return (Vec::new(), Vec::new());
    }
    if keys.iter().all(|&key| near(key, keys[0])) {
        return (vec![times[0]], vec![keys[0]]);
    }
    let mut kept = vec![false; keys.len()];
    kept[0] = true;
    if channel.steps {
        let mut last = 0;
        for index in 1..keys.len() {
            if !near(keys[index], keys[last]) {
                kept[index] = true;
                last = index;
            }
        }
    } else {
        kept[keys.len() - 1] = true;
        // Splits each stretch where it is off, until none is.
        let mut stretches = vec![(0, keys.len() - 1)];
        while let Some((from, to)) = stretches.pop() {
            let length = times[to] - times[from];
            let off = |&index: &usize| {
                let part = (times[index] - times[from]) / length;
                !near(mix(keys[from], keys[to], part), keys[index])
            };
            // The one that is off closest to the middle: halves stay short, so
            // a hostile file cannot make this take the square of its keys.
            let middle = from.midpoint(to);
            let worst = (from + 1..to)
                .filter(off)
                .min_by_key(|index| index.abs_diff(middle));
            if let Some(worst) = worst {
                kept[worst] = true;
                stretches.push((from, worst));
                stretches.push((worst, to));
            }
        }
    }
    let kept = || (0..keys.len()).filter(|&index| kept[index]);
    (
        kept().map(|index| times[index]).collect(),
        kept().map(|index| keys[index]).collect(),
    )
}

/// Makes the clip last as long as before, for it to repeat at the same pace: one
/// of its channels ends at `duration`.
pub(crate) fn lasting(clip: &mut Clip, nodes: &[Node], duration: f32) {
    if clip.channels.is_empty() {
        clip.channels.push(Channel {
            node: 0,
            times: vec![0.0],
            values: Values::Rotation(vec![nodes[0].rest.rotation]),
            steps: false,
        });
    }
    clip.duration = duration;
    let ends = |channel: &Channel| channel.times.last().is_some_and(|&last| last >= duration);
    if clip.channels.iter().any(ends) {
        return;
    }
    let channel = &mut clip.channels[0];
    if !ends(channel) {
        channel.times.push(duration);
        match &mut channel.values {
            Values::Translation(keys) | Values::Scale(keys) => keys.extend(keys.last().copied()),
            Values::Rotation(keys) => keys.extend(keys.last().copied()),
        }
    }
}

/// The largest distance between the bones, and points around them, in both
/// clips.
fn error(nodes: &[Node], before: &Clip, after: &Clip) -> f32 {
    let mut times: Vec<f32> = before
        .channels
        .iter()
        .flat_map(|channel| channel.times.iter().copied())
        .collect();
    times.sort_by(f32::total_cmp);
    times.dedup_by(|a, b| *a - *b < 1e-4);
    let between: Vec<f32> = times
        .windows(2)
        .map(|pair| (pair[0] + pair[1]) / 2.0)
        .collect();
    let rest: Vec<Placement> = nodes.iter().map(|node| node.rest).collect();
    let mut worlds = [Vec::new(), Vec::new()];
    let mut places = rest.clone();
    let mut worst: f32 = 0.0;
    for time in times.into_iter().chain(between) {
        for (clip, worlds) in [before, after].into_iter().zip(&mut worlds) {
            places.copy_from_slice(&rest);
            clip.apply(&mut places, time);
            connect(nodes, &places, worlds);
        }
        for (a, b) in worlds[0].iter().zip(&worlds[1]) {
            for side in [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z] {
                let far = |matrix: &Mat4| {
                    let to = matrix.transform_vector3(side).normalize_or_zero();
                    matrix.w_axis.truncate() + to * MARGIN
                };
                worst = worst.max(far(a).distance(far(b)));
            }
        }
    }
    worst
}

/// From each node to the root.
pub(crate) fn connect(nodes: &[Node], places: &[Placement], worlds: &mut Vec<Mat4>) {
    worlds.clear();
    for (node, place) in nodes.iter().zip(places) {
        let local = place.matrix();
        worlds.push(node.parent.map_or(local, |parent| worlds[parent] * local));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm() -> Vec<Node> {
        let node = |parent, up| Node {
            name: String::new(),
            parent,
            rest: Placement {
                translation: Vec3::Y * up,
                ..Placement::IDENTITY
            },
        };
        vec![node(None, 0.0), node(Some(0), 0.3), node(Some(1), 0.3)]
    }

    #[test]
    fn what_the_interpolation_gives_back_goes_away() {
        let times: Vec<f32> = (0..=60).map(|key| key as f32 / 30.0).collect();
        let channel = |node, values| Channel {
            node,
            times: times.clone(),
            values,
            steps: false,
        };
        let turns = |angle: fn(f32) -> f32| {
            let turns = times.iter().map(|&time| Quat::from_rotation_z(angle(time)));
            Values::Rotation(turns.collect())
        };
        let still = Values::Translation(vec![Vec3::Y * 0.3; times.len()]);
        let clip = Clip::new(
            "wave".into(),
            vec![
                channel(0, turns(|time| time)),
                channel(1, turns(|time| time.sin())),
                channel(1, still),
                channel(2, turns(|_| 0.5)),
            ],
        );
        let nodes = arm();
        let (reduced, report) = reduce(&nodes, &clip);
        let counts: Vec<_> = reduced.channels.iter().map(|c| c.times.len()).collect();
        assert_eq!((counts.len(), counts[0], counts[2]), (3, 2, 1));
        assert!((4..40).contains(&counts[1]), "{counts:?}");
        assert_eq!(reduced.duration, clip.duration);
        assert_eq!(report.keys_before, 61 * 4);
        assert!(report.max_error > 0.0 && report.max_error <= MAX_ERROR);
    }

    /// Some files are in centimeters, below a node that scales them.
    #[test]
    fn the_millimeter_is_the_one_of_the_world() {
        let mut nodes = arm();
        nodes[0].rest.scale = Vec3::splat(100.0);
        for node in &mut nodes[1..] {
            node.rest.translation /= 100.0;
        }
        let times: Vec<f32> = (0..=60).map(|key| key as f32 / 30.0).collect();
        // Up to 1 cm in the world, and a tenth of a millimeter in the file.
        let goes = times.iter().map(|time| Vec3::X * 1e-4 * time.sin());
        let channel = Channel {
            node: 1,
            values: Values::Translation(goes.collect()),
            times,
            steps: false,
        };
        let clip = Clip::new("shake".into(), vec![channel]);
        assert!(reduce(&nodes, &clip).1.max_error <= MAX_ERROR);
        let channels = reduce_channels(&nodes, &clip);
        assert!(error(&nodes, &clip, &Clip::new("shake".into(), channels)) <= MAX_ERROR);
    }

    #[test]
    fn a_still_clip_keeps_its_time() {
        let nodes = arm();
        let still = Channel {
            node: 1,
            times: vec![0.0, 2.5],
            values: Values::Rotation(vec![Quat::IDENTITY; 2]),
            steps: false,
        };
        let (reduced, report) = reduce(&nodes, &Clip::new("still".into(), vec![still]));
        assert_eq!(reduced.duration, 2.5);
        assert_eq!(reduced.channels[0].times, [0.0, 2.5]);
        assert!(report.max_error < 1e-6);
    }
}
