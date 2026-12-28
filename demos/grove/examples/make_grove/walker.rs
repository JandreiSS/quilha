//! The one who carries the light: a small person with a red cape, seen from the
//! side and facing right.

use std::f32::consts::TAU;

use quilha_engine::glam::{Vec2, vec2};

use crate::paint::{
    Canvas, Look, closed, curve, hex, mix, noise, oval, polygon, smooth, stroke, turned,
};
use crate::things::lamp;

/// The frames, from the top left, line by line: 0 to 5 breathe, 6 to 13 walk, 14 and 15 rise, 16 and 17 fall, 18 to 23 push.
pub const COLUMNS: usize = 6;
pub const ROWS: usize = 4;

const HIP: Vec2 = vec2(0.0, 0.5);
const BONE: f32 = 0.24;

#[derive(Clone, Copy)]
struct Foot {
    /// Of the ankle.
    at: Vec2,
    /// Degrees; the toes go up with a larger one.
    pitch: f32,
}

struct Pose {
    /// How far the body is from where it stands.
    shift: Vec2,
    /// Degrees that the body leans forward.
    lean: f32,
    near: Foot,
    far: Foot,
    near_hand: Vec2,
    far_hand: Vec2,
    /// Degrees that the lamp swings.
    lamp: f32,
    /// How far back and up the end of the cape goes.
    cape: Vec2,
    /// Where the scarf flies to, and the moment of its wave, from 0 to 1.
    scarf: Vec2,
    wave: f32,
}

const ANKLE: f32 = 0.075;

fn stand(x: f32) -> Foot {
    Foot {
        at: vec2(x, ANKLE),
        pitch: 0.0,
    }
}

/// A leg at some moment of the step: half of it on the ground, going back.
fn step(moment: f32, reach: f32, lift: f32) -> Foot {
    let t = moment.rem_euclid(1.0);
    if t < 0.5 {
        let k = t * 2.0;
        let x = reach * (1.0 - 2.0 * k);
        // It lands on the heel and leaves from the toes.
        let heel = smooth(0.62, 1.0, k);
        let pitch = 20.0 * smooth(0.22, 0.0, k) - 42.0 * heel;
        Foot {
            at: vec2(x, ANKLE + 0.075 * heel + 0.012 * smooth(0.22, 0.0, k)),
            pitch,
        }
    } else {
        let k = (t - 0.5) * 2.0;
        let x = -reach + 2.0 * reach * (k * k * (3.0 - 2.0 * k));
        let up = (k * std::f32::consts::PI).sin();
        Foot {
            at: vec2(x, ANKLE + 0.075 * (1.0 - k).powi(2) + up * lift),
            pitch: -46.0 + 66.0 * smooth(0.1, 0.95, k),
        }
    }
}

