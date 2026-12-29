//! The one who carries the light: a small person with a red cape, seen from the
//! side and facing right.

use quilha_engine::glam::{Vec2, vec2};

use demo_grove::poses::{Foot, HIP, pose};
use demo_grove::scarf::{LONG, PIECE, SHORT, THICK};

use crate::paint::{
    Canvas, Look, closed, curve, hex, mix, noise, oval, polygon, smooth, stroke, turned,
};
use crate::things::lamp;

const BONE: f32 = 0.24;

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
    let hip = HIP + pose.shift;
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

/// The tails of the scarf in thin pieces, from the neck to the tip, that the
/// game lays one after the other along a line that bends: first those of the
/// long tail and then those of the short one, which is behind it. The first line
/// is lit from the left of who goes from the neck to the tip and the second one
/// from the right, for the game to mix as a piece turns.
pub fn scarf_tails() -> Canvas {
    let lit = [Vec2::Y, Vec2::NEG_Y].map(|sun| (tail(LONG, 0.0, sun), tail(SHORT, 0.38, sun)));
    super::sheet(LONG + SHORT, 2, |index, _| {
        let (long, short) = &lit[index / (LONG + SHORT)];
        let piece = index % (LONG + SHORT);
        let (tail, piece, last) = match piece.checked_sub(LONG) {
            None => (long, piece, LONG - 1),
            Some(piece) => (short, piece, SHORT - 1),
        };
        let middle = (piece as f32 + 0.5) * PIECE;
        let half = demo_grove::scarf::PICTURE * 0.5;
        let mut part = tail.cut(vec2(middle, 0.0) - half, vec2(middle, 0.0) + half);
        // Each one goes well under its neighbors and ends softly, so that no
        // edge shows where the line bends.
        part.fade(|p| {
            let away = p.x - middle;
            if piece == last && away > 0.0 {
                1.0
            } else {
                smooth(half.x * 0.95, PIECE * 1.1, away.abs())
            }
        });
        part.halved()
    })
}

/// A tail laid straight, with its neck at the origin and its tip to the right.
fn tail(pieces: usize, dark: f32, sun: Vec2) -> Canvas {
    let long = pieces as f32 * PIECE;
    let mut canvas = Canvas::new(vec2(-0.1, -0.1), vec2(long + 0.1, 0.1), 640.0);
    canvas.sun = sun;
    // Round at the tip, which is the end of the last piece.
    let line = [vec2(-0.05, 0.0), vec2(long - THICK, 0.0)];
    let mask = canvas.shape(|p| stroke(p, &line, 0.032, THICK));
    // No line of light at the edge: mixed with the shade of the other light it
    // would be gray.
    let wool = Look::new(0x8a4e3c, 0xe8aa42, 0xffe594, 0.04);
    let wool = wool.faded(hex(0x5a3040), dark);
    canvas.solid(&mask, &wool, |p, color| {
        let back = long - THICK - p.x;
        // Two stripes near the end.
        let stripe =
            smooth(0.012, 0.007, (back - 0.025).abs()) + smooth(0.012, 0.007, (back - 0.065).abs());
        let ribs = (p.x * 210.0).sin() * 0.05 + noise(p * 70.0, 507) * 0.06;
        mix(color, hex(0xb84438), stripe.min(1.0) * 0.85) * (1.0 + ribs)
    });
    // In the shadow of the hood and the cape.
    canvas.tint(|p| (hex(0x2a1830), 0.6 * smooth(0.15, 0.02, p.x)));
    canvas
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
