//! How a clip walks: what whoever plays it needs so that no foot slides.

use std::f32::consts::TAU;

use glam::{Mat4, Vec3};

use crate::reduce::connect;
use crate::{Bones, Clip, HumanBone as B, Node, Placement};

/// Moments of a clip that are looked at.
const MOMENTS: usize = 120;
/// The most steps of each foot that are looked for in a clip.
const MOST_CYCLES: usize = 4;
/// Meters per second below which the feet of a clip go nowhere.
const SLOWEST: f32 = 0.1;
/// Seconds. Nothing walks in less.
const SHORTEST: f32 = 0.1;
/// Parts of the length of a leg: how far above the lowest it gets a foot still
/// is on the ground, and what is less than a step.
const GROUND: f32 = 0.04;
const STEP: f32 = 0.02;

/// How a clip walks, in meters of the model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gait {
    /// Meters per second of the ground under the feet.
    pub speed: f32,
    /// Meters gone in a cycle: a step of each foot.
    pub stride: f32,
    /// How many cycles there are in the clip.
    pub cycles: u32,
    /// The cycle in which the clip starts, from 0 to 1. In 0, the left foot is
    /// the farthest ahead of the other.
    pub phase: f32,
    /// Where it goes: horizontal and of unit length.
    pub heading: Vec3,
}

/// Where a body at rest looks: horizontal and of unit length. `None` if its legs
/// are not known.
pub fn front(nodes: &[Node], bones: &Bones) -> Option<Vec3> {
    let rest = Moment::rest(nodes);
    let leg = |bone| Some(rest.at(bones.get(bone)?));
    let left = leg(B::LeftUpperLeg)? - leg(B::RightUpperLeg)?;
    left.cross(Vec3::Y).with_y(0.0).try_normalize()
}

/// How far the hips are taken sideways or ahead from the start to the end of the
/// clip, in the model. A clip that walks in its place gives zero.
pub fn drift(clip: &Clip, nodes: &[Node], bones: &Bones) -> Vec3 {
    let Some(hips) = bones.get(B::Hips) else {
        return Vec3::ZERO;
    };
    let mut moment = Moment::rest(nodes);
    moment.go(clip, nodes, 0.0);
    let start = moment.at(hips);
    moment.go(clip, nodes, clip.duration);
    let gone = (moment.at(hips) - start).with_y(0.0);
    let small = leg_length(nodes, bones).unwrap_or(1.0) * STEP;
    if gone.is_finite() && gone.length() > small {
        gone
    } else {
        Vec3::ZERO
    }
}

