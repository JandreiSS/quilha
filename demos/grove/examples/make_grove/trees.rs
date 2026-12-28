//! Everything with leaves: the woods behind, the trees and what grows in front.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use quilha_engine::glam::{Vec2, vec2, vec3};

use crate::paint::{
    Canvas, Dab, Look, Rgb, Rng, SUN, curve, fbm, hex, mix, noise, ramp, smooth, stroke,
};

/// From what is hidden from the sun to what lets it through.
#[derive(Clone, Copy)]
pub struct Leaves {
    pub deep: Rgb,
    pub shade: Rgb,
    pub base: Rgb,
    pub light: Rgb,
    pub rim: Rgb,
}

impl Leaves {
    pub fn new(colors: [u32; 5]) -> Self {
        let [deep, shade, base, light, rim] = colors.map(hex);
        Self {
            deep,
            shade,
            base,
            light,
            rim,
        }
    }

    pub fn faded(self, haze: Rgb, amount: f32) -> Self {
        Self {
            deep: mix(self.deep, haze, amount),
            shade: mix(self.shade, haze, amount),
            base: mix(self.base, haze, amount),
            light: mix(self.light, haze, amount),
            rim: mix(self.rim, haze, amount * 0.5),
        }
    }

    fn at(&self, lit: f32) -> Rgb {
        let stops = [
            (0.0, self.deep),
            (0.3, self.shade),
            (0.58, self.base),
            (0.82, self.light),
            (1.0, self.rim),
        ];
        ramp(&stops, lit)
    }
}

pub const GREEN: [u32; 5] = [0x16303c, 0x23505a, 0x4a7c5c, 0xb2a84e, 0xffd982];
pub const OLIVE: [u32; 5] = [0x1f3038, 0x35534c, 0x6d7b48, 0xd1a548, 0xffe08c];
pub const AMBER: [u32; 5] = [0x3a2838, 0x74404a, 0xbb6444, 0xf0a04c, 0xffe29a];

/// Heaps of leaves. Each heap is a ball for the light, and the lower ones hide
/// the dark side of the higher ones.
pub fn foliage(
    canvas: &mut Canvas,
    rng: &mut Rng,
    heaps: &[(Vec2, f32)],
    colors: &Leaves,
    leaf: f32,
) {
    let mut heaps = heaps.to_vec();
    heaps.sort_by(|(a, _), (b, _)| b.y.total_cmp(&a.y));
    let low = heaps
        .iter()
        .fold(Vec2::MAX, |low, (at, r)| low.min(*at - *r));
    let high = heaps
        .iter()
        .fold(Vec2::MIN, |high, (at, r)| high.max(*at + *r));
    for &(at, radius) in &heaps {
        let across = (at - low) / (high - low).max(Vec2::splat(1e-3));
        // Of the whole crown, before that of the heap.
        let ambient = (across.x - 0.5) * 0.24 + (across.y - 0.5) * 0.3;
        let count = (radius * radius / (leaf * leaf) * 26.0) as usize;
        for i in 0..count {
            let order = i as f32 / count as f32;
            let spread = 1.0 + 0.13 * noise(at * 3.0 + vec2(order * 40.0, 0.0), 3);
            let place = rng.disc() * spread;
            // The first ones are the dark bottom, and the last ones the lit top.
            let toward = place.dot(SUN) * 0.5 + 0.5;
            if order > 0.35 && toward < (order - 0.35) * 1.1 * rng.unit() {
                continue;
            }
            let height = (1.0 - place.length_squared()).max(0.0).sqrt();
            let normal = vec3(place.x, place.y, height);
            let sun = normal.dot(vec3(0.6, 0.62, 0.5));
            let clump = fbm((at + place * radius) / leaf * 0.22, 3, 19) * 0.55;
            let depth = if order < 0.35 { -0.34 } else { 0.0 };
            let edge = smooth(0.72, 1.0, place.length()) * smooth(0.1, 0.9, place.dot(SUN)) * 0.28;
            let lit = 0.36 + sun * 0.34 + ambient + clump + depth + edge + rng.within(-0.07..=0.07);
            let size = leaf * rng.within(0.7..=1.25);
            canvas.dab(
                Dab {
                    at: at + place * radius,
                    angle: place.y.atan2(place.x) + rng.within(-0.9..=0.9),
                    length: size,
                    width: size * rng.within(0.42..=0.6),
                    color: colors.at(lit.clamp(0.0, 1.0)),
                    opacity: 1.0,
                },
                false,
            );
        }
    }
}

