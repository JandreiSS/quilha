//! What is moved, pushed or lit along the way.

use std::f32::consts::{FRAC_PI_2, TAU};

use quilha_engine::glam::{Vec2, Vec3, vec2, vec3};

use crate::paint::{
    Canvas, Dab, Look, Rgb, Rng, block, closed, curve, fbm, hex, mix, noise, oval, polygon, smooth,
    stroke, turned,
};
use crate::trees::wood;

const DENSITY: f32 = 160.0;

/// Centered at the origin, with room for the edge to be smooth.
fn around(width: f32, height: f32) -> Canvas {
    let half = vec2(width, height) * 0.5;
    Canvas::new(-half, half, DENSITY)
}

const PINE: (u32, u32, u32) = (0x6b4038, 0xb97d4c, 0xe9b574);
const OAK: (u32, u32, u32) = (0x32242f, 0x694436, 0xa8734a);
const IRON: (u32, u32, u32) = (0x1c2233, 0x454a5c, 0x9a97a0);

fn look((shade, base, light): (u32, u32, u32), bulge: f32) -> Look {
    Look::new(shade, base, light, bulge)
}

/// A board with its grain along the longest side.
fn plank(
    canvas: &mut Canvas,
    center: Vec2,
    size: Vec2,
    degrees: f32,
    colors: (u32, u32, u32),
    seed: u32,
) {
    let reach = Vec2::splat(size.length() * 0.5 + 0.02);
    let back = |p: Vec2| turned(p, center, -degrees);
    let ends = |p: Vec2| noise(p * 23.0, seed) * 0.004;
    let mask = canvas.shape_in(center - reach, center + reach, |p| {
        block(back(p), center, size, 0.014) + ends(p)
    });
    // It throws a shadow on what is below.
    let shadow = mask.blurred(2.5);
    canvas.tint_mask(&shadow, |_| (hex(0x1c1420), 0.75));
    let tone = 0.9 + 0.22 * noise(vec2(seed as f32 * 0.71, 0.3), 301);
    canvas.solid(&mask, &look(colors, 0.02), |p, color| {
        let q = back(p) - center;
        let q = if size.x > size.y { q } else { vec2(q.y, q.x) };
        let wave = noise(q * vec2(2.2, 7.0), seed) * 0.35;
        // A knot bends the lines around it.
        let knot = vec2(
            noise(vec2(seed as f32, 0.7), 303) * size.max_element() * 0.4,
            0.0,
        );
        let near = (q - knot) * vec2(9.0, 26.0);
        let bend = (-near.length_squared() * 0.35).exp();
        let line = noise(
            vec2(q.x * 1.4, q.y * 48.0 + wave * 9.0 + bend * 5.0),
            seed + 1,
        );
        let fine = noise(vec2(q.x * 6.0, q.y * 130.0), seed + 2);
        let dark = smooth(0.05, 0.75, line) * 0.34 + bend * 0.42;
        color * (tone + fine * 0.09) * (1.0 - dark)
    });
}

/// The head of a nail or a rivet.
fn rivet(canvas: &mut Canvas, at: Vec2, radius: f32) {
    let ring = canvas.shape_in(at - radius * 3.0, at + radius * 3.0, |p| {
        p.distance(at) - radius
    });
    canvas.tint_mask(&ring.blurred(radius * DENSITY * 0.5), |_| {
        (hex(0x12121e), 0.8)
    });
    canvas.solid(
        &ring,
        &Look::new(0x23283a, 0x6c6a78, 0xe8cfb0, radius * 0.6),
        |_, color| color,
    );
}

fn iron(canvas: &mut Canvas, center: Vec2, size: Vec2, degrees: f32) {
    let reach = Vec2::splat(size.length() * 0.5 + 0.02);
    let mask = canvas.shape_in(center - reach, center + reach, |p| {
        block(turned(p, center, -degrees), center, size, 0.012)
    });
    canvas.tint_mask(&mask.blurred(3.0), |_| (hex(0x12121e), 0.7));
    canvas.solid(&mask, &look(IRON, 0.014), |p, color| {
        let rust = smooth(0.05, 0.5, fbm(p * 7.0, 3, 307));
        mix(color, hex(0x7c4a34), rust * 0.45) * (1.0 + noise(p * 40.0, 309) * 0.12)
    });
}

/// The light one, with sides of 0.8.
pub fn crate_light() -> Canvas {
    let mut canvas = around(0.86, 0.86);
    let back = canvas.shape(|p| block(p, Vec2::ZERO, Vec2::splat(0.78), 0.02));
    canvas.fill(&back, |_| (hex(0x2a1a24), 1.0));
    for i in 0..5 {
        let y = (i as f32 - 2.0) * 0.137;
        plank(
            &mut canvas,
            vec2(0.0, y),
            vec2(0.72, 0.128),
            0.0,
            PINE,
            311 + i,
        );
    }
    plank(&mut canvas, Vec2::ZERO, vec2(0.9, 0.09), 45.0, PINE, 317);
    // The brace does not reach out of the frame.
    let inside = |p: Vec2| (0.5 - block(p, Vec2::ZERO, Vec2::splat(0.76), 0.02) * DENSITY).min(1.0);
    canvas.fade(inside);
    for (i, side) in [-1.0, 1.0].into_iter().enumerate() {
        plank(
            &mut canvas,
            vec2(0.0, side * 0.35),
            vec2(0.8, 0.1),
            0.0,
            PINE,
            319 + i as u32,
        );
    }
    for (i, side) in [-1.0, 1.0].into_iter().enumerate() {
        plank(
            &mut canvas,
            vec2(side * 0.35, 0.0),
            vec2(0.1, 0.8),
            0.0,
            PINE,
            323 + i as u32,
        );
        for y in [-0.35, -0.12, 0.12, 0.35] {
            rivet(&mut canvas, vec2(side * 0.35, y), 0.011);
        }
    }
    canvas
}