/// How the clip walks. `None` if it does not, or if the feet are not known.
pub fn gait(clip: &Clip, nodes: &[Node], bones: &Bones) -> Option<Gait> {
    let duration = clip.duration;
    if !duration.is_finite() || duration < SHORTEST {
        return None;
    }
    let leg = leg_length(nodes, bones)?;
    let feet = [bones.get(B::LeftFoot)?, bones.get(B::RightFoot)?];
    // The ball of the foot is the last to leave the ground.
    let toes = [B::LeftToes, B::RightToes].map(|bone| bones.get(bone));
    let points: Vec<usize> = feet.into_iter().chain(toes.into_iter().flatten()).collect();

    let rest = Moment::rest(nodes);
    let drift = drift(clip, nodes, bones);
    let mut moment = Moment::rest(nodes);
    // As if it walked in its place, which makes the end meet the start.
    let places: Vec<Vec<Vec3>> = (0..MOMENTS)
        .map(|index| {
            let part = index as f32 / MOMENTS as f32;
            moment.go(clip, nodes, duration * part);
            let places = points.iter().map(|&node| moment.at(node) - drift * part);
            places.collect()
        })
        .collect();

    // The lowest point of the body at each moment, if it is on the ground, goes
    // back as fast as the body goes ahead.
    let height = |place: Vec3, point: usize| place.y - rest.at(points[point]).y;
    let mut touching = Vec::with_capacity(MOMENTS);
    for (index, now) in places.iter().enumerate() {
        let next = &places[(index + 1) % MOMENTS];
        let of = |point: usize| {
            let middle = now[point].midpoint(next[point]);
            let way = (next[point] - now[point]).with_y(0.0);
            (height(middle, point), way * MOMENTS as f32 / duration)
        };
        let lowest = (0..points.len())
            .map(of)
            .min_by(|(a, _), (b, _)| a.total_cmp(b));
        touching.extend(lowest);
    }
    let lowest = touching.iter().map(|(height, _)| *height);
    let lowest = lowest.fold(f32::INFINITY, f32::min);
    touching.retain(|(height, way)| *height <= lowest + leg * GROUND && way.is_finite());
    let sum: Vec3 = touching.iter().map(|(_, way)| *way).sum();
    let heading = (-sum).try_normalize()?;
    let mut speeds: Vec<f32> = touching.iter().map(|(_, way)| -way.dot(heading)).collect();
    speeds.sort_unstable_by(f32::total_cmp);
    // Not the mean: a heel or a toe that rolls says little.
    let speed = speeds[speeds.len() / 2];
    if !speed.is_finite() || speed < SLOWEST {
        return None;
    }

    // Which wave the feet draw, one ahead of the other.
    let ahead = places
        .iter()
        .map(|place| (place[0] - place[1]).dot(heading));
    let ahead: Vec<f32> = ahead.collect();
    let waves = (1..=MOST_CYCLES).map(|cycles| {
        let (mut cos, mut sin) = (0.0_f32, 0.0_f32);
        for (index, ahead) in ahead.iter().enumerate() {
            let angle = TAU * (index * cycles) as f32 / MOMENTS as f32;
            cos += ahead * angle.cos();
            sin += ahead * angle.sin();
        }
        let size = 2.0 / MOMENTS as f32 * cos.hypot(sin);
        (cycles, size, sin.atan2(cos) / TAU)
    });
    let (cycles, size, peak) =
        waves.reduce(|most, wave| if wave.1 > most.1 { wave } else { most })?;
    // Both feet together, as in a hop: there is no left and right to match.
    let (cycles, phase) = if size > leg * STEP {
        (cycles, (-peak).rem_euclid(1.0))
    } else {
        (1, 0.0)
    };
    Some(Gait {
        speed,
        stride: speed * duration / cycles as f32,
        cycles: cycles as u32,
        phase,
        heading,
    })
}

/// From the hips to a foot, at rest.
fn leg_length(nodes: &[Node], bones: &Bones) -> Option<f32> {
    let rest = Moment::rest(nodes);
    let of = |bone| Some(rest.at(bones.get(bone)?));
    let length = of(B::LeftUpperLeg)?.distance(of(B::LeftFoot)?);
    (length.is_finite() && length > 1e-3).then_some(length)
}

/// Where the nodes are at some moment.
struct Moment {
    places: Vec<Placement>,
    worlds: Vec<Mat4>,
}

impl Moment {
    fn rest(nodes: &[Node]) -> Self {
        let places: Vec<_> = nodes.iter().map(|node| node.rest).collect();
        let mut worlds = Vec::with_capacity(nodes.len());
        connect(nodes, &places, &mut worlds);
        Self { places, worlds }
    }

    fn go(&mut self, clip: &Clip, nodes: &[Node], time: f32) {
        self.places.clear();
        self.places.extend(nodes.iter().map(|node| node.rest));
        clip.apply(&mut self.places, time);
        connect(nodes, &self.places, &mut self.worlds);
    }

    fn at(&self, node: usize) -> Vec3 {
        self.worlds[node].w_axis.truncate()
    }
}

#[cfg(test)]
mod tests {
    use glam::Quat;

    use super::*;
    use crate::{Channel, Values};

    /// Seconds of a cycle, and meters a foot takes back while on the ground.
    const CYCLE: f32 = 1.0;
    const REACH: f32 = 0.7;

    /// Legs of 1 m, that look at `+Z`.
    fn legs() -> Vec<Node> {
        let node = |name: &str, parent, place: [f32; 3]| Node {
            name: name.to_owned(),
            parent,
            rest: Placement {
                translation: Vec3::from(place),
                ..Placement::IDENTITY
            },
        };
        vec![
            node("Hips", None, [0.0, 1.0, 0.0]),
            node("LeftUpperLeg", Some(0), [0.1, 0.0, 0.0]),
            node("LeftLowerLeg", Some(1), [0.0, -0.5, 0.0]),
            node("LeftFoot", Some(2), [0.0, -0.5, 0.0]),
            node("RightUpperLeg", Some(0), [-0.1, 0.0, 0.0]),
            node("RightLowerLeg", Some(4), [0.0, -0.5, 0.0]),
            node("RightFoot", Some(5), [0.0, -0.5, 0.0]),
        ]
    }

