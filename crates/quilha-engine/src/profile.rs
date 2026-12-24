//! How long an app takes to draw, measured without a window.

use std::time::Duration;

use quilha_core::FIXED_DT;
use quilha_render::{FrameTimings, Gpu, OffscreenTarget, Renderer};
use serde::Serialize;

use crate::{App, EngineError, Input};

/// How to measure an app.
#[derive(Debug, Clone, Copy)]
pub struct ProfileOptions {
    /// Image size in pixels.
    pub size: (u32, u32),
    /// Frames to measure, at least one.
    pub frames: u32,
    /// Frames drawn before them and thrown away, so that the GPU reaches its
    /// clock and one-time work is done.
    pub warmup: u32,
}

impl Default for ProfileOptions {
    fn default() -> Self {
        Self {
            size: (2560, 1440),
            frames: 120,
            warmup: 30,
        }
    }
}

/// The times of the measured frames. All of them are in milliseconds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Profile {
    pub device: Device,
    /// Width and height in pixels.
    pub size: [u32; 2],
    /// Frames measured.
    pub frames: u32,
    pub warmup: u32,
    /// The whole frame. Its CPU time goes up to submitting the work, without
    /// waiting for the GPU; its GPU time, from the start of the first pass to
    /// the end of the last.
    pub total: Times,
    /// In the order they first run.
    pub passes: Vec<PassProfile>,
}

