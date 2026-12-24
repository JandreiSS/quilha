//! A dressmaker's figure of canvas and wood, with 17 joints and two clips. It
//! stands on the origin and faces `+Z`, so its right side is at `-X`.

use std::error::Error;
use std::f32::consts::{PI, TAU};

use quilha_engine::glam::{Mat4, Quat, Vec2, Vec3};
use serde_json::json;

use super::glb::rig::{Influence, Joint, Local, Skinned, nodes};
use super::glb::textures::{relief, tiled_noise, weave_height, wood_grain};
use super::glb::{Glb, Surface, color};
use image::RgbaImage;

const HIPS: usize = 0;
const SPINE: usize = 1;
const CHEST: usize = 2;
const NECK: usize = 3;
const HEAD: usize = 4;
/// Upper arm, forearm and hand, of the right and of the left.
const ARMS: [usize; 2] = [5, 8];
/// Thigh, shin and foot.
const LEGS: [usize; 2] = [11, 14];
/// The arms hang a little away from the body, slightly bent.
const JOINTS: [Joint; 17] = {
    const fn joint(name: &'static str, parent: usize, x: f32, y: f32, z: f32) -> Joint {
        Joint {
            name,
            parent: Some(parent),
            at: Vec3::new(x, y, z),
        }
    }
    [
        Joint {
            name: "hips",
            parent: None,
            at: Vec3::new(0.0, 0.95, 0.0),
        },
        joint("spine", HIPS, 0.0, 1.06, 0.0),
        joint("chest", SPINE, 0.0, 1.2, 0.0),
        joint("neck", CHEST, 0.0, 1.45, -0.012),
        joint("head", NECK, 0.0, 1.55, 0.004),
        joint("upper-arm-right", CHEST, -0.187, 1.385, -0.01),
        joint("forearm-right", 5, -0.25, 1.11, -0.018),
        joint("hand-right", 6, -0.289, 0.872, 0.03),
        joint("upper-arm-left", CHEST, 0.187, 1.385, -0.01),
        joint("forearm-left", 8, 0.25, 1.11, -0.018),
        joint("hand-left", 9, 0.289, 0.872, 0.03),
        joint("thigh-right", HIPS, -0.092, 0.92, 0.0),
        joint("shin-right", 11, -0.103, 0.5, 0.032),
        joint("foot-right", 12, -0.112, 0.085, -0.005),
        joint("thigh-left", HIPS, 0.092, 0.92, 0.0),
        joint("shin-left", 14, 0.103, 0.5, 0.032),
        joint("foot-left", 15, 0.112, 0.085, -0.005),
    ]
};

pub fn write() -> Result<Vec<u8>, Box<dyn Error>> {
    let mut glb = Glb::default();
    let weave = glb.texture(&relief((128, 128), 1.6, weave_height))?;
    let cloth = glb.texture(&RgbaImage::from_fn(128, 128, |x, y| {
        let thread = 0.5 + 0.5 * (weave_height(x, y) / 2.4).clamp(0.0, 1.0);
        let slub = tiled_noise((x, y), (128, 128), (4, 32), 5);
        color([196.0, 178.0, 146.0], 0.62 + 0.34 * thread + 0.12 * slub)
    }))?;
    let canvas = glb.material(json!({
        "name": "canvas",
        "normalTexture": { "index": weave, "scale": 0.55 },
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": cloth }, "metallicFactor": 0.0, "roughnessFactor": 0.95,
        },
    }));
    let grain = glb.texture(&RgbaImage::from_fn(256, 256, |x, y| {
        let shade = 0.78 + 0.34 * wood_grain((x, y), (256, 256), 17);
        color([196.0, 142.0, 92.0], shade)
    }))?;
    let wood = glb.material(json!({
        "name": "varnished beech",
        "pbrMetallicRoughness": {
            "baseColorTexture": { "index": grain }, "metallicFactor": 0.0, "roughnessFactor": 0.32,
        },
    }));
    let leather = glb.plain("leather", [0.13, 0.055, 0.025], 0.5);

    let (mut soft, mut hard, mut bands) = Default::default();
    torso(&mut soft, &mut hard, &mut bands);
    for side in 0..2 {
        arm(side, &mut soft, &mut hard, &mut bands);
        leg(side, &mut soft, &mut hard, &mut bands);
    }
    let mesh = glb.skinned_mesh(
        "figure",
        vec![(canvas, soft), (wood, hard), (leather, bands)],
    );

    const FIRST: usize = 2;
    let skin = glb.skin(&JOINTS, FIRST);
    for (name, seconds, pose) in [
        ("idle", 4.0, idle as fn(f32) -> Pose),
        ("wave", 2.0, wave as fn(f32) -> Pose),
    ] {
        let keys = (seconds * 20.0) as usize;
        let poses: Vec<_> = (0..=keys)
            // The last key is the first one, to the bit.
            .map(|key| locals(&pose((key % keys) as f32 / keys as f32 * TAU)))
            .collect();
        glb.clip(name, seconds, &JOINTS, &poses, FIRST);
    }
    let mut all = vec![
        json!({ "name": "figure", "children": [1, FIRST] }),
        json!({ "name": "body", "mesh": mesh, "skin": skin }),
    ];
    all.extend(nodes(&JOINTS, FIRST));
    glb.finish("Quilha make_workshop", all.into())
}

