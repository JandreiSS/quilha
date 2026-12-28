//! The sounds of the grove, made of filtered noise, resonances and envelopes.
//! Every function returns the same samples each time.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use quilha_engine::glam::Vec3;
use quilha_engine::{Play, SoundData};

const RATE: u32 = 48_000;
/// Samples of footsteps, taken in turns.
pub const FOOTSTEPS: u32 = 5;

/// One step on grass: a soft thump and the blades giving way. `variant` tells one
/// step from another, so that walking does not repeat one sample.
pub fn footstep(variant: u32) -> SoundData {
    let mut noise = Noise::new(0x6a55 + variant);
    let tune = 1.0 + 0.1 * noise.next();
    let mut samples = silence(0.2);
    strike(
        &mut samples,
        0.0,
        &[(78.0, 0.022, 0.5), (140.0, 0.015, 0.25)],
        tune,
    );
    burst(
        &mut samples,
        &mut noise,
        0.004,
        0.028,
        Band::Pass,
        2_900.0 * tune,
        0.8,
        0.9,
    );
    let late = 0.035 + 0.012 * noise.next();
    burst(
        &mut samples,
        &mut noise,
        late,
        0.035,
        Band::High,
        3_600.0 * tune,
        0.7,
        0.35,
    );
    one_shot(samples, 0.22)
}

/// Pushing off: a rustle of clothes that rises.
pub fn jump() -> SoundData {
    let mut noise = Noise::new(0x1a3b);
    let mut samples = silence(0.18);
    let length = samples.len();
    let mut filter = Filter::default();
    for (i, sample) in samples.iter_mut().enumerate() {
        let x = i as f32 / length as f32;
        let rustle = filter.run(noise.next(), Band::Pass, 700.0 + 1_800.0 * x, 1.4);
        *sample = rustle * (PI * x).sin().powi(2);
    }
    strike(&mut samples, 0.0, &[(130.0, 0.02, 0.3)], 1.0);
    one_shot(samples, 0.2)
}

/// Both feet back on the grass.
pub fn land() -> SoundData {
    let mut noise = Noise::new(0x1a4d);
    let mut samples = silence(0.28);
    strike(
        &mut samples,
        0.0,
        &[(68.0, 0.05, 1.0), (118.0, 0.035, 0.6)],
        1.0,
    );
    burst(
        &mut samples,
        &mut noise,
        0.0,
        0.05,
        Band::Low,
        1_800.0,
        0.7,
        1.0,
    );
    burst(
        &mut samples,
        &mut noise,
        0.03,
        0.04,
        Band::Pass,
        3_000.0,
        0.8,
        0.5,
    );
    one_shot(samples, 0.35)
}

/// A wooden box or log hitting something. [`impact_play`] sets how hard and how
/// big.
pub fn wood() -> SoundData {
    let mut noise = Noise::new(0x19ac);
    let mut samples = silence(0.35);
    let body = [
        (146.0, 0.055, 1.0),
        (247.0, 0.045, 0.75),
        (402.0, 0.03, 0.5),
        (640.0, 0.02, 0.3),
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
        1.3,
    );
    one_shot(samples, 0.6)
}

/// The boulder: a dull knock and grit.
pub fn stone() -> SoundData {
    let mut noise = Noise::new(0x570e);
    let mut samples = silence(0.45);
    let body = [(58.0, 0.08, 1.0), (97.0, 0.06, 0.7), (1_480.0, 0.008, 0.25)];
    strike(&mut samples, 0.0, &body, 1.0);
    burst(
        &mut samples,
        &mut noise,
        0.0,
        0.02,
        Band::Low,
        2_600.0,
        0.7,
        1.4,
    );
    burst(
        &mut samples,
        &mut noise,
        0.03,
        0.09,
        Band::Pass,
        1_100.0,
        1.2,
        0.5,
    );
    one_shot(samples, 0.65)
}

/// The leather ball: low and short.
pub fn bounce() -> SoundData {
    let mut noise = Noise::new(0xba11);
    let mut samples = silence(0.3);
    let body = [
        (104.0, 0.055, 1.0),
        (188.0, 0.035, 0.6),
        (330.0, 0.016, 0.3),
    ];
    strike(&mut samples, 0.0, &body, 1.0);
    burst(
        &mut samples,
        &mut noise,
        0.0,
        0.007,
        Band::Low,
        1_200.0,
        0.7,
        0.8,
    );
    one_shot(samples, 0.5)
}

