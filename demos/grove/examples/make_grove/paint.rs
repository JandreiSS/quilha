//! A small painter: soft shapes, strokes and light over a canvas in meters.

use std::f32::consts::TAU;
use std::ops::RangeInclusive;

use quilha_engine::glam::{Vec2, Vec3, Vec4, vec2, vec3};

/// Linear RGB.
pub type Rgb = Vec3;

/// Where the light of the sun comes from.
pub const SUN: Vec2 = vec2(0.77, 0.64);

/// A color as it is written in drawing programs.
pub fn hex(color: u32) -> Rgb {
    let channel = |shift: u32| {
        let value = ((color >> shift) & 255) as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    vec3(channel(16), channel(8), channel(0))
}

fn encoded(value: f32) -> u8 {
    let value = value.clamp(0.0, 1.0);
    let value = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (value * 255.0).round() as u8
}

/// Between two colors, in steps that look even.
pub fn mix(from: Rgb, to: Rgb, t: f32) -> Rgb {
    let root = |color: Rgb| color.max(Vec3::ZERO).powf(0.5);
    let mixed = root(from).lerp(root(to), t.clamp(0.0, 1.0));
    mixed * mixed
}

/// The color at `t` of a list of colors in rising order.
pub fn ramp(stops: &[(f32, Rgb)], t: f32) -> Rgb {
    let after = stops.partition_point(|&(at, _)| at < t);
    match (after.checked_sub(1).map(|i| stops[i]), stops.get(after)) {
        (Some((a, from)), Some(&(b, to))) => mix(from, to, (t - a) / (b - a)),
        (Some((_, color)), None) | (None, Some(&(_, color))) => color,
        (None, None) => Vec3::ONE,
    }
}

pub fn smooth(from: f32, to: f32, value: f32) -> f32 {
    let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Numbers by chance, the same ones on every run.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x5851_f42d_4c95_7f2d)
    }

    /// From 0 to 1.
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn within(&mut self, range: RangeInclusive<f32>) -> f32 {
        range.start() + (range.end() - range.start()) * self.unit()
    }

    /// Evenly spread over a disc of radius 1.
    pub fn disc(&mut self) -> Vec2 {
        let (angle, radius) = (self.unit() * TAU, self.unit().sqrt());
        Vec2::from_angle(angle) * radius
    }
}

/// Waves without a pattern, from -1 to 1, about one per unit.
pub fn noise(p: Vec2, seed: u32) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let slope = |corner: Vec2| {
        let at = cell + corner;
        let mut h = (at.x as i32 as u32)
            .wrapping_mul(0x8da6_b343)
            .wrapping_add((at.y as i32 as u32).wrapping_mul(0xd816_3841))
            .wrapping_add(seed.wrapping_mul(0xcb1a_b31f));
        h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
        h ^= h >> 15;
        Vec2::from_angle(h as f32 / u32::MAX as f32 * TAU).dot(f - corner)
    };
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let low = slope(Vec2::ZERO) * (1.0 - u.x) + slope(Vec2::X) * u.x;
    let high = slope(Vec2::Y) * (1.0 - u.x) + slope(Vec2::ONE) * u.x;
    (low * (1.0 - u.y) + high * u.y) * 1.45
}

/// Noise with smaller and smaller waves on top.
pub fn fbm(p: Vec2, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut size, mut at) = (0.0, 0.5, p);
    for octave in 0..octaves {
        sum += size * noise(at, seed + octave * 101);
        at = vec2(at.x * 0.8 - at.y * 0.6, at.x * 0.6 + at.y * 0.8) * 2.03;
        size *= 0.5;
    }
    sum
}

/// A smooth line through all the points, with `steps` pieces between each two.
pub fn curve(points: &[Vec2], steps: usize) -> Vec<Vec2> {
    let at = |i: isize| points[i.clamp(0, points.len() as isize - 1) as usize];
    let mut line = Vec::new();
    for i in 0..points.len().saturating_sub(1) as isize {
        let [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            let bend =
                (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * (b - c) + d - a) * t * t * t;
            line.push(0.5 * (2.0 * b + (c - a) * t + bend));
        }
    }
    line.extend(points.last());
    line
}