fn pose(frame: usize) -> Pose {
    match frame {
        0..=5 => {
            let t = frame as f32 / 6.0;
            let breath = (t * TAU).sin();
            Pose {
                shift: vec2(0.0, 0.007 * breath - 0.004),
                lean: 1.0 - 0.8 * breath,
                near: stand(-0.07),
                far: stand(0.1),
                near_hand: vec2(-0.02, 0.49 + 0.008 * breath),
                far_hand: vec2(0.31, 0.69 + 0.013 * breath),
                lamp: 3.0 * (t * TAU + 0.8).sin(),
                cape: vec2(0.012 * breath, 0.004 * breath),
                scarf: vec2(-0.27, -0.27),
                wave: t,
            }
        }
        6..=13 => {
            let t = (frame - 6) as f32 / 8.0;
            let swing = (t * TAU).cos();
            let bob = -(t * 2.0 * TAU).cos();
            Pose {
                shift: vec2(0.01, 0.022 * bob - 0.022),
                lean: 8.0 - 1.5 * bob,
                near: step(t, 0.3, 0.13),
                far: step(t + 0.5, 0.3, 0.13),
                near_hand: vec2(
                    0.02 - 0.25 * swing,
                    0.53 + 0.06 * swing * swing - 0.035 * swing,
                ),
                far_hand: vec2(0.33 + 0.035 * swing, 0.73 + 0.02 * bob),
                lamp: -9.0 + 10.0 * (t * 2.0 * TAU - 0.7).sin(),
                cape: vec2(
                    -0.12 - 0.03 * bob,
                    0.035 + 0.025 * (t * 2.0 * TAU - 1.2).sin(),
                ),
                scarf: vec2(-0.47, -0.05 + 0.03 * bob),
                wave: t,
            }
        }
        14 => Pose {
            shift: vec2(0.02, 0.06),
            lean: 6.0,
            near: Foot {
                at: vec2(-0.16, 0.06),
                pitch: -55.0,
            },
            far: Foot {
                at: vec2(0.17, 0.27),
                pitch: -12.0,
            },
            near_hand: vec2(-0.27, 0.72),
            far_hand: vec2(0.33, 0.95),
            lamp: -4.0,
            cape: vec2(-0.05, -0.05),
            scarf: vec2(-0.3, -0.33),
            wave: 0.1,
        },
        15 => Pose {
            shift: vec2(0.01, 0.07),
            lean: 4.0,
            near: Foot {
                at: vec2(-0.09, 0.2),
                pitch: -42.0,
            },
            far: Foot {
                at: vec2(0.14, 0.31),
                pitch: -20.0,
            },
            near_hand: vec2(-0.3, 0.8),
            far_hand: vec2(0.32, 0.98),
            lamp: 4.0,
            cape: vec2(-0.09, 0.0),
            scarf: vec2(-0.36, -0.22),
            wave: 0.35,
        },
        16 => Pose {
            shift: vec2(0.0, 0.05),
            lean: 0.0,
            near: Foot {
                at: vec2(-0.13, 0.19),
                pitch: -28.0,
            },
            far: Foot {
                at: vec2(0.13, 0.2),
                pitch: -14.0,
            },
            near_hand: vec2(-0.34, 0.92),
            far_hand: vec2(0.35, 0.96),
            lamp: 6.0,
            cape: vec2(-0.16, 0.12),
            scarf: vec2(-0.37, 0.1),
            wave: 0.6,
        },
        17 => Pose {
            shift: vec2(0.0, 0.04),
            lean: -2.0,
            near: Foot {
                at: vec2(-0.12, 0.08),
                pitch: -18.0,
            },
            far: Foot {
                at: vec2(0.14, 0.14),
                pitch: 4.0,
            },
            near_hand: vec2(-0.36, 1.01),
            far_hand: vec2(0.36, 1.0),
            lamp: 10.0,
            cape: vec2(-0.2, 0.24),
            scarf: vec2(-0.3, 0.33),
            wave: 0.85,
        },
        _ => {
            let t = (frame - 18) as f32 / 6.0;
            let bob = -(t * 2.0 * TAU).cos();
            Pose {
                shift: vec2(-0.17, 0.012 * bob - 0.045),
                lean: 21.0,
                near: Foot {
                    at: step(t, 0.2, 0.08).at - vec2(0.19, 0.0),
                    ..step(t, 0.2, 0.08)
                },
                far: Foot {
                    at: step(t + 0.5, 0.2, 0.08).at - vec2(0.19, 0.0),
                    ..step(t + 0.5, 0.2, 0.08)
                },
                near_hand: vec2(0.27, 0.79),
                far_hand: vec2(-0.4, 0.62 + 0.01 * bob),
                lamp: 6.0 * (t * TAU).sin(),
                cape: vec2(-0.05 - 0.02 * bob, 0.02),
                scarf: vec2(-0.3, -0.22 + 0.03 * bob),
                wave: t,
            }
        }
    }
}

