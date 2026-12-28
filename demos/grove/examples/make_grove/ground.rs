//! The ground of the whole path, painted at once and then cut in pieces.

use std::f32::consts::FRAC_PI_2;

use quilha_engine::glam::{Vec2, vec2};

use crate::paint::{
    Canvas, Dab, Look, Rgb, Rng, SUN, block, curve, fbm, hex, mix, noise, polygon, ramp, smooth,
};
use crate::things::moss;
use crate::trees::wood;

/// Corners of the top of the ground. The colliders of the scene are the same.
const TOP: [Vec2; 12] = [
    vec2(-4.5, 0.0),
    vec2(14.0, 0.0),
    vec2(14.0, 2.0),
    vec2(24.0, 2.0),
    vec2(30.0, 0.0),
    vec2(39.2, 0.0),
    vec2(39.2, 1.2),
    vec2(41.4, 1.2),
    vec2(41.4, 0.0),
    vec2(47.4, 0.0),
    vec2(47.4, 2.8),
    vec2(58.5, 2.8),
];
const BOTTOM: f32 = -2.0;
/// Where the pieces are cut: x, and the top of what is between it and the next.
const CUTS: [(f32, f32); 6] = [
    (-4.25, 0.6),
    (13.5, 2.6),
    (30.0, 0.6),
    (39.0, 1.8),
    (46.5, 3.4),
    (58.0, 0.0),
];
/// Things that never move, as their middle and half of their width.
const SHADOWS: [(f32, f32); 8] = [
    (6.0, 0.3),
    (20.0, 0.3),
    (37.9, 0.3),
    (49.4, 0.3),
    (36.6, 0.85),
    (44.0, 0.6),
    (52.0, 1.7),
    (-1.4, 1.6),
];

/// The height of the ground, and how much it leans.
fn surface(x: f32) -> (f32, Vec2) {
    for pair in TOP.windows(2) {
        let along = pair[1] - pair[0];
        if along.x > 0.0 && x < pair[1].x {
            let t = (x - pair[0].x) / along.x;
            return (pair[0].y + along.y * t, along.normalize());
        }
    }
    (TOP[TOP.len() - 1].y, Vec2::X)
}

/// How far the nearest edge above is, for the grass to end before a cliff.
fn cliff(x: f32) -> f32 {
    let edges = [14.0, 39.2, 41.4, 47.4];
    edges
        .iter()
        .fold(9.0, |near, edge: &f32| near.min((x - edge).abs()))
}

fn earth(depth: f32) -> Rgb {
    ramp(
        &[
            (0.0, hex(0x9a6448)),
            (0.14, hex(0x74493f)),
            (0.4, hex(0x503742)),
            (0.85, hex(0x2f2b41)),
            (1.5, hex(0x1a1f35)),
            (2.2, hex(0x131829)),
        ],
        depth,
    )
}