/// Wood that follows a line: a trunk or a branch, with its bark.
pub fn wood(canvas: &mut Canvas, line: &[Vec2], from: f32, to: f32, look: &Look, rng: &mut Rng) {
    let pad = Vec2::splat(from.max(to) * 2.0);
    let low = line.iter().fold(Vec2::MAX, |low, p| low.min(*p)) - pad;
    let high = line.iter().fold(Vec2::MIN, |high, p| high.max(*p)) + pad;
    let mask = canvas.shape_in(low, high, |p| {
        stroke(p, line, from, to) + noise(p / from.max(0.03) * 1.3, 23) * from * 0.1
    });
    canvas.solid(&mask, look, |_, color| color);
    let long = line
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum::<f32>();
    let marks = (long / from.max(0.02) * 26.0) as usize;
    for _ in 0..marks {
        let t = rng.unit() * (line.len() - 1) as f32;
        let i = (t as usize).min(line.len() - 2);
        let along = (line[i + 1] - line[i]).normalize_or_zero();
        let radius = from + (to - from) * t / (line.len() - 1) as f32;
        let side = rng.within(-0.95..=0.95);
        let at = line[i].lerp(line[i + 1], t.fract()) + along.perp() * side * radius;
        // To the right of a line that goes up is the side of the sun.
        let lit = -along.perp().dot(SUN) * -side;
        let dark = rng.unit() < 0.6;
        let color = if dark {
            look.shade
        } else {
            mix(look.base, look.light, 0.5 + lit)
        };
        canvas.dab(
            Dab {
                at,
                angle: along.y.atan2(along.x) + rng.within(-0.12..=0.12),
                length: radius * rng.within(0.6..=1.9),
                width: (radius * rng.within(0.05..=0.16)).max(1.2 / canvas.density),
                color,
                opacity: rng.within(0.25..=0.7)
                    * smooth(0.0, 0.06, from)
                    * if dark { 1.0 } else { 0.4 + 0.6 * lit.max(0.0) },
            },
            true,
        );
    }
}

const BARK: Look = Look {
    shade: vec3(0.018, 0.026, 0.05),
    base: vec3(0.085, 0.06, 0.062),
    light: vec3(0.35, 0.19, 0.11),
    bulge: 0.12,
    rim: vec3(1.0, 0.62, 0.3),
    rim_width: 0.02,
};

struct Tree {
    seed: u64,
    colors: [u32; 5],
    /// The trunk, from the ground up, and its thickness.
    trunk: &'static [(f32, f32)],
    girth: f32,
    /// Where a branch leaves the trunk, from 0 to 1, and where it ends.
    branches: &'static [(f32, f32, f32)],
    heaps: &'static [(f32, f32, f32)],
}