/// The heavy one, with sides of 1.0 and iron at the corners.
pub fn crate_heavy() -> Canvas {
    let mut canvas = around(1.06, 1.06);
    let back = canvas.shape(|p| block(p, Vec2::ZERO, Vec2::splat(0.98), 0.02));
    canvas.fill(&back, |_| (hex(0x150f1a), 1.0));
    for i in 0..4 {
        let x = (i as f32 - 1.5) * 0.21;
        plank(&mut canvas, vec2(x, 0.0), vec2(0.2, 0.9), 0.0, OAK, 331 + i);
    }
    for (i, side) in [-1.0, 1.0].into_iter().enumerate() {
        plank(
            &mut canvas,
            vec2(0.0, side * 0.42),
            vec2(1.0, 0.16),
            0.0,
            OAK,
            337 + i as u32,
        );
        plank(
            &mut canvas,
            vec2(side * 0.42, 0.0),
            vec2(0.16, 1.0),
            0.0,
            OAK,
            341 + i as u32,
        );
    }
    iron(&mut canvas, Vec2::ZERO, vec2(1.0, 0.1), 0.0);
    iron(&mut canvas, Vec2::ZERO, vec2(0.1, 1.0), 0.0);
    for corner in [
        vec2(-1.0, -1.0),
        vec2(1.0, -1.0),
        vec2(-1.0, 1.0),
        vec2(1.0, 1.0),
    ] {
        iron(
            &mut canvas,
            corner * vec2(0.385, 0.465),
            vec2(0.23, 0.07),
            0.0,
        );
        iron(
            &mut canvas,
            corner * vec2(0.465, 0.385),
            vec2(0.07, 0.23),
            0.0,
        );
        for at in [vec2(0.465, 0.465), vec2(0.31, 0.465), vec2(0.465, 0.31)] {
            rivet(&mut canvas, corner * at, 0.017);
        }
    }
    for at in [
        vec2(0.3, 0.0),
        vec2(0.0, 0.3),
        vec2(-0.3, 0.0),
        vec2(0.0, -0.3),
    ] {
        rivet(&mut canvas, at, 0.015);
    }
    // A ring to pull it by.
    let ring = canvas.shape(|p| (p.distance(vec2(0.0, -0.03)) - 0.085).abs() - 0.016);
    canvas.tint_mask(&ring.blurred(4.0), |_| (hex(0x12121e), 0.8));
    canvas.solid(&ring, &look(IRON, 0.012), |_, color| color);
    rivet(&mut canvas, vec2(0.0, 0.055), 0.026);
    canvas
}

/// Sewn of six pieces that curl, so that it can be seen turning. Radius 0.35.
pub fn ball() -> Canvas {
    let mut canvas = around(0.76, 0.76);
    let radius = 0.35;
    let disc = canvas.shape(|p| p.length() - radius);
    let piece = |p: Vec2| {
        let r = p.length() / radius;
        (p.y.atan2(p.x) / TAU + 1.0 + r * r * 0.13) * 6.0
    };
    canvas.fill(&disc, |p| {
        let r = p.length() / radius;
        let at = piece(p);
        let colors = [0xd9573f, 0xf6e3bd, 0x3f8c92, 0xf6e3bd, 0xf0a63f, 0xf6e3bd];
        let mut color = hex(colors[at as usize % 6]);
        let away = (at - at.round()).abs() * r * radius * TAU / 6.0;
        color *= 1.0 + fbm(p * 14.0, 3, 351) * 0.16;
        // The seam sinks, with stitches at its sides.
        color *= 1.0 - 0.55 * smooth(0.012, 0.002, away);
        let step = (r * 13.0).fract();
        let stitch = smooth(0.016, 0.019, away) * smooth(0.026, 0.022, away);
        color = mix(
            color,
            hex(0x5a3340),
            stitch * smooth(0.25, 0.35, step) * smooth(0.85, 0.75, step) * 0.8,
        );
        // The same light on all sides, as it turns.
        let up = (1.0 - r * r).max(0.0).sqrt();
        color *= 0.36 + 0.72 * up.powf(0.55);
        (mix(color, hex(0xfff2d8), smooth(0.8, 1.0, up) * 0.22), 1.0)
    });
    let button = canvas.shape(|p| p.length() - 0.05);
    canvas.tint_mask(&button.blurred(2.5), |_| (hex(0x2a1a2a), 0.7));
    canvas.solid(
        &button,
        &Look::new(0x8a3a30, 0xd9573f, 0xf59a6a, 0.02),
        |_, color| color,
    );
    canvas
}

/// The end of a log that rolls. Radius 0.4.
pub fn log() -> Canvas {
    let mut canvas = around(0.88, 0.88);
    let wave = |p: Vec2| {
        let to = p.normalize_or_zero();
        noise(to * 1.6, 361) * 0.014 + noise(to * 7.0, 363) * 0.008
    };
    let bark = canvas.shape(|p| p.length() - 0.402 + wave(p).abs() * 0.8);
    canvas.fill(&bark, |p| {
        let to = p.normalize_or_zero();
        let rough = noise(to * 13.0, 367) + noise(p * 30.0, 369) * 0.6;
        let color = mix(hex(0x3a2830), hex(0x8a5f48), 0.42 + rough * 0.5);
        (color * smooth(0.42, 0.36, p.length()).max(0.55), 1.0)
    });
    let core = canvas.shape(|p| p.length() - 0.345 + wave(p) * 1.4);
    canvas.tint_mask(&core.blurred(2.0), |_| (hex(0x24161c), 0.8));
    let middle = vec2(0.045, 0.03);
    canvas.fill(&core, |p| {
        let q = p - middle;
        let to = q.normalize_or_zero();
        let r = q.length() * (1.0 + noise(to * 1.3, 371) * 0.13) + noise(p * 9.0, 373) * 0.004;
        let rings = noise(vec2(r * 58.0, 0.5), 375) * 0.55 + (r * 210.0).sin() * 0.25;
        let old = smooth(0.34, 0.0, r);
        let mut color = mix(hex(0xe7bb7c), hex(0xa9673f), old * 0.75 + 0.1);
        color *= 1.0 - 0.3 * smooth(-0.05, 0.6, rings);
        color *= 1.0 + noise(p * vec2(60.0, 60.0), 377) * 0.06;
        // Cracks that open from the middle.
        let angle = to.y.atan2(to.x);
        for (at, long, wide) in [
            (0.6, 0.29, 0.011),
            (2.5, 0.2, 0.008),
            (4.4, 0.25, 0.009),
            (5.5, 0.13, 0.006),
        ] {
            let away = (angle - at + noise(vec2(r * 14.0, at), 379) * 0.13).rem_euclid(TAU);
            let away = away.min(TAU - away) * r;
            let line =
                smooth(wide * (0.25 + r * 3.0).min(1.0), 0.001, away) * smooth(long, long * 0.8, r);
            color = mix(color, hex(0x3d2226), line * 0.9);
        }
        (color * (0.8 + 0.22 * smooth(0.36, 0.1, p.length())), 1.0)
    });
    for i in 0..26 {
        // Moss on a part of the bark.
        let angle = 1.9 + i as f32 * 0.045;
        let at = Vec2::from_angle(angle) * (0.372 + 0.012 * noise(vec2(angle * 9.0, 0.0), 381));
        canvas.dab(
            Dab {
                at,
                angle: angle + FRAC_PI_2 + noise(at * 40.0, 383),
                length: 0.06,
                width: 0.028,
                color: mix(
                    hex(0x2f5a4c),
                    hex(0x86a058),
                    0.5 + 0.8 * noise(at * 30.0, 385),
                ),
                opacity: 1.0,
            },
            true,
        );
    }
    canvas
}