/// The same, coming back to the first point.
pub fn closed(points: &[Vec2], steps: usize) -> Vec<Vec2> {
    let n = points.len();
    let around: Vec<Vec2> = (0..n + 3).map(|i| points[(i + n - 1) % n]).collect();
    let line = curve(&around, steps);
    line[steps..steps * (n + 1)].to_vec()
}

/// Distance to a round line that gets thinner from one end to the other.
pub fn stroke(p: Vec2, line: &[Vec2], from: f32, to: f32) -> f32 {
    let last = (line.len() - 1).max(1) as f32;
    let mut nearest = f32::MAX;
    for (i, pair) in line.windows(2).enumerate() {
        let along = pair[1] - pair[0];
        let t = ((p - pair[0]).dot(along) / along.length_squared().max(1e-9)).clamp(0.0, 1.0);
        let radius = from + (to - from) * (i as f32 + t) / last;
        nearest = nearest.min((p - pair[0] - along * t).length() - radius);
    }
    nearest
}

/// Distance to the edge of a polygon, negative inside.
pub fn polygon(p: Vec2, corners: &[Vec2]) -> f32 {
    let (mut nearest, mut inside) = (f32::MAX, false);
    let mut from = corners[corners.len() - 1];
    for &to in corners {
        let along = to - from;
        let t = ((p - from).dot(along) / along.length_squared().max(1e-9)).clamp(0.0, 1.0);
        nearest = nearest.min((p - from - along * t).length_squared());
        if (from.y > p.y) != (to.y > p.y) && p.x < from.x + along.x * (p.y - from.y) / along.y {
            inside = !inside;
        }
        from = to;
    }
    if inside {
        -nearest.sqrt()
    } else {
        nearest.sqrt()
    }
}

/// Distance to an upright rectangle with round corners.
pub fn block(p: Vec2, center: Vec2, size: Vec2, round: f32) -> f32 {
    let q = (p - center).abs() - size * 0.5 + round;
    q.max(Vec2::ZERO).length() + q.max_element().min(0.0) - round
}

/// About the distance to an ellipse.
pub fn oval(p: Vec2, center: Vec2, radii: Vec2) -> f32 {
    let q = p - center;
    let k = (q / radii).length();
    if k < 1e-4 {
        return -radii.min_element();
    }
    k * (k - 1.0) / (q / (radii * radii)).length()
}

/// Turned around a point by some degrees, counterclockwise.
pub fn turned(p: Vec2, around: Vec2, degrees: f32) -> Vec2 {
    around + Vec2::from_angle(degrees.to_radians()).rotate(p - around)
}

/// Part of a canvas, with how much of each pixel is covered.
#[derive(Clone)]
pub struct Mask {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
    values: Vec<f32>,
}

impl Mask {
    fn at(&self, x: isize, y: isize) -> f32 {
        let x = x.clamp(0, self.width as isize - 1) as usize;
        let y = y.clamp(0, self.height as isize - 1) as usize;
        self.values[y * self.width + x]
    }

    /// Softer by about `radius` pixels. What is out of the mask counts as empty.
    pub fn blurred(&self, radius: f32) -> Self {
        let mut blurred = self.clone();
        let reach = (radius * 0.98).round().max(1.0) as usize;
        let mut line = Vec::new();
        for _ in 0..3 {
            for row in blurred.values.chunks_exact_mut(self.width) {
                line.clear();
                line.extend_from_slice(row);
                average(&line, reach, |i, value| row[i] = value);
            }
            for x in 0..self.width {
                line.clear();
                line.extend((0..self.height).map(|y| blurred.values[y * self.width + x]));
                average(&line, reach, |i, value| {
                    blurred.values[i * self.width + x] = value
                });
            }
        }
        blurred
    }

    /// Keeps what `other`, made with the same bounds, also covers.
    pub fn within(mut self, other: &Self) -> Self {
        for (value, other) in self.values.iter_mut().zip(&other.values) {
            *value *= other;
        }
        self
    }
}