/// The GPU that drew the frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Device {
    pub name: String,
    pub backend: String,
    pub driver: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PassProfile {
    pub name: &'static str,
    /// Measured frames that ran the pass. The times are of these only.
    pub frames: u32,
    /// Its CPU time only covers recording its commands, so the passes add up
    /// to less than the total.
    #[serde(flatten)]
    pub times: Times,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Times {
    pub cpu: Spread,
    /// `None` if this GPU cannot measure it.
    pub gpu: Option<Spread>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Spread {
    /// Half of the frames take at most this long.
    pub median: f64,
    /// 95% of the frames take at most this long.
    pub p95: f64,
}

/// Simulates `app` with no input, as [`capture`](crate::capture) does, and
/// measures each frame after the warm-up. Waits for the GPU between frames.
pub fn profile(app: &mut dyn App, options: ProfileOptions) -> Result<Profile, EngineError> {
    if options.frames == 0 {
        return Err(EngineError::NoFramesToProfile);
    }
    let gpu = Gpu::headless()?;
    let (width, height) = options.size;
    let target = OffscreenTarget::new(&gpu, width, height)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    app.load(&gpu, &mut renderer)?;

    let input = Input::default();
    let mut draw = || {
        app.update(&input, FIXED_DT);
        target.profile(&gpu, &mut renderer, app.view())
    };
    for _ in 0..options.warmup {
        draw()?;
    }
    let measured = (0..options.frames)
        .map(|_| draw())
        .collect::<Result<Vec<_>, _>>()?;

    let (total, passes) = summarize(&measured);
    let info = gpu.info();
    Ok(Profile {
        device: Device {
            name: info.name,
            backend: info.backend,
            driver: info.driver,
        },
        size: [width, height],
        frames: options.frames,
        warmup: options.warmup,
        total,
        passes,
    })
}

/// The times of the whole frame and of each pass. A frame without a pass says
/// nothing about it: it does not count as zero.
fn summarize(frames: &[FrameTimings]) -> (Times, Vec<PassProfile>) {
    let total = times(frames.iter().map(|frame| (frame.cpu, frame.gpu)));
    let mut names: Vec<&'static str> = Vec::new();
    for pass in frames.iter().flat_map(|frame| &frame.passes) {
        if !names.contains(&pass.name) {
            names.push(pass.name);
        }
    }
    let passes = names
        .into_iter()
        .map(|name| {
            let runs: Vec<_> = frames
                .iter()
                .filter_map(|frame| frame.passes.iter().find(|pass| pass.name == name))
                .map(|pass| (pass.cpu, pass.gpu))
                .collect();
            PassProfile {
                name,
                frames: runs.len() as u32,
                times: times(runs.into_iter()),
            }
        })
        .collect();
    (total, passes)
}

fn times(frames: impl Iterator<Item = (Duration, Option<Duration>)>) -> Times {
    let (cpu, gpu): (Vec<_>, Vec<_>) = frames.unzip();
    Times {
        cpu: spread(cpu),
        gpu: gpu.into_iter().collect::<Option<Vec<_>>>().map(spread),
    }
}

/// The median and the 95th percentile (nearest rank) of at least one time.
fn spread(mut times: Vec<Duration>) -> Spread {
    times.sort_unstable();
    let count = times.len();
    let millis = |index: usize| times.get(index).map_or(0.0, |t| t.as_secs_f64() * 1000.0);
    Spread {
        // With an even count, halfway between the two in the middle.
        median: (millis(count.saturating_sub(1) / 2) + millis(count / 2)) / 2.0,
        p95: millis((count * 95).div_ceil(100).saturating_sub(1)),
    }
}

#[cfg(test)]
mod tests {
    use quilha_render::{PassTiming, RenderError, View};

    use super::*;

    /// Counts its updates.
    #[derive(Default)]
    struct Triangle {
        updates: u32,
    }

    impl App for Triangle {
        fn title(&self) -> &str {
            "triangle"
        }

        fn update(&mut self, _input: &Input, _dt: f32) {
            self.updates += 1;
        }

        fn view(&self) -> View<'_> {
            View::Triangle
        }
    }

    #[test]
    fn warm_up_frames_are_simulated_but_not_measured() {
        let options = ProfileOptions {
            size: (64, 32),
            frames: 3,
            warmup: 2,
        };
        let mut app = Triangle::default();
        let profile = match profile(&mut app, options) {
            Ok(profile) => profile,
            Err(EngineError::Render(RenderError::NoAdapter { .. }))
                if std::env::var("QUILHA_REQUIRE_GPU").is_err() =>
            {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        assert_eq!(app.updates, 5);
        assert_eq!((profile.size, profile.frames), ([64, 32], 3));
        let passes: Vec<_> = profile.passes.iter().map(|pass| pass.frames).collect();
        assert_eq!(passes, [3], "{profile:?}");
    }

    #[test]
    fn zero_frames_are_refused_before_anything_runs() {
        let options = ProfileOptions {
            frames: 0,
            ..Default::default()
        };
        let mut app = Triangle::default();
        let error = profile(&mut app, options).unwrap_err();
        assert!(matches!(error, EngineError::NoFramesToProfile), "{error}");
        assert_eq!(app.updates, 0);
    }

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn pass(name: &'static str, cpu: u64, gpu: u64) -> PassTiming {
        PassTiming {
            name,
            cpu: ms(cpu),
            gpu: Some(ms(gpu)),
        }
    }

    fn spread_of(median: f64, p95: f64) -> Spread {
        Spread { median, p95 }
    }

    #[test]
    fn median_and_p95_ignore_the_order() {
        // 1 to 100, backwards.
        let times: Vec<_> = (1..=100).rev().map(ms).collect();
        assert_eq!(spread(times), spread_of(50.5, 95.0));
        assert_eq!(spread(vec![ms(9), ms(1), ms(2)]), spread_of(2.0, 9.0));
        assert_eq!(spread(vec![ms(4)]), spread_of(4.0, 4.0));
    }

    #[test]
    fn a_pass_is_measured_only_in_the_frames_that_ran_it() {
        let frame = |cpu, passes| FrameTimings {
            cpu: ms(cpu),
            gpu: Some(ms(cpu * 2)),
            passes,
        };
        let frames = [
            frame(10, vec![pass("scene", 1, 2)]),
            frame(20, vec![pass("sky light", 7, 8), pass("scene", 3, 4)]),
            frame(30, vec![pass("scene", 5, 6)]),
        ];
        let (total, passes) = summarize(&frames);
        assert_eq!(total.cpu, spread_of(20.0, 30.0));
        assert_eq!(total.gpu, Some(spread_of(40.0, 60.0)));
        let found: Vec<_> = passes
            .iter()
            .map(|pass| (pass.name, pass.frames, pass.times.cpu, pass.times.gpu))
            .collect();
        let scene = (spread_of(3.0, 5.0), Some(spread_of(4.0, 6.0)));
        let sky = (spread_of(7.0, 7.0), Some(spread_of(8.0, 8.0)));
        assert_eq!(
            found,
            [
                ("scene", 3, scene.0, scene.1),
                ("sky light", 1, sky.0, sky.1),
            ]
        );
    }

    #[test]
    fn without_timestamps_the_gpu_times_are_absent() {
        let frames = [FrameTimings {
            cpu: ms(2),
            gpu: None,
            passes: vec![PassTiming {
                name: "scene",
                cpu: ms(1),
                gpu: None,
            }],
        }];
        let (total, passes) = summarize(&frames);
        assert_eq!(total.gpu, None);
        assert_eq!(passes[0].times.gpu, None);
        assert_eq!(passes[0].times.cpu, spread_of(1.0, 1.0));
    }
}
