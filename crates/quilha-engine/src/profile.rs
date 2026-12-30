//! How long an app takes to draw, measured without a window.

use std::time::{Duration, Instant};

use quilha_core::FIXED_DT;
use quilha_render::{
    FrameTimings, Gpu, Lighting, OffscreenTarget, Renderer, Resolution, Upscaler, View,
};
use serde::{Serialize, Serializer};

use crate::app::follow_choices;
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
    /// What lights the scene at first. The app may change it.
    pub lighting: Lighting,
    /// How many pixels are drawn at first. The app may change it.
    pub resolution: Resolution,
    /// Who finds the others at first. The app may change it.
    pub upscaler: Upscaler,
}

impl Default for ProfileOptions {
    fn default() -> Self {
        Self {
            size: (2560, 1440),
            frames: 120,
            warmup: 30,
            lighting: Lighting::Baked,
            resolution: Resolution::Native,
            upscaler: Upscaler::Own,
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
    /// The lighting asked for, as of the last frame.
    #[serde(serialize_with = "by_name")]
    pub asked_lighting: Lighting,
    /// The one that drew: a GPU without rays draws `traced` as `baked`.
    #[serde(serialize_with = "by_name")]
    pub lighting: Lighting,
    /// The one that drew the last frame: a 2D scene always has every pixel.
    #[serde(serialize_with = "resolution_by_name")]
    pub resolution: Resolution,
    /// Width and height, in pixels, of what a 3D scene draws before its picture
    /// gets to `size`.
    pub drawn_size: [u32; 2],
    /// Who joined the pictures of the last frame: a GPU without DLSS draws `dlss` as
    /// `own`.
    #[serde(serialize_with = "upscaler_by_name")]
    pub upscaler: Upscaler,
    /// The whole frame. Its CPU time goes up to submitting the work, without
    /// waiting for the GPU; its GPU time, from the start of the first pass to
    /// the end of the last.
    pub total: Times,
    /// CPU time of [`App::update`]: rules, physics, animation and extraction.
    pub update: Spread,
    /// In the order they first run.
    pub passes: Vec<PassProfile>,
}

fn by_name<S: Serializer>(lighting: &Lighting, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(lighting.name())
}

fn upscaler_by_name<S: Serializer>(upscaler: &Upscaler, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(upscaler.name())
}

fn resolution_by_name<S: Serializer>(
    resolution: &Resolution,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(resolution.name())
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
    /// The longest one.
    pub max: f64,
}

/// Simulates `app` with no input, as [`capture`](crate::capture) does, and
/// measures each frame after the warm-up. Waits for the GPU between frames.
pub fn profile(app: &mut dyn App, options: ProfileOptions) -> Result<Profile, EngineError> {
    profile_with(app, std::iter::empty(), options)
}

/// [`profile`](fn@profile) with one input per frame, warm-up included. After
/// the last input the frames get none.
pub fn profile_with(
    app: &mut dyn App,
    inputs: impl IntoIterator<Item = Input>,
    options: ProfileOptions,
) -> Result<Profile, EngineError> {
    if options.frames == 0 {
        return Err(EngineError::NoFramesToProfile);
    }
    let gpu = Gpu::headless()?;
    let (width, height) = options.size;
    let target = OffscreenTarget::new(&gpu, width, height)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    renderer.set_lighting(options.lighting);
    renderer.set_resolution(options.resolution);
    renderer.set_upscaler(options.upscaler);
    app.load(&gpu, &mut renderer)?;

    let mut inputs = inputs.into_iter();
    let mut draw = || {
        let input = inputs.next().unwrap_or_default();
        let start = Instant::now();
        app.update(&input, FIXED_DT);
        let update = start.elapsed();
        follow_choices(app, &mut renderer);
        let frame = target.profile(&gpu, &mut renderer, app.view())?;
        Ok::<_, EngineError>((update, frame))
    };
    for _ in 0..options.warmup {
        draw()?;
    }
    let (updates, measured): (Vec<_>, Vec<_>) = (0..options.frames)
        .map(|_| draw())
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .unzip();

    let (total, passes) = summarize(&measured);
    let info = gpu.info();
    let asked = renderer.lighting();
    let resolution = renderer.resolution();
    let is_flat = matches!(app.view(), View::Scene(scene) if scene.backdrop.is_some());
    let (resolution, upscaler) = if is_flat {
        (Resolution::Native, Upscaler::Own)
    } else {
        (resolution, renderer.upscaler_in_use())
    };
    let (drawn_width, drawn_height) = resolution.drawn(options.size);
    Ok(Profile {
        device: Device {
            name: info.name,
            backend: info.backend,
            driver: info.driver,
        },
        size: [width, height],
        frames: options.frames,
        warmup: options.warmup,
        asked_lighting: asked,
        lighting: renderer.lighting_in_use(&gpu),
        resolution,
        drawn_size: [drawn_width, drawn_height],
        upscaler,
        total,
        update: spread(updates),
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

/// The median, the 95th percentile (nearest rank) and the longest of at least
/// one time.
fn spread(mut times: Vec<Duration>) -> Spread {
    times.sort_unstable();
    let count = times.len();
    let millis = |index: usize| times.get(index).map_or(0.0, |t| t.as_secs_f64() * 1000.0);
    Spread {
        // With an even count, halfway between the two in the middle.
        median: (millis(count.saturating_sub(1) / 2) + millis(count / 2)) / 2.0,
        p95: millis((count * 95).div_ceil(100).saturating_sub(1)),
        max: millis(count.saturating_sub(1)),
    }
}

#[cfg(test)]
mod tests {
    use quilha_render::{PassTiming, RenderError};

    use super::*;
    use crate::{Action, rays};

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
            ..Default::default()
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
        let both = (profile.asked_lighting, profile.lighting);
        assert_eq!(both, (Lighting::Baked, Lighting::Baked));
    }

    #[test]
    fn the_profile_says_what_was_asked_and_what_drew() {
        let options = ProfileOptions {
            size: (64, 32),
            frames: 1,
            warmup: 0,
            lighting: Lighting::Traced,
            resolution: Resolution::Quality,
            upscaler: Upscaler::Own,
        };
        let profile = match profile(&mut Triangle::default(), options) {
            Ok(profile) => profile,
            Err(EngineError::Render(RenderError::NoAdapter { .. }))
                if std::env::var("QUILHA_REQUIRE_GPU").is_err() =>
            {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let traces = rays::can_trace(Gpu::headless().unwrap().no_ray_tracing());
        let used = if traces {
            Lighting::Traced
        } else {
            Lighting::Baked
        };
        assert_eq!(profile.asked_lighting, Lighting::Traced);
        assert_eq!(profile.lighting, used);
        assert_eq!(profile.resolution, Resolution::Quality);
        assert_eq!(profile.drawn_size, [43, 21]);
    }

    /// Keeps the steps of the inputs that press something.
    #[derive(Default)]
    struct Presses {
        updates: u32,
        at: Vec<u32>,
    }

    impl App for Presses {
        fn title(&self) -> &str {
            "presses"
        }

        fn update(&mut self, input: &Input, _dt: f32) {
            if input.pressed(Action::Jump) {
                self.at.push(self.updates);
            }
            self.updates += 1;
            // Long enough for the measurement not to round to zero.
            std::thread::sleep(ms(2));
        }

        fn view(&self) -> View<'_> {
            View::Triangle
        }
    }

    #[test]
    fn the_inputs_go_one_per_frame_and_then_stop() {
        let options = ProfileOptions {
            size: (64, 32),
            frames: 3,
            warmup: 1,
            ..Default::default()
        };
        let jump = Input::default().with_pressed(Action::Jump);
        let mut app = Presses::default();
        let profile = match profile_with(&mut app, [Input::default(), jump], options) {
            Ok(profile) => profile,
            Err(EngineError::Render(RenderError::NoAdapter { .. }))
                if std::env::var("QUILHA_REQUIRE_GPU").is_err() =>
            {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        assert_eq!((app.updates, app.at), (4, vec![1]));
        assert!(profile.update.median >= 2.0, "{:?}", profile.update);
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

    /// Of so few times that the 95th percentile is the longest.
    fn spread_of(median: f64, p95: f64) -> Spread {
        let max = p95;
        Spread { median, p95, max }
    }

    #[test]
    fn median_p95_and_max_ignore_the_order() {
        // 1 to 100, backwards.
        let times: Vec<_> = (1..=100).rev().map(ms).collect();
        let max = 100.0;
        assert_eq!(
            spread(times),
            Spread {
                max,
                ..spread_of(50.5, 95.0)
            }
        );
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