/// A lantern taking light: a breath of flame and a clear bell. [`note`] tells the
/// lanterns apart.
pub fn lantern() -> SoundData {
    let mut noise = Noise::new(0x1a27);
    let mut samples = silence(1.4);
    burst(
        &mut samples,
        &mut noise,
        0.0,
        0.09,
        Band::Pass,
        1_300.0,
        1.0,
        0.5,
    );
    let bell = [
        (523.25, 0.45, 1.0),
        (1_046.5, 0.25, 0.35),
        (1_568.0, 0.16, 0.18),
    ];
    strike(&mut samples, 0.05, &bell, 1.0);
    one_shot(samples, 0.35)
}

/// How much higher the lantern `index` sounds: a chord that goes up.
pub fn note(index: usize) -> f32 {
    [1.0, 1.25, 1.5, 2.0][index % 4]
}

/// The gate grinding in its frame for as long as it takes to move.
pub fn gate() -> SoundData {
    let mut noise = Noise::new(0x6a7e);
    let mut samples = silence(1.6);
    let length = samples.len();
    let (mut rumble, mut grit, mut groan) =
        (Filter::default(), Filter::default(), Filter::default());
    for (i, sample) in samples.iter_mut().enumerate() {
        let x = i as f32 / length as f32;
        let t = i as f32 / RATE as f32;
        let white = noise.next();
        let shake = 0.7 + 0.3 * (TAU * 11.0 * t + 2.0 * (TAU * 3.0 * t).sin()).sin();
        let low = rumble.run(white, Band::Low, 140.0, 1.4);
        let scrape = grit.run(white, Band::Pass, 900.0, 2.5);
        let wood = groan.run(white, Band::Pass, 260.0 + 60.0 * x, 14.0);
        let swell = (x * 8.0).min(1.0) * ((1.0 - x) * 8.0).min(1.0);
        *sample = swell * shake * (2.0 * low + 0.25 * scrape + 0.5 * wood);
    }
    strike(
        &mut samples,
        1.42,
        &[(72.0, 0.04, 0.5), (190.0, 0.025, 0.3)],
        1.0,
    );
    one_shot(samples, 0.4)
}

/// The portal waking: a chord that swells and shimmers.
pub fn portal() -> SoundData {
    let mut noise = Noise::new(0x907a);
    let mut samples = silence(3.0);
    let length = samples.len();
    let mut air = Filter::default();
    for (i, sample) in samples.iter_mut().enumerate() {
        let x = i as f32 / length as f32;
        let t = i as f32 / RATE as f32;
        let swell = (x * 3.0).min(1.0).powi(2) * (1.0 - x).powi(2);
        for (voice, hz) in [261.63_f32, 329.63, 392.0, 523.25, 783.99]
            .into_iter()
            .enumerate()
        {
            let shimmer = 0.7 + 0.3 * (TAU * (2.0 + voice as f32) * t).sin();
            *sample += swell * shimmer * (TAU * hz * t).sin() / (1.0 + voice as f32 * 0.4);
        }
        *sample += 0.5 * swell * air.run(noise.next(), Band::Pass, 800.0 + 3_000.0 * x, 3.0);
    }
    one_shot(samples, 0.45)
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
    one_shot(samples, 0.25)
}