/// The trees right behind the path. All of them fit the same 8 by 9.4 meters,
/// with the ground 1.4 meters above the bottom.
const TREES: [Tree; 4] = [
    Tree {
        seed: 31,
        colors: GREEN,
        trunk: &[
            (0.1, -1.4),
            (0.0, 0.3),
            (-0.25, 1.8),
            (0.1, 3.2),
            (0.0, 4.6),
        ],
        girth: 0.34,
        branches: &[
            (0.52, -1.9, 4.0),
            (0.62, 1.9, 4.3),
            (0.78, -1.0, 5.6),
            (0.8, 1.0, 5.8),
        ],
        heaps: &[
            (0.0, 6.5, 1.15),
            (-1.2, 6.0, 1.1),
            (1.3, 6.1, 1.1),
            (-2.2, 4.9, 1.05),
            (2.3, 5.0, 1.0),
            (0.2, 5.4, 1.2),
            (-1.1, 4.7, 0.95),
            (1.4, 4.7, 0.95),
            (-2.6, 4.1, 0.7),
            (2.9, 4.3, 0.6),
        ],
    },
    Tree {
        seed: 37,
        colors: OLIVE,
        trunk: &[
            (-0.5, -1.4),
            (-0.35, 0.4),
            (0.15, 1.9),
            (0.35, 3.4),
            (-0.1, 5.2),
        ],
        girth: 0.27,
        branches: &[(0.45, 1.7, 3.6), (0.6, -1.5, 4.7), (0.8, 1.1, 5.9)],
        heaps: &[
            (-0.2, 6.9, 0.95),
            (0.9, 6.3, 0.95),
            (-1.2, 6.1, 0.9),
            (-0.1, 5.9, 0.9),
            (-1.8, 5.1, 0.8),
            (1.9, 4.1, 0.85),
            (1.2, 3.8, 0.6),
            (2.5, 3.8, 0.5),
            (0.5, 5.3, 0.7),
        ],
    },
    Tree {
        seed: 41,
        colors: AMBER,
        trunk: &[(0.0, -1.4), (0.1, 0.2), (0.4, 1.4), (0.1, 2.7), (0.4, 4.0)],
        girth: 0.3,
        branches: &[
            (0.5, -1.6, 3.3),
            (0.62, 1.9, 3.9),
            (0.75, -0.7, 4.9),
            (0.8, 1.2, 5.0),
        ],
        heaps: &[
            (0.4, 5.7, 1.05),
            (-0.8, 5.2, 0.95),
            (1.6, 5.1, 0.95),
            (0.4, 4.7, 1.0),
            (-1.9, 4.0, 0.85),
            (2.4, 4.3, 0.8),
            (-1.0, 3.9, 0.7),
            (1.5, 3.9, 0.7),
            (-2.5, 3.5, 0.5),
        ],
    },
    Tree {
        seed: 43,
        colors: GREEN,
        trunk: &[
            (0.6, -1.4),
            (0.5, 0.4),
            (0.0, 1.8),
            (0.1, 3.6),
            (0.5, 5.4),
            (0.4, 6.6),
        ],
        girth: 0.38,
        branches: &[
            (0.5, -2.0, 4.1),
            (0.56, 2.1, 4.8),
            (0.72, -1.2, 6.2),
            (0.8, 1.7, 6.6),
        ],
        heaps: &[
            (0.4, 7.0, 0.85),
            (-1.0, 6.7, 0.85),
            (1.7, 6.8, 0.8),
            (-2.2, 4.5, 0.95),
            (-3.0, 4.1, 0.6),
            (-1.4, 4.4, 0.65),
            (2.3, 5.1, 0.9),
            (3.0, 4.8, 0.55),
            (0.5, 6.0, 0.9),
            (-0.8, 5.8, 0.75),
            (1.6, 5.9, 0.75),
        ],
    },
];

