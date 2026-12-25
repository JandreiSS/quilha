//! The sounds of the workshop, made of filtered noise, resonances and
//! envelopes. Every function returns the same samples each time.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use quilha_engine::glam::Vec3;
use quilha_engine::{Play, SoundData};

const RATE: u32 = 48_000;

/// One step on a wooden floor: the heel, then the sole. `variant` tells one
/// step from another, so that walking does not repeat one sample.
pub fn footstep(variant: u32) -> SoundData {
    let mut noise = Noise::new(0x51e9 + variant);
    let tune = 1.0 + 0.06 * noise.next();
    let mut samples = silence(0.24);
    strike(
        &mut samples,
        0.0,
        &[(85.0, 0.035, 1.0), (175.0, 0.03, 0.5), (320.0, 0.018, 0.3)],
        tune,
    );
    burst(
        &mut samples,
        &mut noise,
        0.0,
        0.012,
        Band::Low,
        1_100.0 * tune,
        0.7,
        1.2,
    );
    burst(
        &mut samples,
        &mut noise,
        0.07,
        0.022,
        Band::Pass,
        2_400.0 * tune,
        1.0,
        0.25,
    );
    one_shot(samples, 0.35)
}

/// The hinges of the door for as long as it takes to move: the metal sticks and
/// slips, each slip ringing the hinge and the leaf.
pub fn creak() -> SoundData {
    let mut noise = Noise::new(0xc4ea);
    let mut samples = silence(0.9);
    let length = samples.len();
    let mut modes = [
        (520.0, 28.0, 1.0),
        (1_180.0, 35.0, 0.6),
        (1_930.0, 30.0, 0.35),
    ]
    .map(|(cutoff, q, gain)| (Filter::default(), cutoff, q, gain));
    let mut phase = 0.0;
    let mut jitter = 1.0;
    for (i, sample) in samples.iter_mut().enumerate() {
        let x = i as f32 / length as f32;
        // Slips come faster while the door moves faster.
        phase += (35.0 + 70.0 * (PI * x).sin()) * jitter / RATE as f32;
        let mut slip = 0.02 * noise.next();
        if phase >= 1.0 {
            phase -= 1.0;
            jitter = 1.0 + 0.3 * noise.next();
            slip += 1.0 + 0.4 * noise.next();
        }
        let bend = 1.0 + 0.12 * (PI * x).sin();
        for (filter, cutoff, q, gain) in &mut modes {
            *sample += *gain * filter.run(slip, Band::Pass, *cutoff * bend, *q);
        }
        *sample *= (PI * x).sin().sqrt() * (0.8 + 0.2 * (TAU * 3.0 * x).sin());
    }
    one_shot(samples, 0.4)
}

/// The door meeting its frame, and the latch just after.
pub fn slam() -> SoundData {
    let mut noise = Noise::new(0x51a3);
    let mut samples = silence(0.6);
    let leaf = [
        (78.0, 0.13, 1.0),
        (152.0, 0.09, 0.8),
        (263.0, 0.06, 0.55),
        (418.0, 0.045, 0.35),
        (705.0, 0.025, 0.2),
    ];
    strike(&mut samples, 0.0, &leaf, 1.0);
    burst(
        &mut samples,
        &mut noise,
        0.0,
        0.018,
        Band::Low,
        2_200.0,
        0.7,
        1.6,
    );
    burst(
        &mut samples,
        &mut noise,
        0.028,
        0.006,
        Band::Pass,
        3_100.0,
        4.0,
        1.0,
    );
    strike(
        &mut samples,
        0.028,
        &[(2_650.0, 0.02, 0.12), (3_900.0, 0.012, 0.08)],
        1.0,
    );
    one_shot(samples, 0.8)
}

/// A wooden box hitting something. [`impact_play`] sets how hard and how big.
pub fn impact() -> SoundData {
    let mut noise = Noise::new(0x19ac);
    let mut samples = silence(0.35);
    let body = [
        (138.0, 0.055, 1.0),
        (232.0, 0.045, 0.75),
        (391.0, 0.03, 0.55),
        (615.0, 0.02, 0.35),
        (1_040.0, 0.012, 0.2),
    ];
    strike(&mut samples, 0.0, &body, 1.0);
    burst(
        &mut samples,
        &mut noise,
        0.0,
        0.009,
        Band::Low,
        3_200.0,
        0.7,
        1.4,
    );
    one_shot(samples, 0.8)
}