/// The knee or the elbow between two ends, `bend` to one side or the other.
fn joint(from: Vec2, to: Vec2, bone: f32, bend: f32) -> Vec2 {
    let along = to - from;
    let half = along.length().min(bone * 1.99) * 0.5;
    let out = (bone * bone - half * half).max(0.0).sqrt();
    from + along.normalize_or_zero() * half + along.normalize_or_zero().perp() * out * bend
}

pub fn walker(frame: usize, _: usize) -> Canvas {
    let pose = pose(frame);
    // Twice as fine, for the small details of the face.
    let mut canvas = Canvas::new(vec2(-0.9, -0.12), vec2(0.9, 1.68), 320.0);
    let up = |x: f32, y: f32| turned(vec2(x, y), HIP, -pose.lean) + pose.shift;
    let (neck, hip) = (up(0.0, 0.88), HIP + pose.shift);

    scarf_tails(&mut canvas, neck, &pose);
    let shoulder = up(0.03, 0.82);
    let far_look = Look::new(0x241d38, 0x5a2a42, 0x9a4a48, 0.03);
    arm(
        &mut canvas,
        shoulder,
        pose.far_hand + vec2(0.0, pose.shift.y),
        &far_look,
    );
    leg(&mut canvas, hip + vec2(0.03, 0.0), pose.far, true);
    leg(&mut canvas, hip + vec2(-0.03, 0.0), pose.near, false);

    // The tunic under the cape.
    let tunic = [
        up(0.09, 0.86),
        up(0.145, 0.62),
        up(0.15, 0.42),
        up(0.0, 0.385),
        up(-0.14, 0.42),
        up(-0.12, 0.8),
    ];
    let tunic = closed(&tunic, 6);
    let mask = canvas.shape(|p| polygon(p, &tunic));
    let cloth = Look::new(0x1f2744, 0x3c5470, 0x86919a, 0.05).rim(0xffd9a0, 0.008);
    canvas.solid(&mask, &cloth, |p, color| {
        color * (1.0 + noise(p * 30.0, 501) * 0.08)
    });
    let belt = canvas.shape(|p| {
        stroke(
            p,
            &[up(-0.14, 0.53), up(0.0, 0.515), up(0.15, 0.535)],
            0.017,
            0.017,
        )
    });
    canvas.solid(
        &belt,
        &Look::new(0x3a2230, 0x7a4c38, 0xd09a60, 0.012),
        |_, color| color,
    );

    // The cape, wide at its end, with folds that open from the neck.
    let end = |x: f32, y: f32, share: f32| up(x, y) + pose.cape * share;
    let cape = [
        up(0.085, 0.9),
        up(0.12, 0.76),
        end(0.095, 0.56, 0.15),
        end(0.05, 0.415, 0.35),
        end(-0.1, 0.37, 0.75),
        end(-0.265, 0.385, 1.1),
        end(-0.225, 0.62, 0.55),
        up(-0.145, 0.82),
        up(-0.06, 0.93),
    ];
    let cape = closed(&cape, 7);
    let mask = canvas.shape(|p| polygon(p, &cape));
    canvas.tint_mask(&mask.blurred(7.0), |_| (hex(0x141428), 0.6));
    let red = Look::new(0x5e1c3a, 0xc63c39, 0xf5824e, 0.075).rim(0xffd9a0, 0.009);
    let (from, to) = (up(0.0, 0.95), end(-0.1, 0.4, 0.75));
    canvas.solid(&mask, &red, |p, color| {
        let away = p - from;
        let angle = away.y.atan2(away.x) - (to - from).y.atan2((to - from).x);
        let far = away.length();
        let fold = (angle * 11.0 + 0.6 + noise(p * 5.0, 503) * 0.6).sin();
        let deep = smooth(0.12, 0.5, far);
        let color = color * (1.0 + fold * 0.24 * deep) * (1.06 - 0.35 * smooth(0.3, 0.62, far));
        // A golden line near the edge.
        let hem = smooth(0.006, 0.003, (polygon(p, &cape) + 0.022).abs()) * smooth(0.3, 0.4, far);
        mix(color, hex(0xeeb557), hem * 0.85)
    });

    let sleeve = Look::new(0x431430, 0x922a3a, 0xe0673f, 0.03).rim(0xffc890, 0.007);
    arm(
        &mut canvas,
        up(-0.045, 0.79),
        pose.near_hand + vec2(0.0, pose.shift.y),
        &sleeve,
    );
    head(&mut canvas, &up, &red);
    scarf(&mut canvas, &up);

    // The lamp hangs from the far hand, and warms what is near it.
    let hand = pose.far_hand + vec2(0.0, pose.shift.y);
    let light = turned(hand - vec2(0.0, 0.185), hand, pose.lamp);
    lamp(&mut canvas, light, 0.76, true);
    canvas.tint(|p| {
        let away = p.distance(light);
        let strength = smooth(0.62, 0.05, away) * smooth(0.02, 0.12, away) * 0.15;
        (hex(0xffb050), if away > 0.13 { strength } else { 0.0 })
    });
    canvas.halved()
}

