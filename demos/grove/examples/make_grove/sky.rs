//! What is far away: the sky, the mountains and the haze between things.

use quilha_engine::glam::{Vec2, vec2};

use crate::paint::{Canvas, Rgb, Rng, fbm, hex, mix, noise, ramp, smooth};

/// From the center of the view.
const SUN_AT: Vec2 = vec2(4.3, 0.75);

fn air(y: f32) -> Rgb {
    ramp(
        &[
            (-2.2, hex(0xf7c28a)),
            (-0.6, hex(0xffd89a)),
            (0.5, hex(0xfcc389)),
            (1.5, hex(0xf09f82)),
            (2.6, hex(0xc77f8d)),
            (3.7, hex(0x7f6a95)),
            (4.9, hex(0x46518a)),
        ],
        y,
    )
}

/// A middle, as X and Y, and a radius.
type Ball = (f32, f32, f32);

/// How deep inside of a heap of clouds a place is; negative is outside.
fn heap(p: Vec2, balls: &[Ball], base: f32, seed: u32) -> f32 {
    let drift = vec2(fbm(p * 1.1, 3, seed + 7), fbm(p * 1.1, 3, seed + 9)) * 0.28;
    let q = p + drift;
    let body = balls.iter().fold(-9.0_f32, |deep, &(x, y, r)| {
        deep.max(1.0 - vec2((q.x - x) * 0.85, q.y - y).length() / r)
    });
    let curls = 0.5 - fbm(p * vec2(2.0, 2.5), 4, seed).abs() * 1.7;
    let floor = smooth(base - 0.25, base + 0.35, p.y + noise(p * 1.7, seed) * 0.12);
    body + curls * 0.42 - 0.12 - (1.0 - floor) * 0.9
}