/// Planes cut in a rock: the height of the lowest one, its light and how close
/// the next one is.
struct Facets(Vec<(Vec3, f32)>);

impl Facets {
    fn new(seed: u64, count: usize, radius: Vec2) -> Self {
        let mut rng = Rng::new(seed);
        let plane = |i: usize| {
            let angle = (i as f32 + rng.unit() * 0.7) * TAU / (count as f32 * 0.55);
            let open = if i * 2 < count {
                rng.within(0.75..=1.15)
            } else {
                rng.within(0.15..=0.5)
            };
            let flat = Vec2::from_angle(angle) * open.sin();
            let far =
                (flat * radius).length() * rng.within(0.72..=0.9) + open.cos() * radius.x * 0.5;
            (flat.extend(open.cos()), far)
        };
        Self((0..count).map(plane).collect())
    }

    /// The light of a place, from 0 to 1, and how near an edge it is.
    fn at(&self, p: Vec2) -> (f32, f32) {
        let (mut low, mut next, mut normal) = (f32::MAX, f32::MAX, Vec3::Z);
        for &(n, far) in &self.0 {
            let height = (far - n.truncate().dot(p)) / n.z.max(0.05);
            if height < low {
                (next, low, normal) = (low, height, n);
            } else if height < next {
                next = height;
            }
        }
        let lit = normal.dot(vec3(0.58, 0.62, 0.53));
        (lit * 0.55 + 0.42, next - low)
    }
}