fn leg(canvas: &mut Canvas, hip: Vec2, foot: Foot, far: bool) {
    let knee = joint(hip, foot.at, BONE, 1.0);
    let bend = curve(&[hip, knee, foot.at], 5);
    let mask = canvas.shape(|p| stroke(p, &bend, 0.068, 0.046));
    let fade = if far { 0.45 } else { 0.0 };
    let night = hex(0x1d2038);
    let cloth = Look::new(0x181c33, 0x353c5c, 0x75748a, 0.035).rim(0xffcf98, 0.006);
    canvas.solid(&mask, &cloth.faded(night, fade), |_, color| color);
    let place = |x: f32, y: f32| turned(foot.at + vec2(x, y), foot.at, foot.pitch);
    let boot = [
        place(-0.052, 0.085),
        place(0.045, 0.085),
        place(0.05, 0.02),
        place(0.115, -0.012),
        place(0.135, -0.055),
        place(0.1, -0.074),
        place(-0.05, -0.074),
        place(-0.062, -0.03),
    ];
    let boot = closed(&boot, 5);
    let mask = canvas.shape(|p| polygon(p, &boot));
    let leather = Look::new(0x35202c, 0x855038, 0xe0a062, 0.03).rim(0xffdca8, 0.007);
    let sole = [place(-0.05, -0.066), place(0.115, -0.066)];
    let cuff = [place(-0.052, 0.078), place(0.045, 0.078)];
    canvas.solid(&mask, &leather.faded(night, fade), |p, color| {
        let sole = smooth(0.012, 0.006, stroke(p, &sole, 0.004, 0.004));
        let cuff = smooth(0.016, 0.01, stroke(p, &cuff, 0.004, 0.004));
        mix(
            color * (1.0 - 0.6 * sole),
            hex(0xc9905c),
            cuff * 0.5 * (1.0 - fade),
        )
    });
}

fn arm(canvas: &mut Canvas, shoulder: Vec2, hand: Vec2, look: &Look) {
    let elbow = joint(shoulder, hand, 0.2, -1.0);
    let wrist = elbow.lerp(hand, 0.8);
    let line = curve(&[shoulder, elbow, wrist], 5);
    let glove = canvas.shape(|p| p.distance(hand) - 0.036);
    canvas.solid(
        &glove,
        &Look::new(0x7a4848, 0xe0a07c, 0xffdcb0, 0.025),
        |_, color| color,
    );
    let mask = canvas.shape(|p| stroke(p, &line, 0.05, 0.052));
    canvas.tint_mask(&mask.blurred(5.0), |_| (hex(0x141428), 0.55));
    canvas.solid(&mask, look, |_, color| color);
}