pub fn sky() -> Canvas {
    let mut sky = Canvas::new(vec2(-11.2, -4.9), vec2(11.2, 4.9), 90.0);
    let mut rng = Rng::new(11);
    sky.wash(|p| (air(p.y - (p.x - SUN_AT.x).abs() * 0.045), 1.0));
    // The haze around the sun reaches far along the horizon.
    sky.wash(|p| {
        let q = (p - SUN_AT) * vec2(0.55, 1.0);
        let d = q.length();
        (
            hex(0xffd890),
            0.62 * (-d * 0.62).exp() + 0.25 * (-d * d * 0.5).exp(),
        )
    });
    for _ in 0..70 {
        let at = vec2(
            rng.within(-11.0..=11.0),
            4.8 - rng.unit() * rng.unit() * 2.4,
        );
        let (size, bright) = (rng.within(0.012..=0.022), rng.within(0.25..=0.9));
        let strength = bright * smooth(2.4, 4.6, at.y) * smooth(0.5, 5.0, (at.x - SUN_AT.x).abs());
        let star = sky.shape_in(at - 0.1, at + 0.1, |p| p.distance(at) - size * 0.5);
        sky.fill(&star.blurred(1.0), |_| (hex(0xfff2dc), strength * 1.6));
    }
    // Thin and high clouds, combed by the wind.
    sky.wash(|p| {
        let q = vec2(p.x * 0.2 + p.y * 0.12, p.y * 1.25 - p.x * 0.07);
        let bend = vec2(noise(q * 1.3, 41), noise(q * 1.3, 43)) * 0.45;
        let thick = fbm((q + bend) * vec2(1.0, 2.1), 5, 47);
        let near = 1.0 / (1.0 + (p - SUN_AT).length() * 0.35);
        let color = mix(hex(0xc98aa0), hex(0xffd6a6), near * 1.5);
        let place = smooth(1.3, 2.6, p.y) * smooth(5.4, 3.4, p.y);
        (color, smooth(0.0, 0.55, thick) * 0.55 * place)
    });
    let heaps: [(&[Ball], f32, f32, u32); 6] = [
        (
            &[
                (-1.2, 1.35, 0.5),
                (-0.4, 1.5, 0.62),
                (0.5, 1.35, 0.45),
                (1.2, 1.25, 0.3),
            ],
            1.05,
            0.55,
            61,
        ),
        (
            &[
                (7.2, 1.7, 0.6),
                (8.2, 2.0, 0.85),
                (9.3, 1.9, 0.8),
                (10.4, 1.7, 0.7),
                (6.4, 1.5, 0.35),
            ],
            1.35,
            0.7,
            67,
        ),
        (
            &[
                (-9.9, 1.9, 1.1),
                (-8.5, 2.35, 1.25),
                (-7.1, 1.95, 1.0),
                (-6.0, 1.6, 0.7),
                (-5.1, 1.4, 0.4),
                (-11.0, 1.7, 0.9),
            ],
            1.15,
            0.92,
            71,
        ),
        (
            &[(-3.4, 0.55, 0.35), (-2.7, 0.62, 0.42), (-1.9, 0.5, 0.3)],
            0.35,
            0.6,
            73,
        ),
        (
            &[
                (6.1, 0.35, 0.3),
                (6.8, 0.45, 0.42),
                (7.7, 0.35, 0.35),
                (8.5, 0.3, 0.25),
            ],
            0.15,
            0.55,
            79,
        ),
        (
            &[
                (1.7, 2.75, 0.32),
                (2.4, 2.85, 0.45),
                (3.3, 2.75, 0.38),
                (4.1, 2.7, 0.22),
            ],
            2.55,
            0.6,
            83,
        ),
    ];
    for (balls, base, strength, seed) in heaps {
        sky.wash(|p| {
            let deep = heap(p, balls, base, seed);
            let opacity = smooth(0.0, 0.2, deep) * strength;
            if opacity <= 0.0 {
                return (hex(0), 0.0);
            }
            let to_sun = (SUN_AT - p).normalize_or_zero();
            let lit = deep - heap(p + (to_sun + vec2(0.0, 0.35)) * 0.2, balls, base, seed);
            let near = 1.0 / (1.0 + (p - SUN_AT).length() * 0.16);
            let shade = mix(hex(0x8d6f98), hex(0xd98f86), near * 1.1);
            let glow = mix(hex(0xf6ae96), hex(0xffe4b0), near * 1.35);
            let t = 0.42 + lit * 1.5 + (p.y - base) * 0.14 - deep * 0.18;
            (mix(shade, glow, smooth(0.05, 0.95, t)), opacity)
        });
    }
    // The sun itself, over what is near it.
    sky.wash(|p| {
        let d = p.distance(SUN_AT);
        (hex(0xffe9b4), 0.75 * (-d * 1.7).exp())
    });
    let disc = sky.shape(|p| p.distance(SUN_AT) - 0.46);
    sky.fill(&disc.blurred(1.2), |p| {
        let edge = p.distance(SUN_AT) / 0.46;
        (mix(hex(0xfffdf0), hex(0xffefb8), edge * edge), 1.0)
    });
    birds(&mut sky);
    sky
}

fn birds(sky: &mut Canvas) {
    let flock = [
        (1.0, 1.95, 0.13),
        (1.3, 2.1, 0.15),
        (1.66, 2.06, 0.12),
        (0.72, 2.12, 0.1),
        (1.95, 2.25, 0.11),
    ];
    for (i, (x, y, size)) in flock.into_iter().enumerate() {
        let at = vec2(x, y);
        let lift = [0.55, 0.25, 0.7, 0.4, 0.15][i];
        for side in [-1.0, 1.0] {
            let tip = at + vec2(side * size, size * lift);
            let color = hex(0x6d4f6e);
            sky.blade(at, tip, 0.03, color, color);
        }
    }
}

struct Peak {
    /// Of the summit.
    at: Vec2,
    /// Meters down for each one to the side, left and right.
    slopes: (f32, f32),
    seed: u32,
}