/// One of the trees. With a `side` of -1 it grows to the other side, which a
/// mirrored image could not do: the sun would be on its left.
pub fn tree(which: usize, side: f32) -> Canvas {
    let tree = &TREES[which];
    let mut rng = Rng::new(tree.seed + if side < 0.0 { 100 } else { 0 });
    let haze = hex(0xd99a80);
    let mut canvas = Canvas::new(vec2(-4.0, -1.4), vec2(4.0, 8.0), 110.0);
    let bark = BARK.faded(haze, 0.24);
    let colors = Leaves::new(tree.colors).faded(haze, 0.2);
    let points: Vec<Vec2> = tree.trunk.iter().map(|&(x, y)| vec2(x * side, y)).collect();
    let trunk = curve(&points, 8);
    // Small heaps around the big ones break their round outline.
    let mut heaps = Vec::new();
    for &(x, y, r) in tree.heaps {
        let at = vec2(x * side, y);
        heaps.push((at, r * 0.7));
        for i in 0..7 {
            let angle = (i as f32 + rng.unit()) * TAU / 7.0;
            let away = Vec2::from_angle(angle) * vec2(1.15, 0.8) * r * rng.within(0.5..=0.85);
            heaps.push((at + away, r * rng.within(0.24..=0.46)));
        }
    }
    // Those in the shadow, behind the branches.
    let behind: Vec<(Vec2, f32)> = heaps
        .iter()
        .map(|&(at, r)| (at * vec2(0.9, 1.0) - vec2(0.12, 0.3), r * 0.95))
        .collect();
    let shadow = Leaves {
        base: colors.shade,
        light: mix(colors.shade, colors.base, 0.5),
        rim: colors.base,
        ..colors
    };
    foliage(&mut canvas, &mut rng, &behind, &shadow, 0.17);
    for &(along, x, y) in tree.branches {
        let from = trunk[(along * (trunk.len() - 1) as f32) as usize];
        let end = vec2(x * side, y);
        let away = end - from;
        let line = [
            from,
            from + away * vec2(0.42, 0.2),
            from + away * vec2(0.62, 0.52),
            from + away * vec2(0.93, 0.72),
            end,
        ];
        let line = curve(&line, 5);
        let radius = tree.girth * (1.05 - along) * 0.95;
        wood(&mut canvas, &line, radius, 0.04, &bark, &mut rng);
        for (i, side) in [(8, -1.0), (12, 1.0), (15, -1.0)] {
            let twig = line[i] + vec2(side * rng.within(0.35..=0.7), rng.within(0.5..=0.9));
            let bend = line[i].lerp(twig, 0.5) + vec2(side * 0.12, -0.08);
            wood(
                &mut canvas,
                &curve(&[line[i], bend, twig], 4),
                radius * 0.4,
                0.015,
                &bark,
                &mut rng,
            );
        }
    }
    // The trunk opens toward its roots.
    for (side, reach) in [(-1.0, 1.0), (1.0, 0.85), (-0.6, 0.5), (0.7, 0.4)] {
        let foot = trunk[12];
        let root = [
            foot + vec2(side * tree.girth * 0.35, 0.5),
            foot + vec2(side * tree.girth * 0.75, -0.35),
            foot + vec2(side * tree.girth * (1.2 + reach * 0.5), -0.95),
            foot + vec2(side * tree.girth * (1.8 + reach * 1.6), -1.4),
        ];
        wood(
            &mut canvas,
            &curve(&root, 5),
            tree.girth * 0.5,
            0.08,
            &bark,
            &mut rng,
        );
    }
    wood(
        &mut canvas,
        &trunk,
        tree.girth,
        tree.girth * 0.3,
        &bark,
        &mut rng,
    );
    foliage(&mut canvas, &mut rng, &heaps, &colors, 0.135);
    // The haze of the ground reaches the trunk.
    canvas.tint(|p| (haze, smooth(1.6, -0.8, p.y) * 0.55));
    canvas.fade(|p| smooth(-1.4, -0.5, p.y));
    canvas
}