fn average(line: &[f32], reach: usize, mut put: impl FnMut(usize, f32)) {
    let get = |i: usize| line.get(i).copied().unwrap_or(0.0) as f64;
    let mut sum: f64 = (0..=reach).map(get).sum();
    for i in 0..line.len() {
        put(i, (sum / (2 * reach + 1) as f64) as f32);
        sum += get(i + reach + 1);
        if i >= reach {
            sum -= get(i - reach);
        }
    }
}

/// How the light of the sun falls on a shape.
#[derive(Clone, Copy)]
pub struct Look {
    pub shade: Rgb,
    pub base: Rgb,
    pub light: Rgb,
    /// Meters from the edge that look round.
    pub bulge: f32,
    /// The line of light at the edge that faces the sun, and its width.
    pub rim: Rgb,
    pub rim_width: f32,
}

impl Look {
    pub fn new(shade: u32, base: u32, light: u32, bulge: f32) -> Self {
        Self {
            shade: hex(shade),
            base: hex(base),
            light: hex(light),
            bulge,
            rim: hex(0xffd9a0),
            rim_width: 0.0,
        }
    }

    pub fn rim(self, color: u32, width: f32) -> Self {
        Self {
            rim: hex(color),
            rim_width: width,
            ..self
        }
    }

    /// The same colors, farther into a haze.
    pub fn faded(self, haze: Rgb, amount: f32) -> Self {
        Self {
            shade: mix(self.shade, haze, amount),
            base: mix(self.base, haze, amount),
            light: mix(self.light, haze, amount),
            rim: mix(self.rim, haze, amount * 0.6),
            ..self
        }
    }
}

/// A picture with linear colors, multiplied by their opacity.
#[derive(Clone)]
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub left: f32,
    pub top: f32,
    /// Pixels per meter.
    pub density: f32,
    /// Where the light comes from: [`SUN`], but for what the game turns.
    pub sun: Vec2,
    pub pixels: Vec<Vec4>,
}

impl Canvas {
    /// From the lower left corner to the upper right one, in meters.
    pub fn new(from: Vec2, to: Vec2, density: f32) -> Self {
        let size = ((to - from) * density).round();
        let (width, height) = (size.x as usize, size.y as usize);
        Self {
            width,
            height,
            left: from.x,
            top: to.y,
            density,
            sun: SUN,
            pixels: vec![Vec4::ZERO; width * height],
        }
    }

    pub fn empty_like(&self) -> Self {
        Self {
            pixels: vec![Vec4::ZERO; self.pixels.len()],
            ..*self
        }
    }

    fn place(&self, x: usize, y: usize) -> Vec2 {
        let offset = vec2(x as f32 + 0.5, -(y as f32 + 0.5)) / self.density;
        vec2(self.left, self.top) + offset
    }

    /// The pixels inside of some bounds, as `x0, y0, x1, y1`.
    fn window(&self, from: Vec2, to: Vec2) -> [usize; 4] {
        let clip = |value: f32, size: usize| value.clamp(0.0, size as f32) as usize;
        [
            clip(((from.x - self.left) * self.density).floor(), self.width),
            clip(((self.top - to.y) * self.density).floor(), self.height),
            clip(((to.x - self.left) * self.density).ceil(), self.width),
            clip(((self.top - from.y) * self.density).ceil(), self.height),
        ]
    }

    /// What a shape, given by the distance to its edge, covers inside of the bounds.
    pub fn shape_in(&self, from: Vec2, to: Vec2, distance: impl Fn(Vec2) -> f32 + Sync) -> Mask {
        let [x, y, right, bottom] = self.window(from, to);
        let (width, height) = (
            right.saturating_sub(x).max(1),
            bottom.saturating_sub(y).max(1),
        );
        let mut values = vec![0.0; width * height];
        rows(&mut values, width, |row, values| {
            for (column, value) in values.iter_mut().enumerate() {
                let d = distance(self.place(x + column, y + row)) * self.density;
                *value = (0.5 - d).clamp(0.0, 1.0);
            }
        });
        Mask {
            x,
            y,
            width,
            height,
            values,
        }
    }