/// One mountain: its planes face the sun or not, along a crooked spine.
fn mountain(canvas: &mut Canvas, peak: &Peak, colors: [Rgb; 3], haze: (Rgb, f32, f32)) {
    let Peak { at, slopes, seed } = *peak;
    let outline = |x: f32| {
        let away = x - at.x;
        let slope = if away < 0.0 { slopes.0 } else { slopes.1 };
        // Steep at the summit and gentler below.
        let drop = away.abs() * slope;
        let rough = fbm(vec2(x * 0.9, 0.5), 5, seed) * 0.55 * smooth(0.0, 1.2, away.abs());
        at.y - drop + drop * drop * 0.055 + rough + noise(vec2(x * 7.0, 0.0), seed + 3) * 0.035
    };
    let body = canvas.shape(|p| (p.y - outline(p.x)) * 0.75);
    let [shade, light, snow] = colors;
    canvas.fill(&body, |p| {
        let down = (at.y - p.y).max(0.0);
        let spine = at.x + fbm(vec2(p.y * 0.8, seed as f32), 3, seed + 5) * (0.35 + down * 0.55);
        let side = p.x - spine;
        // Ribs run down from the spine, to each side.
        let along = vec2(
            side.abs() * 0.55 + down * 0.5,
            down * 0.95 - side.abs() * 1.1,
        );
        let ribs = fbm(vec2(along.y * 1.5, along.x * 0.5), 4, seed + 13);
        let lit = smooth(
            -0.12,
            0.12,
            side * (0.6 / (0.3 + down * 0.35)) + ribs * 0.95,
        );
        let fine = fbm(p * vec2(3.0, 2.2), 4, seed + 21) * 0.16;
        let mut color = mix(shade, light, (lit * 0.85 + fine + 0.06).clamp(0.0, 1.0));
        let line = down + ribs * 0.9 + noise(p * 5.0, seed + 33) * 0.15;
        let white = smooth(0.75, 0.45, line);
        color = mix(color, mix(mix(shade, snow, 0.45), snow, lit), white * 0.85);
        let (haze, high, low) = haze;
        (
            mix(
                color,
                haze,
                smooth(high, low, p.y + noise(p * 0.6, 5) * 0.25),
            ),
            1.0,
        )
    });
}

/// The farthest chain.
pub fn mountains_far() -> Canvas {
    let mut canvas = Canvas::new(vec2(-11.0, -0.6), vec2(16.0, 5.4), 100.0);
    let peaks = [
        (-8.6, 3.75, 0.62, 0.7, 101),
        (-4.2, 4.55, 0.8, 0.62, 103),
        (0.9, 3.7, 0.6, 0.72, 107),
        (4.2, 3.2, 0.55, 0.5, 109),
        (13.6, 4.2, 0.62, 0.7, 113),
        (9.4, 3.9, 0.7, 0.6, 127),
        (-1.6, 3.1, 0.6, 0.55, 131),
        (6.6, 2.9, 0.5, 0.55, 137),
    ];
    for (x, y, left, right, seed) in peaks {
        let peak = Peak {
            at: vec2(x, y),
            slopes: (left, right),
            seed,
        };
        let colors = [hex(0xa283a4), hex(0xf0ab90), hex(0xffe0c0)];
        mountain(&mut canvas, &peak, colors, (hex(0xfbc690), 3.2, 1.0));
    }
    canvas.fade(|p| smooth(-0.6, 0.6, p.y));
    canvas
}

/// The nearer hills, with woods on them.
pub fn hills() -> Canvas {
    let mut canvas = Canvas::new(vec2(-10.6, -1.8), vec2(19.4, 3.2), 110.0);
    let mut rng = Rng::new(17);
    let chain = [
        (0.95, 1.5, 0x93749c, 0xd98d86),
        (0.35, 1.15, 0x6f6590, 0xb87a80),
    ];
    for (row, (height, size, shade, light)) in chain.into_iter().enumerate() {
        let seed = 151 + row as u32 * 10;
        let outline =
            |x: f32| height + size * fbm(vec2(x * 0.17 + row as f32 * 7.0, 0.0), 4, seed) * 1.7;
        let body = canvas.shape(|p| p.y - outline(p.x));
        let (shade, light) = (hex(shade), hex(light));
        canvas.fill(&body, |_| (shade, 1.0));
        // The woods, from the back to the front.
        for line in 0..26 {
            let down = line as f32 * 0.085;
            let mut x = canvas.left - rng.unit() * 0.1;
            while x < 19.4 {
                let y = outline(x) - down - rng.unit() * 0.06;
                let slope = (outline(x - 0.2) - outline(x + 0.2)) * 1.1;
                let glade = fbm(vec2(x * 0.7, y * 1.3), 3, seed + 1);
                let lit = 0.3 + slope + glade * 0.8 + rng.within(-0.12..=0.12) - down * 0.1;
                let tone = mix(shade, light, lit.clamp(0.0, 1.0));
                let tone = mix(tone, hex(0xf0b08c), smooth(0.2, 2.1, down) * 0.9);
                spire(
                    &mut canvas,
                    vec2(x, y - 0.08),
                    rng.within(0.13..=0.25),
                    tone,
                    &mut rng,
                );
                x += rng.within(0.05..=0.11);
            }
        }
    }
    canvas.fade(|p| smooth(-1.8, -0.8, p.y));
    canvas
}