/// The grove at dusk, to play around and around: a light wind in the leaves and
/// crickets now and then.
pub fn ambient() -> SoundData {
    const SECONDS: f32 = 12.0;
    let mut noise = Noise::new(0x9a0e);
    let overlap = frames(1.0);
    let mut samples = silence(SECONDS + 1.0);
    let (mut body, mut leaves, mut rumble) =
        (Filter::default(), Filter::default(), Filter::default());
    for (i, sample) in samples.iter_mut().enumerate() {
        // The gusts turn whole times in a loop, so they meet at its ends.
        let turn = TAU * i as f32 / (SECONDS * RATE as f32);
        let gust = 0.6 + 0.25 * (turn + 0.7).sin() + 0.15 * (3.0 * turn).sin();
        let white = noise.next();
        let air = body.run(white, Band::Low, 220.0 + 380.0 * gust, 0.8);
        let rustle = leaves.run(white, Band::Pass, 4_200.0, 1.0);
        let air = rumble.run(air, Band::High, 60.0, 0.7);
        *sample = gust * air + 0.035 * gust * gust * rustle;
    }
    let mut samples = looped(samples, overlap);
    // Crickets, away from the joint: seconds, Hz and loudness.
    for (at, hz, gain) in [
        (1.3, 4_300.0, 0.05),
        (2.1, 4_300.0, 0.04),
        (5.2, 3_850.0, 0.03),
        (7.9, 4_300.0, 0.045),
        (8.6, 4_300.0, 0.05),
        (10.4, 3_850.0, 0.025),
    ] {
        let chirp = frames(0.45);
        for (i, sample) in samples.iter_mut().skip(frames(at)).take(chirp).enumerate() {
            let t = i as f32 / RATE as f32;
            let swell = (PI * i as f32 / chirp as f32).sin();
            let pulse = (TAU * 28.0 * t).sin().max(0.0);
            *sample += gain * swell * pulse * (TAU * hz * t).sin();
        }
    }
    level(samples, 0.14)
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

/// How to play a sound of the walker: a little different each time, so that it
/// does not sound like a machine. `count` picks how.
pub fn varied(at: Vec3, volume: f32, count: u32) -> Play {
    let mut noise = Noise::new(0x7a1e + count);
    Play {
        at: Some(at),
        volume: volume * (0.88 + 0.12 * noise.next()),
        speed: 1.0 + 0.07 * noise.next(),
        repeat: false,
    }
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

    const ONE_SHOTS: [Named; 11] = [
        ("footstep", || footstep(0)),
        ("jump", jump),
        ("land", land),
        ("wood", wood),
        ("stone", stone),
        ("bounce", bounce),
        ("lantern", lantern),
        ("gate", gate),
        ("portal", portal),
        ("click", click),
        ("last footstep", || footstep(FOOTSTEPS - 1)),
    ];

    fn energy(samples: &[f32]) -> f32 {
        samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0_f32, |p, s| p.max(s.abs()))
    }

    #[test]
    fn every_sound_repeats_exactly_and_stays_quiet_enough() {
        let ambient: Named = ("ambient", ambient);
        for (name, make) in ONE_SHOTS.iter().chain([&ambient]) {
            let sound = make();
            assert_eq!(sound, make(), "{name}");
            assert!(sound.samples.iter().all(|s| s.is_finite()), "{name}");
            let peak = peak(&sound.samples);
            assert!(peak > 0.1 && peak <= 0.66, "{name}: {peak}");
            // Audible, not a lone spike in silence.
            assert!(energy(&sound.samples).sqrt() > 0.02 * peak, "{name}");
        }
        // The grove is behind everything else.
        for (name, make) in &ONE_SHOTS {
            assert!(
                peak(&self::ambient().samples) < peak(&make().samples),
                "{name}"
            );
        }
    }

    #[test]
    fn one_shots_start_and_end_without_a_click_and_die_away() {
        for (name, make) in &ONE_SHOTS {
            let samples = make().samples;
            let length = samples.len();
            assert!(samples[0].abs() < 1e-3, "{name}");
            assert!(samples[length - 1].abs() < 1e-3, "{name}");
            let tail = energy(&samples[length * 19 / 20..]);
            assert!(tail < 0.2 * energy(&samples), "{name}");
        }
    }

    #[test]
    fn the_grove_runs_on_from_its_end_into_its_start() {
        let samples = ambient().samples;
        let mut steps: Vec<f32> = samples.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        steps.sort_by(f32::total_cmp);
        let usual = steps[steps.len() * 999 / 1000];
        let seam = (samples[0] - samples[samples.len() - 1]).abs();
        assert!(seam <= usual, "{seam} against {usual}");
        // Neither end fades: the loop would pulse.
        let ends = frames(0.5);
        for part in [&samples[..ends], &samples[samples.len() - ends..]] {
            assert!(energy(part) > 0.2 * energy(&samples));
        }
    }

    #[test]
    fn footsteps_do_not_sound_like_a_machine() {
        for variant in 1..FOOTSTEPS {
            assert_ne!(footstep(0), footstep(variant));
        }
        let at = Vec3::ZERO;
        for count in 0..50 {
            let (play, next) = (varied(at, 1.0, count), varied(at, 1.0, count + 1));
            assert_ne!(play.speed, next.speed);
            assert!((0.9..1.1).contains(&play.speed) && (0.7..=1.0).contains(&play.volume));
            assert_eq!(play, varied(at, 1.0, count));
        }
    }

    #[test]
    fn a_harder_hit_is_louder_and_a_heavier_one_lower() {
        let soft = impact_play(Vec3::X, 1.0, 1.0);
        let hard = impact_play(Vec3::X, 3.0, 1.0);
        let light = impact_play(Vec3::X, 1.0, 0.1);
        assert!(hard.volume > soft.volume);
        assert!(soft.volume > light.volume);
        assert!(light.speed > soft.speed);
        assert_eq!(soft.at, Some(Vec3::X));
        assert!(note(0) < note(1) && note(1) < note(2) && note(2) < note(3));
    }
}