    pub fn shape(&self, distance: impl Fn(Vec2) -> f32 + Sync) -> Mask {
        let size = vec2(self.width as f32, -(self.height as f32)) / self.density;
        let corner = vec2(self.left, self.top);
        self.shape_in(
            vec2(corner.x, corner.y + size.y),
            vec2(corner.x + size.x, corner.y),
            distance,
        )
    }

    /// Covers a mask with colors and opacities.
    pub fn fill(&mut self, mask: &Mask, color: impl Fn(Vec2) -> (Rgb, f32) + Sync) {
        let (left, top, density) = (self.left, self.top, self.density);
        rows(&mut self.pixels, self.width, |y, pixels| {
            if y < mask.y || y >= mask.y + mask.height {
                return;
            }
            let values = &mask.values[(y - mask.y) * mask.width..][..mask.width];
            for (i, &covered) in values.iter().enumerate() {
                let x = mask.x + i;
                if covered > 0.0 && x < pixels.len() {
                    let offset = vec2(x as f32 + 0.5, -(y as f32 + 0.5)) / density;
                    let (color, opacity) = color(vec2(left, top) + offset);
                    let opacity = (covered * opacity).clamp(0.0, 1.0);
                    pixels[x] = color.extend(1.0) * opacity + pixels[x] * (1.0 - opacity);
                }
            }
        });
    }

    /// Paints everywhere.
    pub fn wash(&mut self, color: impl Fn(Vec2) -> (Rgb, f32) + Sync) {
        let mask = Mask {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
            values: vec![1.0; self.pixels.len()],
        };
        self.fill(&mask, color);
    }

    /// Paints only over what is already there, which keeps its outline.
    pub fn tint(&mut self, color: impl Fn(Vec2) -> (Rgb, f32) + Sync) {
        let (left, top, density) = (self.left, self.top, self.density);
        rows(&mut self.pixels, self.width, |y, pixels| {
            for (x, pixel) in pixels
                .iter_mut()
                .enumerate()
                .filter(|(_, pixel)| pixel.w > 0.0)
            {
                let offset = vec2(x as f32 + 0.5, -(y as f32 + 0.5)) / density;
                let (color, opacity) = color(vec2(left, top) + offset);
                let opacity = opacity.clamp(0.0, 1.0);
                *pixel = (color * pixel.w).extend(pixel.w) * opacity + *pixel * (1.0 - opacity);
                pixel.w = pixel.w.min(1.0);
            }
        });
    }

    /// The same, where a mask covers: a shadow on what is below.
    pub fn tint_mask(&mut self, mask: &Mask, color: impl Fn(Vec2) -> (Rgb, f32)) {
        for y in 0..mask.height {
            for x in 0..mask.width.min(self.width - mask.x) {
                let covered = mask.values[y * mask.width + x];
                let index = (mask.y + y) * self.width + mask.x + x;
                if covered > 0.0 && index < self.pixels.len() {
                    let (color, opacity) = color(self.place(mask.x + x, mask.y + y));
                    self.touch(index, color, covered * opacity, true);
                }
            }
        }
    }

    /// Makes parts of what is there transparent.
    pub fn fade(&mut self, keep: impl Fn(Vec2) -> f32 + Sync) {
        let (left, top, density) = (self.left, self.top, self.density);
        rows(&mut self.pixels, self.width, |y, pixels| {
            for (x, pixel) in pixels.iter_mut().enumerate() {
                let offset = vec2(x as f32 + 0.5, -(y as f32 + 0.5)) / density;
                *pixel *= keep(vec2(left, top) + offset).clamp(0.0, 1.0);
            }
        });
    }