/// A conifer with drooping branches.
fn conifer(canvas: &mut Canvas, rng: &mut Rng, root: Vec2, size: f32, colors: &Leaves) {
    let lean = rng.within(-0.02..=0.02) * size;
    let bark = colors.deep;
    canvas.blade(
        root,
        root + vec2(lean, size * 0.95),
        size * 0.035,
        bark,
        bark,
    );
    let tiers = 27;
    let wide = size * rng.within(0.17..=0.23);
    for tier in 0..tiers {
        let t = tier as f32 / tiers as f32;
        let y = size * (0.13 + 0.85 * t);
        let reach = wide * (1.0 - t).powf(0.85) * rng.within(0.72..=1.16);
        let twigs = 6 + ((1.0 - t) * 15.0) as usize;
        for i in 0..twigs {
            // From the outside in, so that the middle is in front.
            let side = if i % 2 == 0 { 1.0 } else { -1.0 };
            let out = 1.0 - i as f32 / twigs as f32;
            let x = side * out * reach;
            let droop = -0.55 - out * 0.3 + rng.within(-0.22..=0.22);
            let lit = 0.42 + side * out * 0.42 + t * 0.12 + rng.within(-0.12..=0.12);
            let length = size * 0.062 * rng.within(0.7..=1.4) * (1.2 - t * 0.6);
            canvas.dab(
                Dab {
                    at: root
                        + vec2(
                            lean * t + x * 0.85,
                            y - out * reach * 0.42 + size * rng.within(-0.012..=0.012),
                        ),
                    angle: if side > 0.0 { droop } else { PI - droop },
                    length,
                    width: length * 0.3,
                    color: colors.at(lit.clamp(0.0, 1.0)),
                    opacity: 1.0,
                },
                false,
            );
        }
    }
    let tip = root + vec2(lean, size * 1.02);
    canvas.blade(
        tip - vec2(0.0, size * 0.12),
        tip,
        size * 0.03,
        colors.base,
        colors.light,
    );
}

/// Rows of conifers that sink in the haze.
pub fn woods() -> Canvas {
    let mut canvas = Canvas::new(vec2(-9.0, -2.0), vec2(28.2, 5.2), 110.0);
    let mut rng = Rng::new(53);
    let haze = hex(0xf3b98e);
    let rows = [
        (0.62, 0.85, 1.9, 0.34),
        (0.36, 0.45, 2.4, 0.44),
        (0.1, 0.0, 3.0, 0.6),
    ];
    for (row, (fade, ground, size, gap)) in rows.into_iter().enumerate() {
        let colors = Leaves::new([0x263a55, 0x34566a, 0x5f7f74, 0xd09a62, 0xffd28a]);
        let colors = colors.faded(mix(haze, hex(0xb0819a), 0.45), fade);
        let mut line = canvas.empty_like();
        let mut x = canvas.left - 0.5;
        while x < 28.6 {
            // Clearings let the light through.
            let open = smooth(-0.2, 0.25, noise(vec2(x * 0.24, row as f32 * 5.0), 59));
            let tall = size * (0.5 + 0.55 * open) * rng.within(0.72..=1.15);
            let root = vec2(x, ground - 0.3 + noise(vec2(x * 0.3, 1.0), 61) * 0.3);
            conifer(&mut line, &mut rng, root, tall, &colors);
            x += gap * rng.within(0.55..=1.25);
        }
        line.tint(|p| {
            let drift = noise(vec2(p.x * 0.35, p.y * 0.7), 67 + row as u32) * 0.5;
            (
                haze,
                smooth(ground + 1.5, ground - 0.1, p.y + drift) * (0.95 - row as f32 * 0.08),
            )
        });
        canvas.over(&line);
        canvas.wash(|p| (haze, smooth(ground + 0.4, ground - 0.4, p.y) * 0.9));
    }
    canvas.fade(|p| smooth(-2.0, -1.1, p.y));
    canvas
}

/// A round bush, 2.4 by 1.5 meters.
pub fn bush(seed: u64, colors: [u32; 5]) -> Canvas {
    let mut canvas = Canvas::new(vec2(-1.2, -0.3), vec2(1.2, 1.2), 160.0);
    let mut rng = Rng::new(seed);
    let mut heaps = Vec::new();
    for i in 0..7 {
        let x = (i as f32 / 6.0 - 0.5) * 1.6;
        let high = 0.55 * (1.0 - (x / 1.05).powi(2)) + rng.within(-0.06..=0.1);
        heaps.push((vec2(x, high.max(0.08)), rng.within(0.26..=0.34)));
        heaps.push((vec2(x * 1.05, 0.05), 0.24));
    }
    foliage(&mut canvas, &mut rng, &heaps, &Leaves::new(colors), 0.085);
    canvas.fade(|p| smooth(-0.29, -0.12, p.y));
    canvas
}

