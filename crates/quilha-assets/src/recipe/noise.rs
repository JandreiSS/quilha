//! Patterns that repeat without a seam: every one has whole periods from 0 to 1.
//!
//! Only additions, products, divisions, square roots and roundings are used, whose
//! results IEEE 754 fixes. Sines and powers differ between systems.

/// How many times a pattern repeats along U and V. Never 0.
pub(super) type Period = (u32, u32);

/// A well mixed number for a place of the lattice.
pub(super) fn hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut h =
        seed.wrapping_add(0x9e37_79b9) ^ x.wrapping_mul(0x85eb_ca77) ^ y.wrapping_mul(0xc2b2_ae3d);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

/// From 0 to just below 1, out of the high bits of a [`hash`].
pub(super) fn unit(hash: u32) -> f32 {
    (hash >> 8) as f32 / 16_777_216.0
}

pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 0 up to `from`, 1 from `to` on and smooth in between.
pub(super) fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `cell + step`, going around.
fn wrap(cell: i64, period: u32) -> u32 {
    cell.rem_euclid(i64::from(period)) as u32
}

/// Gradient noise from 0 to 1, mostly around 0.5.
pub(super) fn noise(u: f32, v: f32, (across, down): Period, seed: u32) -> f32 {
    const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const DIRECTIONS: [(f32, f32); 8] = [
        (1.0, 0.0),
        (D, D),
        (0.0, 1.0),
        (-D, D),
        (-1.0, 0.0),
        (-D, -D),
        (0.0, -1.0),
        (D, -D),
    ];
    let (x, y) = (u * across as f32, v * down as f32);
    let (left, top) = (x.floor(), y.floor());
    let (dx, dy) = (x - left, y - top);
    let corner = |right: u8, below: u8| {
        let cell_x = wrap(left as i64 + i64::from(right), across);
        let cell_y = wrap(top as i64 + i64::from(below), down);
        let (gx, gy) = DIRECTIONS[(hash(cell_x, cell_y, seed) >> 29) as usize];
        gx * (dx - f32::from(right)) + gy * (dy - f32::from(below))
    };
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let above = lerp(corner(0, 0), corner(1, 0), fade(dx));
    let below = lerp(corner(0, 1), corner(1, 1), fade(dx));
    (0.5 + 0.7 * lerp(above, below, fade(dy))).clamp(0.0, 1.0)
}

/// Layers of [`noise`], each twice as fine and half as strong. Those too fine for
/// an image of `pixels` a side, which would only give grain, are left out.
pub(super) fn layers(
    u: f32,
    v: f32,
    (across, down): Period,
    count: u32,
    seed: u32,
    pixels: u32,
) -> f32 {
    let finest = pixels / 2;
    let (mut sum, mut total, mut strength) = (0.0, 0.0, 1.0);
    for layer in 0..count {
        let period = (across << layer, down << layer);
        if layer > 0 && period.0.max(period.1) > finest {
            break;
        }
        let period = (period.0.min(finest), period.1.min(finest));
        sum += strength * noise(u, v, period, seed.wrapping_add(layer));
        total += strength;
        strength *= 0.5;
    }
    sum / total
}

/// The closest of the points scattered one to a cell.
pub(super) struct Closest {
    /// In cells.
    pub distance: f32,
    /// To the second closest: next to `distance`, the place is on a border.
    pub second: f32,
    /// A number of the closest point.
    pub id: u32,
}

/// `spread` is how far from the center of its cell a point may be, from 0 to 0.5.
/// Up to 0.25, a disk of radius `0.5 - spread` around a point stays in its cell.
pub(super) fn closest(u: f32, v: f32, (across, down): Period, spread: f32, seed: u32) -> Closest {
    let (x, y) = (u * across as f32, v * down as f32);
    let (left, top) = (x.floor(), y.floor());
    let mut best = Closest {
        distance: f32::MAX,
        second: f32::MAX,
        id: 0,
    };
    for step_y in -1..=1_i8 {
        for step_x in -1..=1_i8 {
            let cell_x = wrap(left as i64 + i64::from(step_x), across);
            let cell_y = wrap(top as i64 + i64::from(step_y), down);
            let id = hash(cell_x, cell_y, seed);
            let place = |random: f32| 0.5 + (random * 2.0 - 1.0) * spread;
            let dx = left + f32::from(step_x) + place(unit(id)) - x;
            let dy = top + f32::from(step_y) + place(unit(hash(id, 1, seed))) - y;
            let squared = dx * dx + dy * dy;
            if squared < best.distance {
                best.second = best.distance;
                best.distance = squared;
                best.id = id;
            } else if squared < best.second {
                best.second = squared;
            }
        }
    }
    best.distance = best.distance.sqrt();
    best.second = best.second.sqrt();
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Places whose sum with 1 is exact.
    fn places() -> impl Iterator<Item = (f32, f32)> {
        (0..32).flat_map(|y| (0..32).map(move |x| (x as f32 / 32.0, y as f32 / 32.0)))
    }

    #[test]
    fn patterns_go_around() {
        for period in [(1, 1), (3, 2), (8, 5)] {
            for (u, v) in places() {
                for (across, down) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 1.0)] {
                    let (far_u, far_v) = (u + across, v + down);
                    let near = noise(u, v, period, 7);
                    assert!((near - noise(far_u, far_v, period, 7)).abs() < 1e-4);
                    let near = closest(u, v, period, 0.5, 7);
                    let far = closest(far_u, far_v, period, 0.5, 7);
                    assert!((near.distance - far.distance).abs() < 1e-4);
                    assert!((near.second - far.second).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn patterns_stay_in_range_and_use_it() {
        let (mut low, mut high) = (1.0_f32, 0.0_f32);
        for (u, v) in places() {
            let value = layers(u + 0.01, v + 0.01, (5, 5), 4, 3, 256);
            assert!((0.0..=1.0).contains(&value), "{value}");
            (low, high) = (low.min(value), high.max(value));
            let found = closest(u, v, (4, 4), 0.25, 3);
            assert!(found.distance <= found.second);
        }
        assert!(low < 0.4 && high > 0.6, "{low} to {high}");
    }

    #[test]
    fn seeds_tell_patterns_apart() {
        let row = |seed| -> Vec<f32> {
            places()
                .map(|(u, v)| noise(u + 0.01, v, (6, 6), seed))
                .collect()
        };
        assert_eq!(row(1), row(1));
        assert_ne!(row(1), row(2));
    }
}