/// A conifer too far to have branches.
fn spire(canvas: &mut Canvas, root: Vec2, size: f32, color: Rgb, rng: &mut Rng) {
    let lean = rng.within(-0.01..=0.01);
    for part in 0..3 {
        let up = part as f32 * 0.28;
        let wide = size * (0.42 - up * 0.36);
        let base = root + vec2(0.0, size * up);
        let tip = root + vec2(lean, size * (0.62 + up * 0.68));
        canvas.blade(base, tip, wide, color, color);
    }
}

/// A long and soft bank of haze.
pub fn mist() -> Canvas {
    let mut canvas = Canvas::new(vec2(-8.0, -1.0), vec2(8.0, 1.0), 40.0);
    canvas.wash(|p| {
        let ends = smooth(8.0, 4.5, p.x.abs());
        let drift = noise(vec2(p.x * 0.4, p.y * 0.8), 171) * 0.35;
        let across = smooth(1.0, 0.05, (p.y + drift * (1.0 - p.y.abs())).abs());
        let holes = 0.75 + fbm(vec2(p.x * 0.35, p.y * 1.2), 3, 173) * 0.6;
        (
            hex(0xffffff),
            ends * across * holes * smooth(1.0, 0.8, p.y.abs()),
        )
    });
    canvas
}

/// Beams of light that come from the sun, to be added to the picture.
pub fn beams() -> Canvas {
    let mut canvas = Canvas::new(vec2(-7.0, -5.0), vec2(7.0, 5.0), 32.0);
    canvas.wash(|p| {
        let from = vec2(6.6, 6.2);
        let away = p - from;
        let angle = away.y.atan2(away.x);
        let stripes = smooth(0.0, 0.55, fbm(vec2(angle * 9.0, 0.3), 3, 181) + 0.12);
        let near = smooth(12.5, 2.0, away.length());
        let edge = smooth(7.0, 4.0, p.x.abs()) * smooth(5.0, 3.0, p.y.abs());
        (hex(0xffd9a0), stripes * near * edge)
    });
    canvas
}

/// A round light that fades, white to be colored by the scene.
pub fn glow() -> Canvas {
    let mut canvas = Canvas::new(Vec2::splat(-1.0), Vec2::splat(1.0), 128.0);
    canvas.wash(|p| {
        let d = p.length();
        let light = 0.55 * (-d * d * 9.0).exp() + 0.45 * (1.0 - d).max(0.0).powi(2);
        (hex(0xffffff), light * smooth(1.0, 0.8, d))
    });
    canvas
}

/// One pulse of a firefly.
pub fn firefly(frame: usize, frames: usize) -> Canvas {
    let mut canvas = Canvas::new(Vec2::splat(-0.2), Vec2::splat(0.2), 160.0);
    let pulse = 0.5 - 0.5 * (frame as f32 / frames as f32 * std::f32::consts::TAU).cos();
    let strength = 0.3 + 0.7 * pulse;
    canvas.wash(|p| {
        let d = p.length() / 0.2;
        let halo = 0.62 * (-d * d * 7.0).exp() + 0.14 * (1.0 - d).max(0.0);
        let core = smooth(0.15, 0.06, d);
        let color = mix(hex(0xffb52a), hex(0xfffbe0), core);
        (color, (halo + core) * strength * smooth(1.0, 0.75, d))
    });
    canvas
}