/// One frond of a fern, bent by its weight, with room between its leaves.
fn frond(canvas: &mut Canvas, rng: &mut Rng, root: Vec2, tip: Vec2, colors: &Leaves) {
    let size = (tip - root).length();
    let middle = root.lerp(tip, 0.42) + vec2(0.0, size * 0.2);
    let line = curve(&[root, middle, tip], 13);
    let count = (line.len() - 1) as f32;
    let toward = (tip.x - root.x).signum();
    for (i, pair) in line.windows(2).enumerate() {
        let t = i as f32 / count;
        let along = pair[1] - pair[0];
        let angle = along.y.atan2(along.x);
        canvas.blade(
            pair[0],
            pair[1],
            size * 0.022 * (1.15 - t),
            colors.shade,
            colors.shade,
        );
        if t < 0.12 {
            continue;
        }
        let long = size * 0.24 * (1.02 - t).powf(0.75) * smooth(0.02, 0.35, t);
        for side in [-1.0, 1.0] {
            let long = long.max(size * 0.035) * rng.within(0.88..=1.1);
            let open = angle + side * (1.15 - t * 0.45);
            let up = open.sin();
            let lit = 0.45 + up * 0.24 + toward * 0.08 + t * 0.18 + rng.within(-0.07..=0.07);
            canvas.dab(
                Dab {
                    at: pair[0] + Vec2::from_angle(open) * long * 0.47,
                    angle: open,
                    length: long,
                    width: (long * 0.24).max(size * 0.016),
                    color: colors.at(lit),
                    opacity: 1.0,
                },
                false,
            );
        }
    }
}

/// A fern, 1.8 by 1.1 meters, with its root at the origin.
pub fn fern(seed: u64, colors: &Leaves, density: f32) -> Canvas {
    let mut canvas = Canvas::new(vec2(-0.95, -0.2), vec2(0.95, 0.95), density);
    let mut rng = Rng::new(seed);
    let fronds = 13;
    for i in 0..fronds {
        // The sides first, then the middle.
        let order = i as f32 / (fronds - 1) as f32;
        let side = if i % 2 == 0 { 1.0 } else { -1.0 };
        let reach = side * (0.84 - order * 0.7) * rng.within(0.88..=1.05);
        let tip = vec2(reach, 0.1 + order * 0.66 + rng.within(-0.06..=0.06));
        frond(
            &mut canvas,
            &mut rng,
            vec2(reach * 0.06, -0.08),
            tip,
            colors,
        );
    }
    canvas
}

/// Colors of what is so near that the light is all behind it.
fn near() -> Leaves {
    Leaves::new([0x0a1420, 0x0e1d2a, 0x142a36, 0x1f3d44, 0x3a5650])
}

/// A dark clump at the bottom of the view, out of focus: 5 by 2.4 meters.
pub fn thicket(seed: u64) -> Canvas {
    let mut canvas = Canvas::new(vec2(-2.5, -0.5), vec2(2.5, 1.9), 80.0);
    let mut rng = Rng::new(seed);
    let colors = near();
    for _ in 0..110 {
        let x = rng.within(-2.0..=2.0);
        let tall = (1.05 - (x * 0.42).powi(2)) * rng.within(0.45..=1.2);
        let lean = rng.within(-0.35..=0.35) + x * 0.08;
        let root = vec2(x, -0.45);
        let tip = root + vec2(lean, tall.max(0.25));
        canvas.blade(
            root,
            tip,
            0.06,
            colors.deep,
            mix(colors.base, colors.light, rng.unit()),
        );
    }
    for i in 0..24 {
        let x = rng.within(-1.5..=1.5);
        let side = if i % 2 == 0 { 1.0 } else { -1.0 };
        let reach = side * rng.within(0.35..=0.95);
        let root = vec2(x, -0.4);
        let tip = root + vec2(reach, rng.within(0.6..=1.5));
        frond(&mut canvas, &mut rng, root, tip, &colors);
    }
    let mut canvas = canvas.blurred(1.6);
    // It may be seen over dark ground, without an end.
    canvas.fade(|p| smooth(-0.5, 0.15, p.y));
    canvas
}