// The body.

/// A slice of a limb: an ellipse across the line through the centers.
#[derive(Clone, Copy)]
struct Slice {
    center: Vec3,
    /// Half of the size along `across` and around it.
    wide: f32,
    deep: f32,
}

fn slice(x: f32, y: f32, z: f32, wide: f32, deep: f32) -> Slice {
    Slice {
        center: Vec3::new(x, y, z),
        wide,
        deep,
    }
}

/// Points on a curve through `slices`, `steps` for each pair of them.
fn curve(slices: &[Slice], steps: usize) -> Vec<Slice> {
    let last = slices.len() - 1;
    let mut points = Vec::new();
    for i in 0..last {
        let near = [i.saturating_sub(1), i, i + 1, (i + 2).min(last)].map(|i| slices[i]);
        let blend = |value: fn(&Slice) -> Vec3, t: f32| {
            let [a, b, c, d] = near.map(|slice| value(&slice));
            (b * 2.0
                + (c - a) * t
                + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t * t
                + (b * 3.0 - a - c * 3.0 + d) * t * t * t)
                * 0.5
        };
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            let size = blend(|slice| Vec3::new(slice.wide, slice.deep, 0.0), t);
            points.push(Slice {
                center: blend(|slice| slice.center, t),
                wide: size.x.max(0.0),
                deep: size.y.max(0.0),
            });
        }
    }
    points.push(slices[last]);
    points
}

/// The directions of `wide` and `deep` at each slice.
fn frames(slices: &[Slice], across: Vec3) -> Vec<(Vec3, Vec3)> {
    (0..slices.len())
        .map(|i| {
            let next = slices[(i + 1).min(slices.len() - 1)].center;
            let along = (next - slices[i.saturating_sub(1)].center).normalize_or(Vec3::Y);
            let wide = across.reject_from_normalized(along).normalize_or(Vec3::X);
            (wide, wide.cross(along))
        })
        .collect()
}

/// A skin over `slices`. A texture covers about `tile` meters.
fn loft(slices: &[Slice], across: Vec3, tile: f32, weights: impl Fn(Vec3) -> Influence) -> Skinned {
    let frames = frames(slices, across);
    let widest = slices
        .iter()
        .map(|s| s.wide.max(s.deep))
        .fold(0.0, f32::max);
    // Enough to look round, on a finger or on the chest.
    let sides = (12.0 + widest * 200.0).min(40.0) as u16;
    let around = (widest * TAU / tile).round().max(1.0);
    let mut length = 0.0;
    let mut lengths = vec![0.0];
    for pair in slices.windows(2) {
        length += pair[0].center.distance(pair[1].center);
        lengths.push(length);
    }
    let rows = slices.len() - 1;
    let mut surface = Surface::grid(sides, rows as u16, |s, t| {
        let i = (t * rows as f32).round() as usize;
        let (slice, (wide, deep)) = (slices[i], frames[i]);
        let (sin, cos) = (s * TAU).sin_cos();
        let position = slice.center + wide * (cos * slice.wide) - deep * (sin * slice.deep);
        (position, Vec2::new(s * around, lengths[i] / tile))
    });
    surface.smooth();
    let influences = slices
        .iter()
        .flat_map(|slice| std::iter::repeat_n(weights(slice.center), usize::from(sides) + 1))
        .collect();
    Skinned {
        surface,
        influences,
    }
}