/// The pieces of the ground and, with the same cuts, the grass in front of what
/// walks on it.
pub fn ground() -> Vec<(String, Canvas)> {
    let (left, right) = (CUTS[0].0, CUTS[CUTS.len() - 1].0);
    let mut canvas = Canvas::new(vec2(left, BOTTOM), vec2(right, 3.4), 160.0);
    let mut corners = TOP.to_vec();
    corners.extend([vec2(58.5, -6.0), vec2(-4.5, -6.0)]);
    let deep = |p: Vec2| -polygon(p, &corners);
    let rough = |p: Vec2| fbm(p * 2.6, 3, 201) * 0.05 + noise(p * 11.0, 203) * 0.012;
    let body = canvas.shape(|p| {
        let depth = deep(p);
        // Walls are rougher than what is walked on.
        let wall = smooth(0.02, 0.3, surface(p.x).0 - p.y);
        if depth > 0.4 {
            -depth
        } else {
            0.02 - depth + rough(p) * wall
        }
    });
    canvas.fill(&body, |p| {
        let depth = deep(p) + fbm(p * vec2(0.9, 1.6), 4, 207) * 0.5;
        let layers = noise(vec2(p.x * 0.5, p.y * 5.0 + noise(p * 0.7, 209) * 2.0), 211);
        let color = earth(depth.max(0.0));
        (color * (1.0 + layers * 0.16), 1.0)
    });
    let mut rng = Rng::new(213);
    // Touches of the brush, fewer where it is dark.
    for _ in 0..52_000 {
        // The strip left of the start is only for wide screens, and painting it
        // apart leaves the strokes of the rest as they were.
        let at = vec2(rng.within(-4.0..=right), rng.within(BOTTOM..=3.0));
        let depth = deep(at);
        if depth < 0.0 || rng.unit() < smooth(0.3, 1.7, depth) * 0.93 {
            continue;
        }
        let warm = rng.within(-0.22..=0.3);
        let color = earth((depth - warm * (0.4 + depth)).max(0.0));
        let size = rng.within(0.05..=0.22);
        canvas.dab(
            Dab {
                at,
                angle: noise(at * 0.8, 217) * 0.9 + rng.within(-0.3..=0.3),
                length: size,
                width: size * rng.within(0.2..=0.45),
                color,
                opacity: rng.within(0.25..=0.7),
            },
            true,
        );
    }
    stones(&mut canvas, &mut rng, &deep);
    roots(&mut canvas, &mut rng);
    // The edges that see the sun, and those that do not.
    canvas.tint(|p| {
        let depth = deep(p);
        if depth > 0.5 {
            return (hex(0), 0.0);
        }
        let step = 0.03;
        let toward = vec2(
            deep(p - Vec2::X * step) - deep(p + Vec2::X * step),
            deep(p - Vec2::Y * step) - deep(p + Vec2::Y * step),
        ) / (2.0 * step);
        let lit = toward.dot(SUN);
        if lit > 0.0 {
            let line = smooth(0.09, 0.0, depth + noise(p * 6.0, 219) * 0.03);
            (hex(0xf2a462), line * lit * 0.75)
        } else {
            (hex(0x1c2440), smooth(0.5, 0.0, depth) * -lit * 0.55)
        }
    });
    turf(&mut canvas, &mut rng);
    for (x, half) in SHADOWS {
        canvas.tint(|p| {
            let top = surface(p.x).0;
            let away = vec2((p.x - x) / (half * 1.35), (p.y - top) / 0.16);
            (hex(0x0f1c2c), smooth(1.0, 0.25, away.length()) * 0.75)
        });
    }
    let mut front = canvas.empty_like();
    front_grass(&mut front, &mut rng);
    let mut pieces = Vec::new();
    for (i, pair) in CUTS.windows(2).enumerate() {
        let [(from, top), (to, _)] = [pair[0], pair[1]];
        pieces.push((
            format!("ground-{}", i + 1),
            canvas.cut(vec2(from, BOTTOM), vec2(to, top)),
        ));
        // The grass needs only what is near the top of each piece.
        let low = [-0.3, -0.3, -0.3, -0.3, -0.3][i];
        pieces.push((
            format!("grass-{}", i + 1),
            front.cut(vec2(from, low), vec2(to, top)),
        ));
    }
    pieces
}

fn stones(canvas: &mut Canvas, rng: &mut Rng, deep: &(impl Fn(Vec2) -> f32 + Sync)) {
    let mut placed: Vec<(Vec2, f32)> = Vec::new();
    for attempt in 0..5000 {
        let at = vec2(rng.within(-4.0..=58.0), rng.within(-1.7..=2.7));
        let size = if attempt < 1100 {
            0.08 + 0.32 * rng.unit().powi(2)
        } else {
            rng.within(0.018..=0.055)
        };
        let depth = deep(at);
        let free = placed
            .iter()
            .all(|(other, radius)| at.distance(*other) > (size + radius) * 1.25 + 0.02);
        if depth < size + 0.16 || depth > 1.35 || !free {
            continue;
        }
        placed.push((at, size));
        let flat = rng.within(0.6..=0.85);
        let tilt = Vec2::from_angle(rng.within(-0.5..=0.5));
        let seed = attempt as u32;
        let pad = Vec2::splat(size * 1.5);
        let mask = canvas.shape_in(at - pad, at + pad, |p| {
            let q = tilt.rotate(p - at) / vec2(1.0, flat);
            let angle = q.normalize_or_zero();
            q.length() - size * (1.0 + noise(angle * 1.1, seed) * 0.28)
        });
        // Less and less light the deeper it is.
        let look = Look::new(0x2b2c44, 0x5c5262, 0xb08c7c, size * 0.42);
        let look = look.faded(earth(depth), smooth(0.1, 1.5, depth) * 0.85 + 0.08);
        let shadow = mask.blurred(size * 0.16 * canvas.density);
        canvas.fill(&shadow, |_| (hex(0x12162a), 0.6));
        canvas.solid(&mask, &look, |p, color| {
            let grain = fbm(p * 9.0, 3, seed) * 0.35 + noise(p * 38.0, seed) * 0.05;
            color * (1.0 + grain)
        });
    }
}