/// A rubber ball hitting something: low and short.
pub fn bounce() -> SoundData {
    let mut noise = Noise::new(0xba11);
    let mut samples = silence(0.3);
    let body = [(96.0, 0.06, 1.0), (171.0, 0.04, 0.6), (318.0, 0.018, 0.3)];
    strike(&mut samples, 0.0, &body, 1.0);
    burst(
        &mut samples,
        &mut noise,
        0.0,
        0.007,
        Band::Low,
        1_100.0,
        0.7,
        0.8,
    );
    one_shot(samples, 0.8)
}

/// A can hitting something: thin metal that rings for a moment.
pub fn clank() -> SoundData {
    let mut noise = Noise::new(0xca27);
    let mut samples = silence(0.4);
    let body = [
        (740.0, 0.05, 0.7),
        (1_310.0, 0.07, 1.0),
        (2_170.0, 0.05, 0.6),
        (3_480.0, 0.03, 0.35),
    ];
    strike(&mut samples, 0.0, &body, 1.0);
    burst(
        &mut samples,
        &mut noise,
        0.0,
        0.004,
        Band::Low,
        5_000.0,
        0.7,
        1.0,
    );
    one_shot(samples, 0.7)
}

/// How to play a hit at `speed` m/s of something that weighs `weight` times what
/// its sound was made for: louder when faster or heavier, lower when heavier.
pub fn impact_play(at: Vec3, speed: f32, weight: f32) -> Play {
    let weight = weight.max(0.01);
    Play {
        at: Some(at),
        volume: (speed / 4.0 * weight.sqrt()).clamp(0.0, 1.0),
        speed: weight.powf(-1.0 / 6.0).clamp(0.7, 1.6),
        repeat: false,
    }
}

/// Hands taking hold of something: a rustle and a light knock.
pub fn pick_up() -> SoundData {
    let mut noise = Noise::new(0x9c1c);
    let mut samples = silence(0.16);
    let length = samples.len();
    let mut filter = Filter::default();
    for (i, sample) in samples.iter_mut().enumerate() {
        let x = i as f32 / length as f32;
        let rustle = filter.run(noise.next(), Band::Pass, 1_200.0 + 1_600.0 * x, 1.2);
        *sample = rustle * (PI * x).sin().powi(2);
    }
    strike(
        &mut samples,
        0.07,
        &[(290.0, 0.018, 0.35), (640.0, 0.01, 0.2)],
        1.0,
    );
    one_shot(samples, 0.25)
}

/// Letting go: a soft, low knock.
pub fn put_down() -> SoundData {
    let mut noise = Noise::new(0xd03e);
    let mut samples = silence(0.18);
    strike(
        &mut samples,
        0.0,
        &[(120.0, 0.03, 1.0), (245.0, 0.022, 0.5)],
        1.0,
    );
    burst(
        &mut samples,
        &mut noise,
        0.0,
        0.014,
        Band::Low,
        900.0,
        0.7,
        0.9,
    );
    one_shot(samples, 0.35)
}

/// The click of the menu.
pub fn click() -> SoundData {
    let mut samples = silence(0.05);
    strike(
        &mut samples,
        0.0,
        &[(1_750.0, 0.006, 1.0), (880.0, 0.008, 0.5)],
        1.0,
    );
    one_shot(samples, 0.3)
}

/// Wind at a window, to play around and around: gusts of low noise and a thin
/// whistle through the gap.
pub fn wind() -> SoundData {
    const SECONDS: f32 = 6.0;
    let mut noise = Noise::new(0x317d);
    let overlap = frames(0.5);
    let mut samples = silence(SECONDS + 0.5);
    let (mut body, mut whistle, mut rumble) =
        (Filter::default(), Filter::default(), Filter::default());
    for (i, sample) in samples.iter_mut().enumerate() {
        // The gusts turn whole times in a loop, so they meet at its ends.
        let turn = TAU * i as f32 / (SECONDS * RATE as f32);
        let gust = 0.6 + 0.25 * (turn + 0.7).sin() + 0.15 * (3.0 * turn).sin();
        let white = noise.next();
        let air = body.run(white, Band::Low, 250.0 + 500.0 * gust, 0.9);
        let thin = whistle.run(white, Band::Pass, 520.0 + 260.0 * gust, 14.0);
        let air = rumble.run(air, Band::High, 60.0, 0.7);
        *sample = gust * air + 0.12 * gust * gust * thin;
    }
    level(looped(samples, overlap), 0.3)
}