    /// Paints a shape as something round, lit by the sun. `detail` changes the
    /// color of each place.
    pub fn solid(&mut self, mask: &Mask, look: &Look, detail: impl Fn(Vec2, Rgb) -> Rgb + Sync) {
        let soft = (look.bulge * self.density).max(1.0);
        let (round, edge) = (mask.blurred(soft), (look.rim_width * self.density).max(0.7));
        let thin = (look.rim_width > 0.0).then(|| mask.blurred(edge));
        let sun = self.sun;
        let slope = |mask: &Mask, x: isize, y: isize, size: f32| {
            let across = mask.at(x - 1, y) - mask.at(x + 1, y);
            let up = mask.at(x, y + 1) - mask.at(x, y - 1);
            vec2(across, up).dot(sun) * 1.25 * size
        };
        let (left, top, density) = (self.left, self.top, self.density);
        rows(&mut self.pixels, self.width, |y, pixels| {
            if y < mask.y || y >= mask.y + mask.height {
                return;
            }
            for column in 0..mask.width {
                let covered = mask.values[(y - mask.y) * mask.width + column];
                let x = mask.x + column;
                if covered <= 0.0 || x >= pixels.len() {
                    continue;
                }
                let (at, down) = (column as isize, (y - mask.y) as isize);
                let lit = slope(&round, at, down, soft);
                let mut color = if lit > 0.0 {
                    mix(look.base, look.light, lit)
                } else {
                    mix(look.base, look.shade, -lit)
                };
                let offset = vec2(x as f32 + 0.5, -(y as f32 + 0.5)) / density;
                color = detail(vec2(left, top) + offset, color);
                if let Some(thin) = &thin {
                    let lit = smooth(0.25, 0.75, slope(thin, at, down, edge));
                    color = mix(color, look.rim, lit);
                }
                pixels[x] = color.extend(1.0) * covered + pixels[x] * (1.0 - covered);
            }
        });
    }

    /// One touch of the brush, pointed at both ends. With `inside`, it stays
    /// within what is already painted.
    pub fn dab(&mut self, touch: Dab, inside: bool) {
        let (sin, cos) = touch.angle.sin_cos();
        let (long, wide) = (touch.length * 0.5, touch.width * 0.5);
        let reach = vec2(
            cos.abs() * long + sin.abs() * wide,
            sin.abs() * long + cos.abs() * wide,
        ) + 1.0 / self.density;
        let [x0, y0, x1, y1] = self.window(touch.at - reach, touch.at + reach);
        for y in y0..y1 {
            for x in x0..x1 {
                let q = self.place(x, y) - touch.at;
                let along = (q.x * cos + q.y * sin) / long;
                let across = (q.y * cos - q.x * sin).abs();
                let edge = across - wide * (1.0 - along * along);
                let tilt = 1.0 + (2.0 * wide * along / long).powi(2);
                let covered = (0.5 - edge / tilt.sqrt() * self.density).clamp(0.0, 1.0);
                if covered > 0.0 && along.abs() < 1.2 {
                    self.touch(
                        y * self.width + x,
                        touch.color,
                        covered * touch.opacity,
                        inside,
                    );
                }
            }
        }
    }

    fn touch(&mut self, index: usize, color: Rgb, opacity: f32, inside: bool) {
        let pixel = &mut self.pixels[index];
        let below = pixel.w;
        let cover = if inside { opacity * below } else { opacity };
        *pixel = color.extend(1.0) * cover + *pixel * (1.0 - opacity);
        if inside {
            pixel.w = below;
        }
    }