/// The cord sewn into a seam, at `turn` around `slices`.
fn piping(
    slices: &[Slice],
    across: Vec3,
    turn: f32,
    weights: impl Fn(Vec3) -> Influence,
) -> Skinned {
    let (sin, cos) = turn.sin_cos();
    let cord: Vec<_> = slices
        .iter()
        .zip(frames(slices, across))
        .map(|(slice, (wide, deep))| Slice {
            center: slice.center + wide * (cos * slice.wide) - deep * (sin * slice.deep),
            wide: 0.0026,
            deep: 0.0026,
        })
        .collect();
    let mut cord = loft(&cord, across, 0.04, |_| only(0));
    // Bends with the cloth it is on, not by where it is.
    let sides = cord.influences.len() / slices.len();
    cord.influences = slices
        .iter()
        .flat_map(|slice| std::iter::repeat_n(weights(slice.center), sides))
        .collect();
    cord
}

/// A strap around the slice nearest to `at`, `width` meters wide.
fn band(slices: &[Slice], across: Vec3, at: Vec3, width: f32, influence: Influence) -> Skinned {
    let frames = frames(slices, across);
    let nearest = (1..slices.len() - 1)
        .min_by(|&a, &b| {
            let distance = |i: usize| slices[i].center.distance(at);
            distance(a).total_cmp(&distance(b))
        })
        .unwrap_or_default();
    let (slice, (wide, deep)) = (slices[nearest], frames[nearest]);
    let along = deep.cross(wide);
    let profile = [
        (-0.5, -0.002),
        (-0.5, 0.003),
        (-0.42, 0.005),
        (0.42, 0.005),
        (0.5, 0.003),
        (0.5, -0.002),
    ]
    .map(|(place, out): (f32, f32)| Slice {
        center: slice.center + along * place * width,
        wide: slice.wide + out,
        deep: slice.deep + out,
    });
    let mut strap = loft(&profile, wide, 0.1, |_| influence);
    // `loft` finds the directions from the centers, which are on a line here.
    strap.surface.smooth();
    strap
}

fn only(joint: usize) -> Influence {
    mix(joint, joint, 0.0)
}

/// From all `a`, at 0, to all `b`, at 1.
fn mix(a: usize, b: usize, amount: f32) -> Influence {
    [
        (a as u8, 1.0 - amount),
        (b as u8, amount),
        (0, 0.0),
        (0, 0.0),
    ]
}