/// Points of a tail of the scarf, that waves as it goes away from the neck.
fn tail(neck: Vec2, pose: &Pose, long: f32, late: f32) -> Vec<Vec2> {
    let pull = pose.scarf * long;
    let side = pull.normalize_or_zero().perp();
    let points: Vec<Vec2> = (0..6)
        .map(|i| {
            let t = i as f32 / 5.0;
            let wave = ((pose.wave - t * 0.75 + late) * TAU).sin() * t * 0.055;
            // It starts level with the shoulders and then follows the wind.
            let sag = vec2(-0.05, 0.03) * (1.0 - t) * t * 2.0;
            neck + vec2(-0.05, 0.015) + pull * t + side * wave + sag
        })
        .collect();
    curve(&points, 4)
}

fn scarf_tails(canvas: &mut Canvas, neck: Vec2, pose: &Pose) {
    for (long, late, dark) in [(0.8, 0.22, 0.38), (1.08, 0.0, 0.0)] {
        let line = tail(neck, pose, long, late);
        let mask = canvas.shape(|p| stroke(p, &line, 0.03, 0.052));
        canvas.tint_mask(&mask.blurred(4.0), |_| (hex(0x2a1830), 0.5));
        let wool = Look::new(0x7d4a3e, 0xe0a13c, 0xffe08a, 0.032).rim(0xfff0c0, 0.006);
        let wool = wool.faded(hex(0x5a3040), dark);
        let last = line[line.len() - 1];
        let along = (last - line[line.len() - 3]).normalize_or_zero();
        canvas.solid(&mask, &wool, |p, color| {
            let back = (last - p).dot(along);
            // Two stripes near the end.
            let stripe = smooth(0.012, 0.007, (back - 0.025).abs())
                + smooth(0.012, 0.007, (back - 0.065).abs());
            mix(color, hex(0xb84438), stripe.min(1.0) * 0.85) * (1.0 + noise(p * 70.0, 507) * 0.07)
        });
    }
}

/// The scarf around the neck, over the cape.
fn scarf(canvas: &mut Canvas, up: &impl Fn(f32, f32) -> Vec2) {
    let wool = Look::new(0x8a4e3c, 0xe8aa42, 0xffe594, 0.03).rim(0xfff0c8, 0.007);
    for (line, thick) in [
        (
            [up(-0.125, 0.905), up(-0.01, 0.862), up(0.115, 0.895)],
            0.045,
        ),
        ([up(-0.115, 0.945), up(0.0, 0.905), up(0.11, 0.935)], 0.036),
    ] {
        let line = curve(&line, 6);
        let mask = canvas.shape(|p| stroke(p, &line, thick, thick * 0.92));
        canvas.tint_mask(&mask.blurred(4.0), |_| (hex(0x2a1830), 0.55));
        canvas.solid(&mask, &wool, |p, color| {
            let ribs = ((p.x * 1.0 + p.y * 0.5) * 210.0).sin();
            color * (1.0 + ribs * 0.07)
        });
    }
}