    /// A blade of grass: from `root` it leans to `tip`, changing color.
    pub fn blade(&mut self, root: Vec2, tip: Vec2, width: f32, from: Rgb, to: Rgb) {
        let middle = root.lerp(tip, 0.5) + vec2(0.0, (tip.x - root.x).abs() * 0.35);
        let line = [
            root,
            root.lerp(middle, 0.6) + vec2((root.x - middle.x) * 0.1, 0.0),
            middle + vec2((root.x - tip.x) * 0.12, 0.0),
            tip,
        ];
        let line = curve(&line, 2);
        let pad = Vec2::splat(width + 1.5 / self.density);
        let low = line.iter().fold(root, |low, p| low.min(*p)) - pad;
        let high = line.iter().fold(root, |high, p| high.max(*p)) + pad;
        let [x0, y0, x1, y1] = self.window(low, high);
        let length = (tip.y - root.y).abs().max((tip.x - root.x).abs()).max(1e-3);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = self.place(x, y);
                let d = stroke(p, &line, width * 0.5, 0.15 / self.density);
                let covered = (0.5 - d * self.density).clamp(0.0, 1.0);
                if covered > 0.0 {
                    let t = (p - root).length() / length;
                    self.touch(y * self.width + x, mix(from, to, t), covered, false);
                }
            }
        }
    }

    /// Puts a canvas of the same size on top.
    pub fn over(&mut self, other: &Self) {
        for (pixel, other) in self.pixels.iter_mut().zip(&other.pixels) {
            *pixel = *other + *pixel * (1.0 - other.w);
        }
    }

    /// Out of focus, by about `radius` pixels.
    pub fn blurred(&self, radius: f32) -> Self {
        let mut blurred = self.empty_like();
        for channel in 0..4 {
            let mask = Mask {
                x: 0,
                y: 0,
                width: self.width,
                height: self.height,
                values: self.pixels.iter().map(|pixel| pixel[channel]).collect(),
            };
            let mask = mask.blurred(radius);
            for (pixel, value) in blurred.pixels.iter_mut().zip(mask.values) {
                pixel[channel] = value;
            }
        }
        blurred
    }

    /// With half of the pixels to each side.
    pub fn halved(&self) -> Self {
        let mut small = Self {
            width: self.width / 2,
            height: self.height / 2,
            density: self.density / 2.0,
            pixels: Vec::with_capacity(self.pixels.len() / 4),
            ..*self
        };
        for y in 0..small.height {
            for x in 0..small.width {
                let at = |x: usize, y: usize| self.pixels[y * self.width + x];
                let (x, y) = (x * 2, y * 2);
                let sum = at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1);
                small.pixels.push(sum * 0.25);
            }
        }
        small
    }

    /// A part of the canvas, at whole pixels.
    pub fn cut(&self, from: Vec2, to: Vec2) -> Self {
        let mut part = Self::new(from, to, self.density);
        let x = ((from.x - self.left) * self.density).round() as usize;
        let y = ((self.top - to.y) * self.density).round() as usize;
        for (row, pixels) in part.pixels.chunks_exact_mut(part.width).enumerate() {
            let start = (y + row) * self.width + x;
            pixels.copy_from_slice(&self.pixels[start..][..pixels.len()]);
        }
        part
    }

    /// The pixels as PNG stores them: sRGB, not multiplied by the opacity. With
    /// `step`, the colors skip some values, which no one sees where there is
    /// texture and makes the file smaller.
    pub fn bytes(&self, step: u8) -> Vec<u8> {
        let store = |pixel: &Vec4| {
            let alpha = (pixel.w.clamp(0.0, 1.0) * 255.0).round() as u8;
            if alpha == 0 {
                return [0; 4];
            }
            let color = pixel.truncate() / pixel.w;
            let near = |value: f32| (encoded(value) / step * step).saturating_add(step / 2);
            [near(color.x), near(color.y), near(color.z), alpha]
        };
        self.pixels.iter().flat_map(store).collect()
    }
}

/// One touch of the brush.
#[derive(Clone, Copy)]
pub struct Dab {
    pub at: Vec2,
    /// Radians.
    pub angle: f32,
    pub length: f32,
    pub width: f32,
    pub color: Rgb,
    pub opacity: f32,
}

/// Works on every row, in parallel. The result does not depend on the threads.
fn rows<T: Send>(values: &mut [T], width: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let height = values.len() / width.max(1);
    if values.len() < 200_000 {
        for (y, row) in values.chunks_exact_mut(width).enumerate() {
            work(y, row);
        }
        return;
    }
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(12));
    let each = height.div_ceil(threads);
    std::thread::scope(|scope| {
        for (part, values) in values.chunks_mut(each * width).enumerate() {
            let work = &work;
            scope.spawn(move || {
                for (y, row) in values.chunks_exact_mut(width).enumerate() {
                    work(part * each + y, row);
                }
            });
        }
    });
}