fn roots(canvas: &mut Canvas, rng: &mut Rng) {
    let look = Look::new(0x2a2034, 0x5f4440, 0xb98458, 0.03);
    let mut x = -3.6;
    while x < 57.5 {
        let (top, _) = surface(x);
        let mut at = vec2(x, top - 0.12);
        let mut heading = rng.within(-2.6..=-0.6);
        let mut line = vec![at];
        for _ in 0..rng.within(3.0..=6.0) as usize {
            heading += rng.within(-0.6..=0.6);
            heading = heading.clamp(-2.7, -0.45);
            at += Vec2::from_angle(heading) * rng.within(0.12..=0.24);
            line.push(at);
        }
        if cliff(x) > 0.8 {
            let thick = rng.within(0.015..=0.04);
            let line = curve(&line, 4);
            let split = line[line.len() / 2];
            let side = vec2(rng.within(-0.3..=0.3), -rng.within(0.15..=0.35));
            let fork = curve(&[split, split + side * vec2(0.8, 0.4), split + side], 4);
            wood(canvas, &fork, thick * 0.55, 0.004, &look, rng);
            wood(canvas, &line, thick, 0.005, &look, rng);
        }
        x += rng.within(0.7..=2.6);
    }
}

/// How well grass grows at a place, from 0 to 1.
fn lush(x: f32) -> f32 {
    0.62 + noise(vec2(x * 0.7, 3.0), 223) * 0.42 + noise(vec2(x * 2.9, 8.0), 227) * 0.22
}

fn turf(canvas: &mut Canvas, rng: &mut Rng) {
    let (dark, wet) = (hex(0x17333c), hex(0x245050));
    // Moss and the roots of the grass hang over the earth.
    for _ in 0..21_000 {
        let x = rng.within(-4.0..=58.0);
        let (top, along) = surface(x);
        let hang = 0.07 + 0.13 * lush(x) * (0.6 + 0.6 * noise(vec2(x * 4.0, 1.0), 229).abs());
        let down = rng.unit() * hang;
        let tone = mix(
            hex(0x4d7a4c),
            dark,
            (down / hang).powf(0.7) + rng.within(-0.2..=0.2),
        );
        canvas.dab(
            Dab {
                at: vec2(x, top - down),
                angle: along.y.atan2(along.x) - FRAC_PI_2 + rng.within(-0.6..=0.6),
                length: rng.within(0.05..=0.12),
                width: rng.within(0.016..=0.034),
                color: tone,
                opacity: 1.0,
            },
            false,
        );
    }
    // Tufts that hang over the edges of the cliffs.
    for (edge, side) in [(14.0, -1.0), (39.2, -1.0), (41.4, 1.0), (47.4, -1.0)] {
        let top = surface(edge - side * 0.05).0;
        for _ in 0..70 {
            let root = vec2(
                edge - side * rng.within(0.0..=0.16),
                top + rng.within(-0.05..=0.02),
            );
            let tip = root + vec2(side * rng.within(0.03..=0.15), -rng.within(0.05..=0.3));
            let tone = mix(wet, hex(0x6f8f50), rng.unit());
            let tone = if side > 0.0 {
                mix(tone, hex(0xf0c068), 0.35)
            } else {
                tone
            };
            canvas.blade(root, tip, 0.022, dark, tone);
        }
    }
    let lines = [
        (0.27, 11_000, 0.0),
        (0.18, 14_000, -0.025),
        (0.1, 10_000, -0.055),
    ];
    for (line, (tall, count, sink)) in lines.into_iter().enumerate() {
        for _ in 0..count {
            let x = rng.within(-4.0..=58.0);
            tuft(canvas, rng, x, line, tall, sink);
        }
    }
    // The strip left of the start, with draws of its own.
    let mut strip = Rng::new(243);
    for (line, (tall, count, sink)) in lines.into_iter().enumerate() {
        for _ in 0..count / 200 {
            let x = strip.within(-4.25..=-3.95);
            tuft(canvas, &mut strip, x, line, tall, sink);
        }
    }
    litter(canvas, rng);
}

/// A blade of grass at `x`, of one of the three lines.
fn tuft(canvas: &mut Canvas, rng: &mut Rng, x: f32, line: usize, tall: f32, sink: f32) {
    let (dark, wet) = (hex(0x17333c), hex(0x245050));
    let (top, along) = surface(x);
    let grown = (lush(x).max(0.0).powf(1.4) * 1.15).max(0.38) * smooth(-0.05, 0.12, cliff(x));
    let clump = 0.65 + 0.6 * noise(vec2(x * 6.5, line as f32), 233).abs();
    let height = tall * grown * clump * rng.within(0.55..=1.35);
    let lean = noise(vec2(x * 1.8, 4.0), 239) * 0.4 + rng.within(-0.35..=0.4);
    let root = vec2(x, top + sink + rng.within(-0.025..=0.015));
    let up = along.perp();
    let tip = root + up * height + along * lean * height;
    let sunny = 0.62 + noise(vec2(x * 0.8, 6.0), 241) * 0.4 + rng.within(-0.25..=0.35);
    let tone = ramp(
        &[
            (0.0, hex(0x2f6058)),
            (0.4, hex(0x5f8a50)),
            (0.75, hex(0xb9a851)),
            (1.0, hex(0xf7cf7c)),
        ],
        sunny - 0.16 * line as f32,
    );
    canvas.blade(
        root,
        tip,
        rng.within(0.014..=0.026),
        mix(dark, wet, 0.6),
        tone,
    );
}