fn ease(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn torso(soft: &mut Skinned, hard: &mut Skinned, bands: &mut Skinned) {
    let body = curve(
        &[
            slice(0.0, 0.795, 0.0, 0.0, 0.0),
            slice(0.0, 0.80, 0.0, 0.07, 0.05),
            slice(0.0, 0.83, 0.0, 0.135, 0.088),
            slice(0.0, 0.89, -0.004, 0.165, 0.11),
            slice(0.0, 0.96, -0.004, 0.162, 0.112),
            slice(0.0, 1.03, 0.0, 0.143, 0.1),
            slice(0.0, 1.10, 0.002, 0.132, 0.094),
            slice(0.0, 1.18, 0.002, 0.143, 0.102),
            slice(0.0, 1.27, 0.002, 0.162, 0.113),
            slice(0.0, 1.345, -0.004, 0.17, 0.105),
            slice(0.0, 1.395, -0.01, 0.166, 0.085),
            slice(0.0, 1.432, -0.013, 0.118, 0.066),
            slice(0.0, 1.46, -0.013, 0.063, 0.055),
            slice(0.0, 1.485, -0.01, 0.052, 0.052),
        ],
        6,
    );
    let weights = |at: Vec3| {
        if at.y < 1.13 {
            mix(HIPS, SPINE, ease(0.98, 1.11, at.y))
        } else if at.y < 1.4 {
            mix(SPINE, CHEST, ease(1.14, 1.27, at.y))
        } else {
            mix(CHEST, NECK, ease(1.42, 1.50, at.y) * 0.8)
        }
    };
    soft.append(loft(&body, Vec3::X, 0.045, weights));
    // Down the front, the back and the sides.
    for turn in [0.0, 0.5, 1.0, 1.5] {
        soft.append(piping(&body[8..], Vec3::X, turn * PI, weights));
    }
    let collar = Vec3::new(0.0, 1.473, -0.012);
    bands.append(band(&body, Vec3::X, collar, 0.03, weights(collar)));
    let waist = Vec3::new(0.0, 1.075, 0.0);
    bands.append(band(&body, Vec3::X, waist, 0.034, weights(waist)));

    let neck = curve(
        &[
            slice(0.0, 1.43, -0.012, 0.046, 0.046),
            slice(0.0, 1.50, -0.006, 0.043, 0.044),
            slice(0.0, 1.55, 0.002, 0.042, 0.045),
            slice(0.0, 1.60, 0.008, 0.04, 0.043),
        ],
        5,
    );
    hard.append(loft(&neck, Vec3::X, 0.3, |at| {
        mix(NECK, HEAD, ease(1.5, 1.57, at.y))
    }));
    let head = curve(
        &[
            slice(0.0, 1.535, 0.03, 0.0, 0.0),
            slice(0.0, 1.537, 0.03, 0.02, 0.022),
            slice(0.0, 1.552, 0.026, 0.044, 0.049),
            slice(0.0, 1.59, 0.018, 0.062, 0.074),
            slice(0.0, 1.64, 0.01, 0.073, 0.091),
            slice(0.0, 1.69, 0.003, 0.076, 0.097),
            slice(0.0, 1.735, -0.003, 0.066, 0.085),
            slice(0.0, 1.765, -0.006, 0.041, 0.055),
            slice(0.0, 1.776, -0.007, 0.018, 0.024),
            slice(0.0, 1.778, -0.007, 0.0, 0.0),
        ],
        6,
    );
    hard.append(loft(&head, Vec3::X, 0.3, |_| only(HEAD)));
}

/// `joints` are the two ends of the first bone and the end of the second one.
fn limb_weights([first, second, third]: [usize; 3], above: usize) -> impl Fn(Vec3) -> Influence {
    let places = [first, second, third].map(|joint| JOINTS[joint].at);
    move |at| {
        // How far down the limb, from the middle joint.
        let bend = (places[2] - places[0]).normalize();
        let from_middle = (at - places[1]).dot(bend);
        let from_top = (at - places[0]).dot(bend);
        let from_end = (at - places[2]).dot(bend);
        if from_top < 0.06 {
            mix(above, first, ease(-0.09, 0.02, from_top))
        } else if from_end < -0.06 {
            mix(first, second, ease(-0.05, 0.05, from_middle))
        } else {
            mix(second, third, ease(-0.02, 0.02, from_end))
        }
    }
}

/// A slice at `t` of the way from one joint to another, `out` meters farther.
fn between(a: usize, b: usize, t: f32, wide: f32, deep: f32, bulge: Vec3) -> Slice {
    Slice {
        center: JOINTS[a].at.lerp(JOINTS[b].at, t) + bulge,
        wide,
        deep,
    }
}

fn arm(side: usize, soft: &mut Skinned, hard: &mut Skinned, bands: &mut Skinned) {
    let first = ARMS[side];
    let joints = [first, first + 1, first + 2];
    let [shoulder, elbow, wrist] = joints;
    let outward = if side == 0 { -1.0 } else { 1.0 };
    let zero = Vec3::ZERO;
    let muscle = Vec3::Z * 0.004;
    let limb = curve(
        &[
            between(shoulder, elbow, -0.125, 0.0, 0.0, zero),
            between(shoulder, elbow, -0.118, 0.018, 0.02, zero),
            between(shoulder, elbow, -0.08, 0.037, 0.036, zero),
            between(shoulder, elbow, 0.03, 0.052, 0.050, zero),
            between(shoulder, elbow, 0.16, 0.05, 0.049, zero),
            between(shoulder, elbow, 0.45, 0.043, 0.041, muscle),
            between(shoulder, elbow, 0.82, 0.037, 0.036, zero),
            between(elbow, wrist, 0.0, 0.036, 0.036, zero),
            between(elbow, wrist, 0.18, 0.038, 0.037, zero),
            between(elbow, wrist, 0.45, 0.035, 0.033, muscle),
            between(elbow, wrist, 0.8, 0.026, 0.023, zero),
            between(elbow, wrist, 0.98, 0.025, 0.021, zero),
        ],
        6,
    );
    let weights = limb_weights(joints, CHEST);
    soft.append(loft(&limb, Vec3::Z, 0.045, &weights));
    // One seam faces the body, the other one is outside.
    for turn in [0.5, 1.5] {
        soft.append(piping(&limb[12..], Vec3::Z, turn * PI, &weights));
    }
    let cuff = JOINTS[elbow].at.lerp(JOINTS[wrist].at, 0.95);
    bands.append(band(&limb, Vec3::Z, cuff, 0.026, only(elbow)));

    // The hand goes on along the forearm, with the palm to the body and the
    // thumb to the front.
    let down = (JOINTS[wrist].at - JOINTS[elbow].at).normalize();
    let front = Vec3::Z.reject_from_normalized(down).normalize();
    let palm = Vec3::X * -outward;
    let palm = (palm - front * palm.dot(front)).reject_from_normalized(down);
    let palm = palm.normalize();
    let place = |along: f32, to_front: f32, to_palm: f32| {
        JOINTS[wrist].at + down * along + front * to_front + palm * to_palm
    };
    let mut finger = |points: &[(Vec3, f32, f32)]| {
        let slices: Vec<_> = points
            .iter()
            .map(|&(center, wide, deep)| Slice { center, wide, deep })
            .collect();
        hard.append(loft(&curve(&slices, 4), front, 0.3, |_| only(wrist)));
    };
    finger(&[
        (place(-0.03, 0.0, 0.0), 0.018, 0.016),
        (place(0.0, 0.0, 0.0), 0.022, 0.018),
        (place(0.03, 0.002, 0.001), 0.034, 0.0165),
        (place(0.065, 0.001, 0.001), 0.040, 0.0145),
        (place(0.088, 0.0, 0.002), 0.038, 0.012),
        (place(0.097, 0.0, 0.002), 0.025, 0.007),
        (place(0.099, 0.0, 0.002), 0.0, 0.0),
    ]);
    for (number, length) in [0.068, 0.078, 0.073, 0.056].into_iter().enumerate() {
        let across = 0.0285 - 0.019 * number as f32;
        // Relaxed: each part turns a little more to the palm.
        let at = |t: f32| {
            place(
                0.086 + length * t,
                across * (1.0 + 0.1 * t),
                0.002 + 0.02 * t * t,
            )
        };
        finger(&[
            (at(-0.1), 0.0085, 0.0085),
            (at(0.3), 0.0092, 0.009),
            (at(0.7), 0.0082, 0.008),
            (at(0.92), 0.0066, 0.0062),
            (at(1.0), 0.0, 0.0),
        ]);
    }
    finger(&[
        (place(0.012, 0.012, 0.002), 0.010, 0.010),
        (place(0.038, 0.036, 0.008), 0.0125, 0.0115),
        (place(0.066, 0.050, 0.014), 0.0105, 0.0095),
        (place(0.092, 0.057, 0.019), 0.0085, 0.0075),
        (place(0.100, 0.058, 0.020), 0.0, 0.0),
    ]);
}

fn leg(side: usize, soft: &mut Skinned, hard: &mut Skinned, bands: &mut Skinned) {
    let first = LEGS[side];
    let joints = [first, first + 1, first + 2];
    let [hip, knee, ankle] = joints;
    let outward = if side == 0 { -1.0 } else { 1.0 };
    let zero = Vec3::ZERO;
    let limb = curve(
        &[
            between(hip, knee, -0.13, 0.0, 0.0, zero),
            between(hip, knee, -0.12, 0.03, 0.03, zero),
            between(hip, knee, -0.06, 0.063, 0.07, zero),
            between(hip, knee, 0.05, 0.08, 0.09, zero),
            between(hip, knee, 0.25, 0.079, 0.086, Vec3::Z * 0.004),
            between(hip, knee, 0.6, 0.063, 0.068, Vec3::Z * 0.006),
            between(hip, knee, 0.9, 0.052, 0.055, zero),
            between(knee, ankle, 0.0, 0.05, 0.053, zero),
            between(knee, ankle, 0.12, 0.048, 0.051, Vec3::Z * -0.004),
            between(knee, ankle, 0.35, 0.049, 0.054, Vec3::Z * -0.012),
            between(knee, ankle, 0.7, 0.036, 0.039, Vec3::Z * -0.004),
            between(knee, ankle, 0.92, 0.031, 0.033, zero),
        ],
        6,
    );
    let weights = limb_weights(joints, HIPS);
    soft.append(loft(&limb, Vec3::X, 0.045, &weights));
    for turn in [0.0, 1.0] {
        soft.append(piping(&limb[12..], Vec3::X, turn * PI, &weights));
    }
    let cuff = JOINTS[knee].at.lerp(JOINTS[ankle].at, 0.89);
    bands.append(band(&limb, Vec3::X, cuff, 0.03, only(knee)));

    // A last of wood, cut flat below, with the toes a little outwards.
    let at = JOINTS[ankle].at;
    let shaft = curve(
        &[
            slice(at.x, 0.15, at.z, 0.025, 0.027),
            slice(at.x, 0.09, at.z, 0.03, 0.035),
            slice(at.x, 0.05, at.z, 0.031, 0.038),
        ],
        4,
    );
    hard.append(loft(&shaft, Vec3::X, 0.3, |at| {
        mix(knee, ankle, 1.0 - ease(0.085, 0.12, at.y))
    }));
    let foot = curve(
        &[
            slice(0.0, 0.03, -0.068, 0.0, 0.0),
            slice(0.0, 0.03, -0.065, 0.018, 0.02),
            slice(0.0, 0.034, -0.045, 0.031, 0.04),
            slice(0.0, 0.036, 0.0, 0.034, 0.052),
            slice(0.0, 0.028, 0.055, 0.037, 0.046),
            slice(0.0, 0.017, 0.11, 0.044, 0.034),
            slice(0.0, 0.011, 0.155, 0.040, 0.024),
            slice(0.0, 0.011, 0.182, 0.024, 0.014),
            slice(0.0, 0.011, 0.186, 0.0, 0.0),
        ],
        6,
    );
    let mut foot = loft(&foot, Vec3::X, 0.3, |_| only(ankle));
    let turn = Quat::from_rotation_y(outward * 0.14);
    for position in &mut foot.surface.positions {
        position.y = position.y.max(0.0);
        *position = turn * *position + Vec3::new(at.x, 0.0, at.z);
    }
    foot.surface.smooth();
    hard.append(foot);
}

// The clips.

/// How each joint is turned, and how far the hips are from their place. The
/// legs are not here: they follow the hips, so that the feet stay.
struct Pose {
    hips: Vec3,
    turns: [Quat; 17],
}

/// Degrees around X, Y and Z, applied in the order Z, X, Y.
fn turned(x: f32, y: f32, z: f32) -> Quat {
    let [x, y, z] = [x, y, z].map(f32::to_radians);
    Quat::from_rotation_y(y) * Quat::from_rotation_x(x) * Quat::from_rotation_z(z)
}

/// Breathes, shifts its weight and looks around. `at` goes around once.
fn idle(at: f32) -> Pose {
    let (sway, breath) = (at.sin(), (at * 2.0 - 0.6).sin());
    let mut turns = [Quat::IDENTITY; 17];
    turns[HIPS] = turned(0.0, 1.5 * sway, -1.0 * sway);
    turns[SPINE] = turned(0.4 * breath, -1.0 * sway, 1.2 * sway);
    turns[CHEST] = turned(-1.0 * breath, 1.0 * sway, 0.6 * sway);
    turns[NECK] = turned(0.6 * breath, 5.0 * (at - 0.5).sin(), 0.0);
    turns[HEAD] = turned(
        1.5 * (at * 2.0).cos() + 1.0,
        9.0 * (at - 0.7).sin(),
        1.5 * sway,
    );
    for (side, outward) in [-1.0, 1.0].into_iter().enumerate() {
        let late = (at - 0.4).sin();
        turns[ARMS[side]] = turned(1.5 * late, 0.0, outward * (0.6 + 0.9 * breath));
        turns[ARMS[side] + 1] = turned(-5.0 - 2.0 * (at - 0.9 * outward).sin(), 0.0, 0.0);
        turns[ARMS[side] + 2] = turned(1.5 * late, 0.0, 0.0);
    }
    Pose {
        hips: Vec3::new(0.009 * sway, -0.003 + 0.0012 * (at * 2.0).cos(), 0.0),
        turns,
    }
}

/// Holds the right hand up and waves it, twice each time around.
fn wave(at: f32) -> Pose {
    let mut pose = idle(at);
    let swing = (at * 2.0).sin();
    pose.hips = Vec3::new(0.008 + 0.002 * at.sin(), -0.003, 0.0);
    let turns = &mut pose.turns;
    turns[HIPS] = turned(0.0, -1.5, -0.8);
    turns[SPINE] = turned(0.0, 0.0, -1.5);
    turns[CHEST] = turned(-1.0, -2.0, -2.0 + 0.7 * swing);
    turns[NECK] = turned(0.0, -3.0, 2.0);
    turns[HEAD] = turned(1.0, -5.0, 5.0 - 1.5 * (at * 2.0 - 0.8).sin());
    // Out to the side, and turned so that the elbow bends upwards.
    let shoulder = |degrees: f32| Quat::from_rotation_z(degrees.to_radians());
    let twist = |degrees: f32| Quat::from_rotation_y(degrees.to_radians());
    turns[ARMS[0]] = turned(-14.0, 0.0, 0.0) * shoulder(-60.0 + 2.0 * swing) * twist(-80.0);
    turns[ARMS[0] + 1] = turned(-104.0 + 20.0 * swing, 0.0, 0.0);
    turns[ARMS[0] + 2] = turned(-8.0 + 13.0 * (at * 2.0 - 0.7).sin(), 0.0, 0.0);
    pose
}

/// Relative to the parents, with the legs reaching from the hips to where the
/// feet are at rest.
fn locals(pose: &Pose) -> Vec<Local> {
    let mut locals: Vec<Local> = JOINTS
        .iter()
        .zip(pose.turns)
        .map(|(joint, rotation)| Local {
            rotation,
            ..joint.rest(&JOINTS)
        })
        .collect();
    locals[HIPS].translation += pose.hips;
    let hips = Mat4::from_rotation_translation(locals[HIPS].rotation, locals[HIPS].translation);
    for first in LEGS {
        let [hip, knee, ankle] = [first, first + 1, first + 2].map(|joint| JOINTS[joint].at);
        let (thigh, shin) = (knee - hip, ankle - knee);
        let from = hips.transform_point3(locals[first].translation);
        let reach = ankle - from;
        let along = reach.normalize();
        // To the knee: `level` meters along the line to the ankle, and the rest
        // to the side where it is at rest.
        let level = (thigh.length_squared() - shin.length_squared() + reach.length_squared())
            / (2.0 * reach.length());
        let side = (thigh.length_squared() - level * level).max(0.0).sqrt();
        let rest = thigh.reject_from_normalized((ankle - hip).normalize());
        let bend = rest.reject_from_normalized(along).normalize();
        let thigh_now = along * level + bend * side;
        let thigh_turn = Quat::from_rotation_arc(thigh.normalize(), thigh_now.normalize());
        let shin_now = ankle - from - thigh_now;
        let shin_turn = Quat::from_rotation_arc(shin.normalize(), shin_now.normalize());
        locals[first].rotation = locals[HIPS].rotation.inverse() * thigh_turn;
        locals[first + 1].rotation = thigh_turn.inverse() * shin_turn;
        locals[first + 2].rotation = shin_turn.inverse();
    }
    locals
}