    /// Each foot goes back on the ground in half of a cycle, and ahead in the
    /// air in the other: 1.4 m/s. `start` is the part of a cycle it starts at,
    /// from the left foot ahead. The hips go `gone` meters per second.
    fn walk(cycles: usize, start: f32, gone: f32) -> Clip {
        let keys = 60 * cycles;
        let time = |key: usize| key as f32 * CYCLE / 60.0;
        let foot = |node, late: f32| {
            let place = |key: usize| {
                let part = (time(key) / CYCLE + start + late).rem_euclid(1.0);
                let (z, lift) = if part < 0.5 {
                    (REACH * (0.5 - 2.0 * part), 0.0)
                } else {
                    let up = (part - 0.5) * 2.0;
                    (REACH * (up - 0.5), 0.2 * (up * TAU / 2.0).sin())
                };
                Vec3::new(0.0, -0.5 + lift, z)
            };
            Channel {
                node,
                times: (0..=keys).map(time).collect(),
                values: Values::Translation((0..=keys).map(place).collect()),
                steps: false,
            }
        };
        let end = time(keys);
        let hips = Channel {
            node: 0,
            times: vec![0.0, end],
            values: Values::Translation(vec![Vec3::Y, Vec3::new(0.0, 1.0, gone * end)]),
            steps: false,
        };
        Clip {
            name: "walk".to_owned(),
            duration: end,
            channels: vec![hips, foot(3, 0.0), foot(6, 0.5)],
        }
    }

    #[test]
    fn a_body_looks_ahead_of_its_legs() {
        let mut nodes = legs();
        let bones = Bones::recognize(&nodes);
        assert!(front(&nodes, &bones).unwrap().abs_diff_eq(Vec3::Z, 1e-5));
        nodes[0].rest.rotation = Quat::from_rotation_y(TAU / 4.0);
        assert!(front(&nodes, &bones).unwrap().abs_diff_eq(Vec3::X, 1e-5));
        assert_eq!(front(&nodes, &Bones::default()), None);
    }

    #[test]
    fn the_speed_the_cycles_and_the_phase_of_a_walk_are_found() {
        let nodes = legs();
        let bones = Bones::recognize(&nodes);
        for (cycles, start) in [(1, 0.0), (1, 0.3), (2, 0.0), (3, 0.8)] {
            let found = gait(&walk(cycles, start, 0.0), &nodes, &bones).unwrap();
            assert!((found.speed - 1.4).abs() < 0.03, "{found:?}");
            assert!((found.stride - 1.4).abs() < 0.03, "{found:?}");
            assert_eq!(found.cycles as usize, cycles);
            assert!(found.heading.abs_diff_eq(Vec3::Z, 1e-3), "{found:?}");
            let off = (found.phase - start + 0.5).rem_euclid(1.0) - 0.5;
            assert!(off.abs() < 0.02, "{found:?} should start at {start}");
        }
    }

    /// As the clips that come from Mixamo without "In Place".
    #[test]
    fn a_clip_that_goes_somewhere_walks_as_in_its_place() {
        let nodes = legs();
        let bones = Bones::recognize(&nodes);
        let clip = walk(2, 0.0, 1.4);
        let gone = drift(&clip, &nodes, &bones);
        assert!(gone.abs_diff_eq(Vec3::Z * 2.8, 1e-4), "{gone}");
        let (still, goes) = (walk(2, 0.0, 0.0), clip);
        let still = gait(&still, &nodes, &bones).unwrap();
        let goes = gait(&goes, &nodes, &bones).unwrap();
        assert!(
            (still.speed - goes.speed).abs() < 0.02,
            "{still:?} {goes:?}"
        );
        assert_eq!(drift(&walk(1, 0.0, 0.0), &nodes, &bones), Vec3::ZERO);
    }

    #[test]
    fn standing_and_strangers_do_not_walk() {
        let nodes = legs();
        let bones = Bones::recognize(&nodes);
        let mut clip = walk(1, 0.0, 0.0);
        clip.channels.truncate(1);
        assert_eq!(gait(&clip, &nodes, &bones), None);
        assert_eq!(gait(&walk(1, 0.0, 0.0), &nodes, &Bones::default()), None);
        // A pose.
        let mut pose = walk(1, 0.0, 0.0);
        pose.duration = 0.0;
        assert_eq!(gait(&pose, &nodes, &bones), None);
    }
}