fn head(canvas: &mut Canvas, up: &impl Fn(f32, f32) -> Vec2, red: &Look) {
    // The hood ends in a soft point that falls back.
    let hood = [
        up(0.13, 0.93),
        up(0.2, 1.02),
        up(0.215, 1.16),
        up(0.15, 1.31),
        up(0.02, 1.395),
        up(-0.12, 1.41),
        up(-0.27, 1.45),
        up(-0.31, 1.42),
        up(-0.235, 1.3),
        up(-0.225, 1.12),
        up(-0.17, 0.97),
        up(0.0, 0.89),
    ];
    let hood = closed(&hood, 7);
    let mask = canvas.shape(|p| polygon(p, &hood));
    canvas.tint_mask(&mask.blurred(6.0), |_| (hex(0x141428), 0.6));
    let look = Look { bulge: 0.1, ..*red };
    let crown = up(-0.26, 1.42);
    canvas.solid(&mask, &look, |p, color| {
        let away = p - crown;
        let fold = (away.y.atan2(away.x) * 9.0).sin();
        color * (1.0 + 0.1 * fold * smooth(0.05, 0.3, away.length()))
    });
    let middle = up(0.062, 1.115);
    let opening = canvas.shape(|p| oval(p, middle, vec2(0.158, 0.183)));
    let inside = opening.blurred(5.0);
    canvas.tint_mask(&inside, |_| (hex(0x481430), 0.8));
    canvas.fill(&opening, |_| (hex(0x3a1230), 1.0));
    let face = canvas.shape(|p| {
        oval(p, middle + vec2(0.012, -0.012), vec2(0.137, 0.155)).max(oval(
            p,
            middle,
            vec2(0.15, 0.175),
        ))
    });
    let skin = Look::new(0xb8685a, 0xf2bc92, 0xffe2b8, 0.05).rim(0xfff2d0, 0.008);
    canvas.solid(&face, &skin, |p, color| {
        let q = p - middle;
        let blush = smooth(0.036, 0.008, q.distance(vec2(-0.028, -0.062)))
            + smooth(0.028, 0.006, q.distance(vec2(0.118, -0.062)));
        mix(color, hex(0xe8705c), blush * 0.55)
    });
    for (x, wide) in [(0.012, 0.0205), (0.098, 0.0175)] {
        let eye = middle + vec2(x, -0.018);
        let mask = canvas.shape(|p| oval(p, eye, vec2(wide, 0.032)));
        canvas.fill(&mask, |p| {
            (
                mix(
                    hex(0x5a3038),
                    hex(0x1c1428),
                    smooth(-0.03, 0.01, p.y - eye.y),
                ),
                1.0,
            )
        });
        let shine = canvas.shape(|p| p.distance(eye + vec2(0.006, 0.012)) - 0.0075);
        canvas.fill(&shine, |_| (hex(0xffffff), 1.0));
        let brow = [
            eye + vec2(-0.022, 0.05),
            eye + vec2(0.0, 0.057),
            eye + vec2(0.02, 0.052),
        ];
        let brow = canvas.shape(|p| stroke(p, &brow, 0.0055, 0.004));
        canvas.fill(&brow, |_| (hex(0x5a2c2c), 0.8));
    }
    let nose = canvas.shape(|p| oval(p, middle + vec2(0.062, -0.047), vec2(0.011, 0.008)));
    canvas.fill(&nose, |_| (hex(0xd8806c), 0.75));
    let smile = [
        vec2(0.032, -0.082),
        vec2(0.056, -0.094),
        vec2(0.082, -0.081),
    ]
    .map(|at| middle + at);
    let smile = curve(&smile, 5);
    let smile = canvas.shape(|p| stroke(p, &smile, 0.0045, 0.0035));
    canvas.fill(&smile, |_| (hex(0x8a3a3c), 0.95));
    // Locks of hair over the forehead.
    let hair = Look::new(0x2a1626, 0x6b3a2c, 0xc07a48, 0.02);
    for lock in [
        [
            vec2(-0.12, 0.05),
            vec2(-0.105, 0.14),
            vec2(-0.02, 0.165),
            vec2(-0.045, 0.1),
            vec2(-0.1, -0.02),
        ],
        [
            vec2(-0.07, 0.13),
            vec2(0.0, 0.178),
            vec2(0.07, 0.15),
            vec2(0.02, 0.09),
            vec2(-0.035, 0.058),
        ],
        [
            vec2(0.03, 0.155),
            vec2(0.075, 0.158),
            vec2(0.125, 0.1),
            vec2(0.115, 0.05),
            vec2(0.075, 0.1),
        ],
    ] {
        let lock = closed(&lock.map(|at| middle + at), 6);
        let mask = canvas.shape(|p| polygon(p, &lock)).within(&opening);
        canvas.tint_mask(&mask.blurred(3.0), |_| (hex(0x7a3a34), 0.45));
        canvas.solid(&mask, &hair, |p, color| {
            color * (1.0 + 0.25 * ((p.x * 1.6 - p.y) * 170.0).sin() * 0.5)
        });
    }
}