/// A branch that hangs into the view from above: 5 by 2.6 meters.
pub fn bough(seed: u64) -> Canvas {
    let mut canvas = Canvas::new(vec2(-2.5, -2.2), vec2(2.5, 0.4), 80.0);
    let mut rng = Rng::new(seed);
    let colors = near();
    let look = Look::new(0x0a1420, 0x101c28, 0x1c2f38, 0.05);
    let stem = curve(
        &[
            vec2(-2.2, 0.35),
            vec2(-0.9, -0.1),
            vec2(0.6, -0.25),
            vec2(2.1, -0.75),
        ],
        10,
    );
    wood(&mut canvas, &stem, 0.09, 0.02, &look, &mut rng);
    for i in 0..15 {
        let from = stem[(2 + i * 2).min(stem.len() - 1)];
        let down = vec2(rng.within(-0.35..=0.6), -rng.within(0.35..=1.25));
        let down = down * (1.05 - (from.x * 0.3).powi(2)).max(0.4);
        let twig = curve(&[from, from + down * 0.5 + vec2(0.1, 0.0), from + down], 7);
        for pair in twig.windows(2) {
            canvas.blade(pair[0], pair[1], 0.022, colors.deep, colors.deep);
            for side in [-1.0, 1.0] {
                let angle = -FRAC_PI_2 + side * rng.within(0.4..=1.0);
                let length = rng.within(0.16..=0.27);
                canvas.dab(
                    Dab {
                        at: pair[0] + Vec2::from_angle(angle) * length * 0.5,
                        angle,
                        length,
                        width: length * 0.46,
                        color: colors.at(rng.within(0.05..=0.85)),
                        opacity: 1.0,
                    },
                    false,
                );
            }
        }
    }
    canvas.fade(|p| smooth(0.38, 0.2, p.y) * smooth(2.45, 2.2, p.x.abs()));
    canvas.blurred(1.8)
}

/// Bushes in the haze at the feet of the trees: 24 by 2.6 meters.
pub fn undergrowth() -> Canvas {
    let mut canvas = Canvas::new(vec2(-12.0, -1.2), vec2(12.0, 1.4), 90.0);
    let mut rng = Rng::new(101);
    let haze = hex(0xa87d8c);
    for (row, (fade, ground)) in [(0.62, 0.25), (0.45, -0.25)].into_iter().enumerate() {
        let mut heaps = Vec::new();
        let mut x = -11.3;
        while x < 11.4 {
            let wave = noise(vec2(x * 0.45, row as f32 * 3.0), 103);
            let ends = smooth(11.9, 9.0, x.abs());
            let high = ground + wave * 0.5 + (ends - 1.0) * 0.6;
            let size = rng.within(0.24..=0.5);
            heaps.push((vec2(x, high), size));
            heaps.push((vec2(x + 0.1, high - 0.45), size));
            heaps.push((vec2(x, high - 0.85), size));
            x += size * rng.within(0.45..=1.0);
        }
        let colors = Leaves::new(if row == 0 { OLIVE } else { GREEN }).faded(haze, fade);
        let colors = Leaves {
            rim: colors.light,
            light: mix(colors.base, colors.light, 0.45),
            ..colors
        };
        for _ in 0..900 {
            let x = rng.within(-11.6..=11.6);
            let root = vec2(
                x,
                ground + noise(vec2(x * 0.45, row as f32 * 3.0), 103) * 0.5,
            );
            let tip = root + vec2(rng.within(-0.2..=0.2), rng.within(0.3..=0.75));
            canvas.blade(root, tip, 0.035, colors.shade, colors.light);
        }
        foliage(&mut canvas, &mut rng, &heaps, &colors, 0.15);
    }
    canvas.tint(|p| (haze, smooth(0.3, -1.0, p.y) * 0.5));
    canvas
}