fn faceted(
    canvas: &mut Canvas,
    mask: &crate::paint::Mask,
    center: Vec2,
    facets: &Facets,
    colors: [Rgb; 3],
    seed: u32,
) {
    let [shade, base, light] = colors;
    canvas.fill(mask, |p| {
        let bend = vec2(noise(p * 7.0, seed), noise(p * 7.0, seed + 1)) * 0.012;
        let (mut lit, mut edge) = (0.0, 0.0);
        for i in 0..9 {
            let part = vec2((i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0) / (3.0 * DENSITY);
            let (one, near) = facets.at(p - center + bend + part);
            lit += one / 9.0;
            edge += near / 9.0;
        }
        let grain = fbm(p * 14.0, 4, seed + 2) * 0.13 + noise(p * 60.0, seed + 3) * 0.04;
        let lit = lit + grain;
        let color = if lit < 0.5 {
            mix(shade, base, lit * 2.0)
        } else {
            mix(base, light, lit * 2.0 - 1.0)
        };
        let worn = smooth(0.022, 0.0, edge) * (0.55 + noise(p * 16.0, seed + 4));
        (mix(color, light, worn.clamp(0.0, 1.0) * 0.55), 1.0)
    });
}

/// A cut rock that fills a square of 0.6.
pub fn boulder() -> Canvas {
    let mut canvas = around(0.66, 0.66);
    let corners = [
        vec2(-0.3, -0.24),
        vec2(-0.22, -0.3),
        vec2(0.21, -0.3),
        vec2(0.3, -0.21),
        vec2(0.3, 0.17),
        vec2(0.18, 0.3),
        vec2(-0.16, 0.3),
        vec2(-0.3, 0.19),
    ];
    let mask = canvas.shape(|p| polygon(p, &corners) - 0.004 + noise(p * 18.0, 391) * 0.005);
    let facets = Facets::new(43, 13, Vec2::splat(0.3));
    faceted(
        &mut canvas,
        &mask,
        Vec2::ZERO,
        &facets,
        [0x25283f, 0x5d5368, 0xd9a688].map(hex),
        393,
    );
    canvas
}

/// The board of the seesaw, 5 by 0.14.
pub fn board() -> Canvas {
    let mut canvas = around(5.06, 0.3);
    for (i, side) in [-1.0, 1.0].into_iter().enumerate() {
        plank(
            &mut canvas,
            vec2(side * 1.25, 0.0),
            vec2(2.5, 0.14),
            0.0,
            PINE,
            401 + i as u32,
        );
        iron(&mut canvas, vec2(side * 2.38, 0.0), vec2(0.09, 0.146), 0.0);
        iron(&mut canvas, vec2(side * 1.3, 0.0), vec2(0.06, 0.144), 0.0);
        rivet(&mut canvas, vec2(side * 2.38, 0.03), 0.012);
        rivet(&mut canvas, vec2(side * 2.38, -0.03), 0.012);
        rivet(&mut canvas, vec2(side * 1.3, 0.0), 0.012);
    }
    iron(&mut canvas, Vec2::ZERO, vec2(0.42, 0.146), 0.0);
    let hub = canvas.shape(|p| p.length() - 0.115);
    canvas.tint_mask(&hub.blurred(4.0), |_| (hex(0x12121e), 0.8));
    canvas.solid(&hub, &look(IRON, 0.04), |p, color| {
        color * (1.0 + noise(p * 30.0, 409) * 0.1)
    });
    rivet(&mut canvas, Vec2::ZERO, 0.045);
    canvas
}

/// The legs of the seesaw: the ground is at -0.8 and the axle at the center.
pub fn trestle() -> Canvas {
    let mut canvas = Canvas::new(vec2(-0.75, -0.95), vec2(0.75, 0.25), DENSITY);
    for (i, side) in [-1.0, 1.0].into_iter().enumerate() {
        plank(
            &mut canvas,
            vec2(side * 0.24, -0.42),
            vec2(0.15, 1.02),
            side * 27.0,
            OAK,
            411 + i as u32,
        );
    }
    plank(
        &mut canvas,
        vec2(0.0, -0.5),
        vec2(0.68, 0.11),
        0.0,
        OAK,
        417,
    );
    let hub = canvas.shape(|p| p.length() - 0.16);
    canvas.tint_mask(&hub.blurred(4.0), |_| (hex(0x12121e), 0.8));
    canvas.solid(&hub, &look(OAK, 0.05), |_, color| color);
    for side in [-1.0, 1.0] {
        rivet(&mut canvas, vec2(side * 0.26, -0.5), 0.017);
    }
    canvas.tint(|p| (hex(0x14202e), smooth(-0.45, -0.85, p.y) * 0.7));
    canvas
}

/// A post with a lamp that hangs, put out or lit. The ground is at -1.2, and
/// the light at (0.4, 0.42).
pub fn lantern(frame: usize, _: usize) -> Canvas {
    let mut canvas = Canvas::new(vec2(-0.7, -1.35), vec2(0.7, 1.25), DENSITY);
    let mut rng = Rng::new(421);
    let bark = look((0x2b2431, 0x6b4a40, 0xc98f5e), 0.045).rim(0xffc98a, 0.01);
    let post = curve(
        &[
            vec2(-0.02, -1.33),
            vec2(0.03, -0.6),
            vec2(-0.05, 0.2),
            vec2(0.01, 0.95),
        ],
        10,
    );
    let arm = curve(
        &[
            vec2(-0.03, 0.62),
            vec2(0.1, 0.9),
            vec2(0.4, 0.98),
            vec2(0.56, 0.9),
        ],
        8,
    );
    let brace = curve(&[vec2(-0.02, 0.35), vec2(0.12, 0.62), vec2(0.27, 0.93)], 6);
    wood(&mut canvas, &brace, 0.022, 0.016, &bark, &mut rng);
    wood(&mut canvas, &arm, 0.04, 0.022, &bark, &mut rng);
    wood(&mut canvas, &post, 0.075, 0.05, &bark, &mut rng);
    for i in 0..5 {
        // Rope around the joint.
        let y = 0.56 + i as f32 * 0.032;
        let turn = [vec2(-0.075, y - 0.012), vec2(0.0, y), vec2(0.06, y + 0.022)];
        let rope = canvas.shape(|p| stroke(p, &turn, 0.017, 0.017));
        canvas.tint_mask(&rope.blurred(1.5), |_| (hex(0x24161c), 0.6));
        canvas.solid(
            &rope,
            &Look::new(0x7a5a48, 0xc9a26c, 0xf6dca2, 0.012),
            |p, color| color * (0.88 + 0.2 * smooth(-0.2, 0.2, ((p.x + p.y) * 190.0).sin())),
        );
    }
    for (side, x) in [(-1.0, -0.16), (1.0, 0.14), (0.6, 0.04), (-0.6, -0.06)] {
        // Stones that hold the post.
        let at = vec2(x, -1.2 + 0.03 * side);
        let mask = canvas.shape(|p| oval(p, at, vec2(0.12, 0.085)) + noise(p * 9.0, 423) * 0.02);
        canvas.tint_mask(&mask.blurred(3.0), |_| (hex(0x12162a), 0.6));
        canvas.solid(
            &mask,
            &Look::new(0x2c2f48, 0x6a6072, 0xd0a68a, 0.05),
            |p, color| color * (1.0 + fbm(p * 12.0, 3, 425) * 0.4),
        );
    }
    let lit = frame == 1;
    let at = vec2(0.4, 0.42);
    let chain = canvas.shape(|p| {
        let links = ((p.y * 70.0).sin() * 0.5 + 0.5) * 0.007;
        block(p, vec2(at.x, 0.83), vec2(0.016, 0.26), 0.004) - links * 0.7
    });
    canvas.fill(&chain, |p| {
        (
            mix(hex(0x20263a), hex(0xb08a68), smooth(0.39, 0.41, p.x)),
            1.0,
        )
    });
    lamp(&mut canvas, at, 1.0, lit);
    canvas
}

/// A lamp of iron and glass around a flame. Its glass is 0.2 by 0.26 times the
/// size.
pub fn lamp(canvas: &mut Canvas, at: Vec2, size: f32, lit: bool) {
    let to = |x: f32, y: f32| at + vec2(x, y) * size;
    if lit {
        let reach = Vec2::splat(0.36 * size);
        let halo = canvas.shape_in(at - reach, at + reach, |_| -1.0);
        canvas.fill(&halo, |p| {
            let d = p.distance(at) / (0.34 * size);
            (hex(0xffc262), (1.0 - d).max(0.0).powi(2) * 0.6)
        });
    }
    let reach = Vec2::splat(0.32 * size);
    let glass = [
        to(-0.075, -0.13),
        to(0.075, -0.13),
        to(0.112, 0.06),
        to(0.085, 0.13),
        to(-0.085, 0.13),
        to(-0.112, 0.06),
    ];
    let mask = canvas.shape_in(at - reach, at + reach, |p| polygon(p, &glass));
    canvas.fill(&mask, |p| {
        let q = (p - at) / size;
        if lit {
            let flame = (q * vec2(1.25, 0.85) + vec2(0.0, 0.02)).length();
            let color = mix(hex(0xfffbe6), hex(0xffc24e), smooth(0.02, 0.09, flame));
            (mix(color, hex(0xf08a35), smooth(0.08, 0.17, flame)), 1.0)
        } else {
            let shine = smooth(0.02, 0.0, (q.x + q.y * 0.35 - 0.035).abs()) * 0.45;
            let color = mix(hex(0x26304a), hex(0x5a5f78), smooth(-0.13, 0.13, q.y));
            (mix(color, hex(0xf6c9a0), shine), 1.0)
        }
    });
    let candle = canvas.shape_in(at - reach, at + reach, |p| {
        block(p, to(0.0, -0.09), vec2(0.045, 0.08) * size, 0.008 * size)
    });
    canvas.fill(&candle, |_| {
        (hex(if lit { 0xffe9ba } else { 0x9a8a88 }), 1.0)
    });
    if lit {
        let flame = [
            to(0.0, 0.07),
            to(0.026, -0.01),
            to(0.0, -0.05),
            to(-0.026, -0.01),
        ];
        let flame = closed(&flame, 5);
        let flame = canvas.shape_in(at - reach, at + reach, |p| polygon(p, &flame));
        canvas.fill(&flame, |_| (hex(0xffffff), 1.0));
    }
    let frame = canvas.shape_in(at - reach, at + reach, |p| {
        let q = (p - at) / size;
        let mirrored = vec2(q.x.abs(), q.y);
        let bars = stroke(
            mirrored,
            &[vec2(0.078, -0.14), vec2(0.114, 0.06), vec2(0.086, 0.14)],
            0.011,
            0.011,
        );
        let foot = block(q, vec2(0.0, -0.15), vec2(0.2, 0.035), 0.01);
        let lid = polygon(
            q,
            &[
                vec2(-0.135, 0.125),
                vec2(0.135, 0.125),
                vec2(0.045, 0.205),
                vec2(-0.045, 0.205),
            ],
        ) - 0.006;
        let ring = (q.distance(vec2(0.0, 0.232)) - 0.03).abs() - 0.009;
        bars.min(foot).min(lid).min(ring) * size
    });
    let metal = look((0x191d2c, 0x4a4450, 0xc09672), 0.022 * size).rim(0xffd9a0, 0.008 * size);
    canvas.solid(&frame, &metal, |p, color| {
        let q = (p - at) / size;
        // The flame lights the inside of the frame.
        let warm = if lit {
            smooth(0.2, 0.07, q.length())
        } else {
            0.0
        };
        mix(color, hex(0xffa848), warm * 0.55)
    });
}

/// A plate that sinks under a weight: up, then down. The ground is at 0.
pub fn plate(frame: usize, _: usize) -> Canvas {
    let mut canvas = Canvas::new(vec2(-0.85, -0.25), vec2(0.85, 0.15), DENSITY);
    let high = if frame == 0 { 0.085 } else { 0.025 };
    let frame_of = canvas
        .shape(|p| block(p, vec2(0.0, -0.1), vec2(1.6, 0.2), 0.03) + noise(p * 9.0, 431) * 0.01);
    canvas.solid(
        &frame_of,
        &Look::new(0x2b2d45, 0x625a6c, 0xc9a088, 0.035),
        |p, color| {
            let joint = smooth(0.012, 0.004, ((p.x + 0.8).rem_euclid(0.32) - 0.16).abs());
            color * (1.0 + fbm(p * 9.0, 3, 433) * 0.4) * (1.0 - joint * 0.5)
        },
    );
    let slot = canvas.shape(|p| block(p, vec2(0.0, -0.045), vec2(1.32, 0.12), 0.01));
    canvas.fill(&slot, |_| (hex(0x0f1220), 1.0));
    let plate = canvas.shape(|p| block(p, vec2(0.0, high - 0.055), vec2(1.24, 0.11), 0.018));
    let bronze = Look::new(0x4a2f2c, 0xa86f3e, 0xf0c070, 0.022).rim(0xffe6a8, 0.007);
    canvas.solid(&plate, &bronze, |p, color| {
        let green = smooth(0.0, 0.5, fbm(p * 6.0, 3, 437));
        // Notches along the edge.
        let notch = smooth(0.006, 0.002, ((p.x + 0.62).rem_euclid(0.124) - 0.062).abs());
        let notch = notch * smooth(high - 0.03, high - 0.04, p.y);
        mix(color, hex(0x4f8478), green * 0.5) * (1.0 - notch * 0.5)
    });
    let rest = canvas.shape(|p| block(p, vec2(0.0, -0.145), vec2(1.4, 0.13), 0.012));
    canvas.solid(
        &rest,
        &Look::new(0x2b2d45, 0x5c5568, 0xb08d80, 0.03),
        |p, color| color * (1.0 + fbm(p * 11.0, 3, 439) * 0.4),
    );
    canvas.tint(|p| (hex(0x18202f), smooth(-0.06, -0.22, p.y) * 0.85));
    canvas
}

/// The gate, 0.5 by 3.0.
pub fn gate() -> Canvas {
    let mut canvas = around(0.56, 3.06);
    let back = canvas.shape(|p| block(p, Vec2::ZERO, vec2(0.46, 2.96), 0.02));
    canvas.fill(&back, |_| (hex(0x150f1a), 1.0));
    for i in 0..3 {
        let x = (i as f32 - 1.0) * 0.165;
        plank(
            &mut canvas,
            vec2(x, 0.0),
            vec2(0.158, 2.96),
            0.0,
            OAK,
            443 + i,
        );
    }
    for y in [-1.38, -0.7, 0.0, 0.7, 1.38] {
        iron(&mut canvas, vec2(0.0, y), vec2(0.5, 0.13), 0.0);
        for x in [-0.18, 0.0, 0.18] {
            rivet(&mut canvas, vec2(x, y), 0.018);
        }
    }
    canvas
}

/// One stone of a wall.
fn ashlar(canvas: &mut Canvas, center: Vec2, size: Vec2, degrees: f32, rng: &mut Rng) {
    let seed = (rng.unit() * 9000.0) as u32;
    let reach = Vec2::splat(size.length() * 0.5 + 0.03);
    let mask = canvas.shape_in(center - reach, center + reach, |p| {
        block(turned(p, center, -degrees), center, size, 0.035) + noise(p * 8.0, seed) * 0.012
    });
    let tone = rng.within(0.82..=1.18);
    let look = Look::new(0x2d2f49, 0x6d6272, 0xcfa58c, 0.045).rim(0xffcf96, 0.008);
    canvas.solid(&mask, &look, |p, color| {
        let pits = smooth(0.35, 0.6, noise(p * 17.0, seed + 1)) * 0.25;
        color * tone * (1.0 + fbm(p * 7.0, 4, seed + 2) * 0.42 - pits)
    });
}

/// Moss that hangs from the top of something, thinner at its ends.
pub fn moss(canvas: &mut Canvas, rng: &mut Rng, from: Vec2, to: Vec2, hang: f32) {
    let count = (from.distance(to) * 460.0) as usize;
    for i in 0..count {
        let t = rng.unit();
        let root = from.lerp(to, t);
        let full = (t * (1.0 - t) * 4.0).powf(0.4);
        let wave = noise(vec2(root.x * 5.0, from.y * 5.0), 449).abs();
        let long = hang * (0.2 + 1.3 * wave) * full;
        // From the bottom up, so that the light is on top.
        let down = (1.0 - i as f32 / count as f32 + rng.within(-0.2..=0.2)).clamp(0.0, 1.0);
        let swell = 0.03 * full * noise(vec2(root.x * 9.0, 1.0), 451);
        let tone = mix(
            hex(0xa9b45e),
            hex(0x1f474a),
            down * 0.95 + rng.within(-0.2..=0.25),
        );
        let length = rng.within(0.04..=0.085) * (0.5 + 0.5 * full);
        canvas.dab(
            Dab {
                at: root + vec2(0.0, swell - down * long),
                angle: rng.within(-2.6..=-0.5),
                length,
                width: length * 0.4,
                color: tone,
                opacity: 1.0,
            },
            false,
        );
    }
}

/// The stones around the gate: the ground is at -2.0, and the gate covers the
/// dark slot in the middle.
pub fn gatehouse() -> Canvas {
    let mut canvas = Canvas::new(vec2(-1.1, -2.2), vec2(1.1, 2.2), DENSITY);
    let mut rng = Rng::new(451);
    let back = canvas.shape(|p| block(p, vec2(0.0, -0.45), vec2(1.3, 3.4), 0.02));
    canvas.fill(&back, |p| {
        (
            mix(hex(0x0d1020), hex(0x1d2036), smooth(-2.0, 1.2, p.y)),
            1.0,
        )
    });
    let slot = canvas.shape(|p| block(p, vec2(0.0, -0.5), vec2(0.54, 3.2), 0.0));
    canvas.fill(&slot, |p| {
        let groove = smooth(0.27, 0.2, p.x.abs());
        (
            mix(
                hex(0x090b16),
                hex(0x1a1c30),
                groove * smooth(-2.0, 1.0, p.y),
            ),
            1.0,
        )
    });
    for side in [-1.0, 1.0] {
        let mut y = -2.02;
        while y < 1.0 {
            let high = rng.within(0.26..=0.42).min(1.08 - y).max(0.12);
            let wide = rng.within(0.4..=0.48);
            let at = vec2(side * (0.27 + wide * 0.5), y + high * 0.5);
            ashlar(
                &mut canvas,
                at,
                vec2(wide - 0.012, high - 0.014),
                rng.within(-1.2..=1.2),
                &mut rng,
            );
            y += high;
        }
    }
    for (x, wide) in [(-0.62, 0.56), (0.0, 0.64), (0.62, 0.56)] {
        ashlar(&mut canvas, vec2(x, 1.28), vec2(wide, 0.42), 0.0, &mut rng);
    }
    ashlar(
        &mut canvas,
        vec2(-0.33, 1.63),
        vec2(0.72, 0.26),
        0.6,
        &mut rng,
    );
    ashlar(
        &mut canvas,
        vec2(0.4, 1.62),
        vec2(0.66, 0.24),
        -0.8,
        &mut rng,
    );
    moss(
        &mut canvas,
        &mut rng,
        vec2(-0.72, 1.76),
        vec2(0.74, 1.74),
        0.2,
    );
    moss(
        &mut canvas,
        &mut rng,
        vec2(-0.92, 1.49),
        vec2(-0.7, 1.49),
        0.32,
    );
    moss(
        &mut canvas,
        &mut rng,
        vec2(0.76, 1.49),
        vec2(0.92, 1.49),
        0.26,
    );
    let eye = vec2(0.0, 1.27);
    rune(&mut canvas, eye, 0.1, hex(0x2a2740), 0.85);
    canvas.tint(|p| (hex(0x151f30), smooth(-1.2, -2.1, p.y) * 0.75));
    canvas
}

/// A small sign cut in the stone: a ring and a drop.
fn rune(canvas: &mut Canvas, at: Vec2, size: f32, color: Rgb, opacity: f32) {
    let reach = Vec2::splat(size * 1.5);
    let mask = canvas.shape_in(at - reach, at + reach, |p| {
        let q = (p - at) / size;
        let ring = (q.length() - 0.85).abs() - 0.13;
        let drop = polygon(
            q,
            &[
                vec2(0.0, 0.52),
                vec2(0.3, -0.12),
                vec2(0.0, -0.45),
                vec2(-0.3, -0.12),
            ],
        );
        ring.min(drop) * size
    });
    canvas.fill(&mask, |_| (color, opacity));
}

/// The light of the sign over the gate, to be added when it opens.
pub fn rune_light() -> Canvas {
    let mut canvas = around(0.8, 0.8);
    canvas.wash(|p| {
        let d = p.length() / 0.4;
        (hex(0x6fe0d0), (1.0 - d).max(0.0).powi(2) * 0.55)
    });
    rune(&mut canvas, Vec2::ZERO, 0.1, hex(0xd8fff0), 1.0);
    canvas
}

const RING: Vec2 = vec2(0.0, -0.1);
/// Of the light of an awake ring: out to where the stones are sure to be, past
/// their outer corners at the joints, so that no crack shows between them.
const LIT: f32 = 1.3;

/// The ring of stones at the end, asleep and awake. The ground is at -1.9.
pub fn portal(frame: usize, _: usize) -> Canvas {
    let mut canvas = Canvas::new(vec2(-2.0, -2.1), vec2(2.0, 2.0), DENSITY);
    let mut rng = Rng::new(461);
    let awake = frame == 1;
    let behind = canvas.shape(|p| (p.distance(RING) - 1.41).abs() - 0.19);
    canvas.fill(&behind, |_| (hex(0x1a1a30), 1.0));
    // Asleep, the dark inside is behind the stones; awake, the light covers
    // their inner faces.
    let radius = if awake { LIT } else { 1.24 };
    let inside = canvas.shape(|p| p.distance(RING) - radius);
    let inner_light = |p: Vec2| {
        let d = p.distance(RING) / radius;
        let (inner, outer) = if awake {
            (0xbff5e4, 0x2f8f94)
        } else {
            (0x2c2a4c, 0x12142a)
        };
        let swirl = fbm(p * 1.6 + 2.0, 4, 463) * 0.35;
        (
            mix(hex(inner), hex(outer), d * d + swirl),
            if awake { 1.0 } else { 0.8 },
        )
    };
    if !awake {
        canvas.fill(&inside, inner_light);
    }
    let count = 15;
    for i in 0..count {
        let angle = FRAC_PI_2 + (i as f32 + 0.5) * TAU / count as f32;
        let out = rng.within(1.4..=1.46);
        let at = RING + Vec2::from_angle(angle) * out;
        let size = vec2(0.585 * out / 1.43, rng.within(0.38..=0.5));
        ashlar(&mut canvas, at, size, angle.to_degrees() - 90.0, &mut rng);
        if i % 2 == 0 {
            if awake {
                let reach = Vec2::splat(0.3);
                let halo = canvas.shape_in(at - reach, at + reach, |_| -1.0);
                canvas.fill(&halo, |p| {
                    let d = p.distance(at) / 0.28;
                    (hex(0x62d8c8), (1.0 - d).max(0.0).powi(2) * 0.7)
                });
            }
            let (color, strength) = if awake {
                (0xe6fff4, 1.0)
            } else {
                (0x2a2740, 0.8)
            };
            rune(&mut canvas, at, 0.095, hex(color), strength);
        }
    }
    if awake {
        // The stones take the light of the inside.
        canvas.tint(|p| {
            let away = p.distance(RING) - LIT;
            (
                hex(0x8ff0dc),
                if away > 0.0 {
                    (-away * 9.0).exp() * 0.65
                } else {
                    0.0
                },
            )
        });
        canvas.fill(&inside, inner_light);
    }
    // The steps hide the bottom of the ring.
    for (y, wide, high) in [(-1.82, 3.3, 0.3), (-1.6, 2.5, 0.22)] {
        let mut x = -wide * 0.5;
        while x < wide * 0.5 - 0.1 {
            let long = rng.within(0.4..=0.75).min(wide * 0.5 - x);
            ashlar(
                &mut canvas,
                vec2(x + long * 0.5, y),
                vec2(long - 0.012, high),
                0.0,
                &mut rng,
            );
            x += long;
        }
    }
    let bark = look((0x231f30, 0x5b4038, 0xb07c52), 0.05).rim(0xffc98a, 0.01);
    for (line, thick) in [
        (
            vec![
                vec2(-1.85, -2.0),
                vec2(-1.62, -0.9),
                vec2(-1.7, 0.1),
                vec2(-1.32, 0.95),
                vec2(-0.7, 1.45),
            ],
            0.11,
        ),
        (
            vec![
                vec2(-1.5, -2.0),
                vec2(-1.35, -1.2),
                vec2(-1.62, -0.35),
                vec2(-1.3, 0.35),
            ],
            0.07,
        ),
        (
            vec![
                vec2(1.8, -2.0),
                vec2(1.55, -1.2),
                vec2(1.68, -0.4),
                vec2(1.42, 0.3),
            ],
            0.09,
        ),
    ] {
        wood(&mut canvas, &curve(&line, 8), thick, 0.015, &bark, &mut rng);
    }
    moss(
        &mut canvas,
        &mut rng,
        vec2(-0.5, 1.52),
        vec2(0.55, 1.5),
        0.24,
    );
    moss(
        &mut canvas,
        &mut rng,
        vec2(-1.62, -1.68),
        vec2(-1.2, -1.68),
        0.12,
    );
    moss(
        &mut canvas,
        &mut rng,
        vec2(1.2, -1.68),
        vec2(1.62, -1.68),
        0.12,
    );
    canvas.tint(|p| (hex(0x151f30), smooth(-1.65, -2.05, p.y) * 0.7));
    canvas
}

/// Light that turns inside of the ring, to be added to it.
pub fn swirl(frame: usize, frames: usize) -> Canvas {
    let mut canvas = Canvas::new(Vec2::splat(-1.25), Vec2::splat(1.25), 90.0);
    let turn = frame as f32 / frames as f32;
    canvas.wash(|p| {
        let r = p.length() / 1.25;
        let angle = p.y.atan2(p.x) / TAU;
        // Three arms: after a third of a turn it is the same picture.
        let arm = |arms: f32, twist: f32, turn: f32| {
            ((angle * arms + r * twist - turn) * TAU).sin() * 0.5 + 0.5
        };
        let light = arm(3.0, 1.9, turn).powi(3) * 0.8 + arm(5.0, -1.1, -turn).powi(4) * 0.35;
        let color = mix(hex(0xf4fff2), hex(0x58d6d0), r * 1.1);
        let inner = (-r * r * 9.0).exp() * 0.8;
        (
            color,
            (light * r.sqrt() * 0.8 + inner) * smooth(1.0, 0.82, r),
        )
    });
    canvas
}

/// Three mushrooms, 0.7 by 0.6.
pub fn mushrooms() -> Canvas {
    let mut canvas = Canvas::new(vec2(-0.38, -0.12), vec2(0.38, 0.5), DENSITY);
    for (x, tall, wide) in [(0.17, 0.17, 0.09), (-0.2, 0.14, 0.075), (-0.02, 0.3, 0.155)] {
        let top = vec2(x + tall * 0.08, tall);
        let stem = [vec2(x, -0.08), vec2(x - 0.012, tall * 0.5), top];
        let mask = canvas.shape(|p| stroke(p, &curve(&stem, 4), wide * 0.27, wide * 0.17));
        canvas.solid(
            &mask,
            &Look::new(0x7a6078, 0xd9bfa6, 0xfff0d2, 0.02),
            |_, color| color,
        );
        let cap = [
            top + vec2(-wide, -0.012),
            top + vec2(-wide * 0.72, wide * 0.5),
            top + vec2(0.0, wide * 0.8),
            top + vec2(wide * 0.72, wide * 0.5),
            top + vec2(wide, -0.012),
            top + vec2(0.0, -wide * 0.18),
        ];
        let cap = closed(&cap, 6);
        let mask = canvas.shape(|p| polygon(p, &cap));
        let look = Look::new(0x702f45, 0xc9503f, 0xf79a5c, wide * 0.4).rim(0xffe0a0, 0.008);
        canvas.solid(&mask, &look, |p, color| {
            let q = (p - top) / wide;
            let spots = [
                (0.0, 0.5, 0.16),
                (-0.5, 0.25, 0.13),
                (0.48, 0.28, 0.13),
                (-0.2, 0.12, 0.09),
                (0.22, 0.1, 0.08),
            ];
            let spot = spots.iter().fold(0.0_f32, |most, &(x, y, r)| {
                most.max(smooth(r, r * 0.65, q.distance(vec2(x, y))))
            });
            mix(color, hex(0xffecd0), spot * 0.85) * smooth(-0.35, 0.2, q.y).max(0.55)
        });
    }
    canvas.tint(|p| (hex(0x16323a), smooth(0.05, -0.08, p.y) * 0.85));
    canvas
}

/// What is left of an old tree, 1.4 by 0.9, with its ground at 0.
pub fn stump() -> Canvas {
    let mut canvas = Canvas::new(vec2(-0.85, -0.2), vec2(0.85, 0.75), DENSITY);
    let mut rng = Rng::new(471);
    let bark = look((0x231f30, 0x5b4038, 0xb07c52), 0.09).rim(0xffc98a, 0.012);
    for (side, reach) in [(-1.0, 0.75), (1.0, 0.72), (-0.7, 0.45), (0.6, 0.42)] {
        let root = [
            vec2(side * 0.2, 0.3),
            vec2(side * 0.33, 0.06),
            vec2(side * reach, -0.12),
        ];
        wood(&mut canvas, &curve(&root, 5), 0.13, 0.04, &bark, &mut rng);
    }
    wood(
        &mut canvas,
        &[vec2(0.0, -0.1), vec2(0.0, 0.3), vec2(0.01, 0.42)],
        0.36,
        0.33,
        &bark,
        &mut rng,
    );
    // The cut hides the round end of the wood.
    canvas.fade(|p| {
        let top = 0.52 + 0.05 * noise(vec2(p.x * 7.0, 0.0), 473);
        (0.5 - (p.y - top) * DENSITY).clamp(0.0, 1.0)
    });
    let cut = canvas.shape(|p| oval(p, vec2(0.005, 0.5), vec2(0.335, 0.085)));
    canvas.fill(&cut, |p| {
        let q = (p - vec2(0.03, 0.5)) / vec2(0.335, 0.085);
        let r = q.length() * (1.0 + noise(q * 1.4, 477) * 0.1);
        let rings = noise(vec2(r * 15.0, 0.3), 479);
        let color = mix(
            hex(0xe9b878),
            hex(0xa9683f),
            smooth(1.0, 0.2, r) * 0.6 + 0.1,
        );
        (color * (1.0 - 0.3 * smooth(0.0, 0.5, rings)), 1.0)
    });
    moss(
        &mut canvas,
        &mut rng,
        vec2(-0.33, 0.47),
        vec2(-0.08, 0.43),
        0.16,
    );
    canvas.tint(|p| (hex(0x14262f), smooth(0.12, -0.15, p.y) * 0.85));
    canvas
}

/// Loose rocks, 1.2 by 0.7, with their ground at 0.
pub fn rocks() -> Canvas {
    let mut canvas = Canvas::new(vec2(-0.7, -0.18), vec2(0.7, 0.65), DENSITY);
    for (i, (x, wide, high)) in [(-0.3, 0.24, 0.2), (0.38, 0.2, 0.15), (0.08, 0.31, 0.33)]
        .into_iter()
        .enumerate()
    {
        let center = vec2(x, high * 0.45);
        let seed = 481 + i as u32 * 7;
        let radii = vec2(wide, high * 0.72);
        let mask = canvas.shape(|p| {
            let q = (p - center) / radii;
            let corner = noise(q.normalize_or_zero() * 1.6, seed) * 0.16;
            (q.length() - 1.0 + corner) * radii.min_element()
        });
        canvas.tint_mask(&mask.blurred(4.0), |_| (hex(0x12162a), 0.6));
        faceted(
            &mut canvas,
            &mask,
            center,
            &Facets::new(seed as u64, 12, radii),
            [0x272b45, 0x5a5168, 0xbd8f7c].map(hex),
            seed,
        );
    }
    canvas.tint(|p| (hex(0x16283a), smooth(0.14, -0.12, p.y) * 0.85));
    canvas
}