/// Small flowers and fallen leaves.
fn litter(canvas: &mut Canvas, rng: &mut Rng) {
    for _ in 0..240 {
        let x = rng.within(-4.0..=58.0);
        let (top, _) = surface(x);
        if noise(vec2(x * 0.9, 11.0), 251) < 0.1 || cliff(x) < 0.15 {
            continue;
        }
        let tall = rng.within(0.09..=0.2);
        let head = vec2(x + rng.within(-0.03..=0.05), top + tall);
        canvas.blade(
            vec2(x, top - 0.02),
            head,
            0.014,
            hex(0x24504f),
            hex(0x6f8f50),
        );
        let petals = if noise(vec2(x * 0.35, 2.0), 257) > 0.0 {
            0xffe9c4
        } else {
            0xf3a6b4
        };
        for i in 0..5 {
            let angle = i as f32 * std::f32::consts::TAU / 5.0 + x;
            canvas.dab(
                Dab {
                    at: head + Vec2::from_angle(angle) * vec2(0.016, 0.012),
                    angle,
                    length: 0.034,
                    width: 0.02,
                    color: mix(hex(petals), hex(0xb07c94), rng.within(0.0..=0.35)),
                    opacity: 1.0,
                },
                false,
            );
        }
        let middle = canvas.shape_in(head - 0.05, head + 0.05, |p| p.distance(head) - 0.008);
        canvas.fill(&middle, |_| (hex(0xf0b040), 1.0));
    }
    for _ in 0..330 {
        let x = rng.within(-4.0..=58.0);
        let (top, along) = surface(x);
        let size = rng.within(0.05..=0.09);
        let tone = mix(hex(0x8f4a3c), hex(0xf0a850), rng.unit());
        canvas.dab(
            Dab {
                at: vec2(x, top - rng.within(-0.02..=0.06)),
                angle: along.y.atan2(along.x) + rng.within(-0.5..=0.5),
                length: size,
                width: size * 0.45,
                color: tone,
                opacity: 1.0,
            },
            false,
        );
    }
}

/// Loose blades that cover the feet of what walks by.
fn front_grass(canvas: &mut Canvas, rng: &mut Rng) {
    for _ in 0..6200 {
        let x = rng.within(-4.0..=58.0);
        let (top, along) = surface(x);
        let clump = noise(vec2(x * 1.3, 9.0), 263) + 0.12;
        // Nothing hides the plate that opens the gate.
        if clump < 0.0 || cliff(x) < 0.12 || (x - 34.0).abs() < 0.95 {
            continue;
        }
        let height = (0.07 + 0.13 * clump) * rng.within(0.6..=1.3);
        let root = vec2(x, top - rng.within(0.05..=0.09));
        let lean = rng.within(-0.4..=0.45) * height;
        let tip = root + along.perp() * (height + 0.05) + along * lean;
        let tone = mix(hex(0x3f7056), hex(0xd8b75c), rng.within(-0.1..=0.75));
        canvas.blade(root, tip, rng.within(0.016..=0.028), hex(0x1b3f45), tone);
    }
}

/// A flat rock to climb on, 0.7 by 0.7 meters with its top at 0.6.
pub fn step_rock() -> Canvas {
    let mut canvas = Canvas::new(vec2(-0.45, -0.2), vec2(0.45, 0.75), 160.0);
    let mut rng = Rng::new(271);
    let mask = canvas
        .shape(|p| block(p, vec2(0.0, 0.2), vec2(0.7, 0.8), 0.09) + noise(p * 6.0, 273) * 0.018);
    let look = Look::new(0x262c46, 0x5a5366, 0xb8947e, 0.13).rim(0xffc98a, 0.012);
    canvas.solid(&mask, &look, |p, color| {
        let crack = smooth(0.02, 0.0, (fbm(p * 3.0, 3, 277)).abs());
        color * (1.0 + fbm(p * 7.0, 4, 279) * 0.35) * (1.0 - crack * 0.4)
    });
    canvas.tint(|p| (hex(0x1c2338), smooth(0.35, -0.1, p.y) * 0.7));
    moss(
        &mut canvas,
        &mut rng,
        vec2(-0.35, 0.585),
        vec2(0.35, 0.585),
        0.17,
    );
    canvas
}