/// The hum of a lamp, to play around and around: twice the 60 Hz of the mains
/// with its overtones, and a fizz that comes with each half wave.
pub fn hum() -> SoundData {
    const SECONDS: f32 = 2.0;
    let mut noise = Noise::new(0x0b22);
    let overlap = frames(0.1);
    let mut filter = Filter::default();
    let mut fizz = silence(SECONDS + 0.1);
    for (i, sample) in fizz.iter_mut().enumerate() {
        let pulse = (TAU * 60.0 * i as f32 / RATE as f32).sin().powi(8);
        *sample = 0.6 * pulse * filter.run(noise.next(), Band::Pass, 3_400.0, 2.0);
    }
    let mut samples = looped(fizz, overlap);
    // The tones make whole turns in a loop, so they need no crossing.
    let tones = [
        (120.0, 1.0),
        (240.0, 0.45),
        (360.0, 0.3),
        (480.0, 0.12),
        (600.0, 0.06),
    ];
    for (i, sample) in samples.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        for (hz, gain) in tones {
            *sample += gain * (TAU * hz * t).sin();
        }
    }
    level(samples, 0.12)
}

fn frames(seconds: f32) -> usize {
    (seconds * RATE as f32).round() as usize
}

fn silence(seconds: f32) -> Vec<f32> {
    vec![0.0; frames(seconds)]
}

/// Adds resonances struck at `at` seconds: (Hz, seconds to fall to 1/e, gain).
fn strike(samples: &mut [f32], at: f32, modes: &[(f32, f32, f32)], tune: f32) {
    for (i, sample) in samples.iter_mut().skip(frames(at)).enumerate() {
        let t = i as f32 / RATE as f32;
        // Half a millisecond of rise keeps a late strike from clicking.
        let rise = (t / 0.0005).min(1.0);
        for &(hz, decay, gain) in modes {
            *sample += rise * gain * (-t / decay).exp() * (TAU * hz * tune * t).sin();
        }
    }
}

/// Adds filtered noise that starts at `at` seconds and dies away.
#[expect(clippy::too_many_arguments, reason = "a plain list of knobs")]
fn burst(
    samples: &mut [f32],
    noise: &mut Noise,
    at: f32,
    decay: f32,
    band: Band,
    cutoff: f32,
    q: f32,
    gain: f32,
) {
    let mut filter = Filter::default();
    for (i, sample) in samples.iter_mut().skip(frames(at)).enumerate() {
        let t = i as f32 / RATE as f32;
        let envelope = (t / 0.001).min(1.0) * (-t / decay).exp();
        *sample += gain * envelope * filter.run(noise.next(), band, cutoff, q);
    }
}

/// Fades both ends to nothing and sets the peak.
fn one_shot(mut samples: Vec<f32>, peak: f32) -> SoundData {
    let length = samples.len();
    let (rise, fall) = (frames(0.001), length / 5);
    for (i, sample) in samples.iter_mut().enumerate() {
        *sample *= (i as f32 / rise as f32).min(1.0);
        *sample *= ((length - 1 - i) as f32 / fall as f32).min(1.0);
    }
    level(samples, peak)
}

/// Crosses the last `overlap` samples of some noise into the first ones, so that
/// the end runs on into the start and the loudness holds across the joint.
fn looped(mut samples: Vec<f32>, overlap: usize) -> Vec<f32> {
    let length = samples.len() - overlap;
    for i in 0..overlap {
        let (coming, going) = (FRAC_PI_2 * i as f32 / overlap as f32).sin_cos();
        samples[i] = coming * samples[i] + going * samples[length + i];
    }
    samples.truncate(length);
    samples
}

fn level(mut samples: Vec<f32>, peak: f32) -> SoundData {
    let highest = samples.iter().fold(0.0_f32, |high, s| high.max(s.abs()));
    if highest > 0.0 {
        for sample in &mut samples {
            *sample *= peak / highest;
        }
    }
    SoundData {
        rate: RATE,
        samples,
    }
}

/// White noise from a seed (xorshift).
struct Noise(u32);

impl Noise {
    fn new(seed: u32) -> Self {
        // Spread close seeds apart; xorshift must not start at 0.
        Self(seed.wrapping_mul(0x9e37_79b9) | 1)
    }

    /// -1 to 1.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 23) as f32 - 1.0
    }
}

#[derive(Debug, Clone, Copy)]
enum Band {
    Low,
    Pass,
    High,
}

/// A state variable filter, which stays stable while its cutoff moves.
#[derive(Default)]
struct Filter {
    first: f32,
    second: f32,
}

impl Filter {
    fn run(&mut self, input: f32, band: Band, cutoff: f32, q: f32) -> f32 {
        let g = (PI * cutoff / RATE as f32).tan();
        let k = 1.0 / q;
        let a = 1.0 / (1.0 + g * (g + k));
        let pass = a * (self.first + g * (input - self.second));
        let low = self.second + g * pass;
        self.first = 2.0 * pass - self.first;
        self.second = 2.0 * low - self.second;
        match band {
            Band::Low => low,
            Band::Pass => pass,
            Band::High => input - k * pass - low,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Named = (&'static str, fn() -> SoundData);

    const ONE_SHOTS: [Named; 9] = [
        ("footstep", || footstep(0)),
        ("creak", creak),
        ("slam", slam),
        ("impact", impact),
        ("bounce", bounce),
        ("clank", clank),
        ("pick_up", pick_up),
        ("put_down", put_down),
        ("click", click),
    ];
    const LOOPS: [Named; 2] = [("wind", wind), ("hum", hum)];

    fn energy(samples: &[f32]) -> f32 {
        samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32
    }

    #[test]
    fn every_sound_repeats_exactly_and_stays_below_full_scale() {
        for (name, make) in ONE_SHOTS.iter().chain(&LOOPS) {
            let sound = make();
            assert_eq!(sound, make(), "{name}");
            let peak = sound.samples.iter().fold(0.0_f32, |p, s| p.max(s.abs()));
            assert!(peak > 0.05 && peak < 1.0, "{name}: {peak}");
            assert!(sound.samples.iter().all(|s| s.is_finite()), "{name}");
            // Audible, not a lone spike in silence.
            assert!(energy(&sound.samples).sqrt() > 0.02 * peak, "{name}");
        }
    }

    #[test]
    fn one_shots_start_and_end_without_a_click_and_die_away() {
        for (name, make) in &ONE_SHOTS {
            let samples = make().samples;
            let length = samples.len();
            assert!(samples[0].abs() < 1e-3, "{name}");
            assert!(samples[length - 1].abs() < 1e-3, "{name}");
            let tail = energy(&samples[length * 9 / 10..]);
            assert!(tail < 0.1 * energy(&samples), "{name}");
        }
    }

    #[test]
    fn loops_run_on_from_their_end_into_their_start() {
        for (name, make) in &LOOPS {
            let samples = make().samples;
            let mut steps: Vec<f32> = samples.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
            steps.sort_by(f32::total_cmp);
            let usual = steps[steps.len() * 999 / 1000];
            let seam = (samples[0] - samples[samples.len() - 1]).abs();
            assert!(seam <= usual, "{name}: {seam} against {usual}");
            // Neither end fades: the loop would pulse.
            let ends = frames(0.05);
            for part in [&samples[..ends], &samples[samples.len() - ends..]] {
                assert!(energy(part) > 0.2 * energy(&samples), "{name}");
            }
        }
    }

    #[test]
    fn steps_differ_from_one_another() {
        assert_ne!(footstep(0), footstep(1));
    }

    #[test]
    fn a_harder_hit_is_louder_and_a_heavier_one_lower() {
        let soft = impact_play(Vec3::X, 1.0, 1.0);
        let hard = impact_play(Vec3::X, 3.0, 1.0);
        let light = impact_play(Vec3::X, 1.0, 0.1);
        assert!(hard.volume > soft.volume);
        assert!(soft.volume > light.volume);
        assert!(light.speed > soft.speed);
        assert_eq!(impact_play(Vec3::X, 100.0, 100.0).volume, 1.0);
        assert_eq!(soft.at, Some(Vec3::X));
    }
}
