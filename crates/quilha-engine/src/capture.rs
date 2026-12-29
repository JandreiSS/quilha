use quilha_core::FIXED_DT;
use quilha_render::{Gpu, Lighting, OffscreenTarget, RenderError, Renderer, Resolution, RgbaImage};

use crate::app::follow_choices;
use crate::{App, EngineError, Input};

/// What lights a picture taken without a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureLight {
    /// As a window would, with this lighting.
    Mode(Lighting),
    /// The mean of `samples` pictures of unfiltered paths, to measure the
    /// lightings against. Slow, and only for GPUs that trace rays.
    Reference { samples: u32 },
}

impl Default for CaptureLight {
    fn default() -> Self {
        Self::Mode(Lighting::Baked)
    }
}

/// How to run an app without a window.
#[derive(Debug, Clone, Copy)]
pub struct CaptureOptions {
    /// Image size in pixels.
    pub size: (u32, u32),
    /// Updates to simulate, at a fixed step, before the image is taken.
    pub frames: u32,
    pub light: CaptureLight,
    /// How many pixels are drawn at first. The app may change it, and a reference
    /// is always whole.
    pub resolution: Resolution,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            size: (1280, 720),
            frames: 1,
            light: CaptureLight::default(),
            resolution: Resolution::Native,
        }
    }
}

/// Simulates `app` with no input and returns its last frame.
pub fn capture(app: &mut dyn App, options: CaptureOptions) -> Result<RgbaImage, EngineError> {
    let inputs = std::iter::repeat_n(Input::default(), options.frames as usize);
    capture_after(app, inputs, options)
}

/// Runs one fixed step per input, instead of as many as `options` says, and
/// returns the last frame.
pub fn capture_after(
    app: &mut dyn App,
    inputs: impl IntoIterator<Item = Input>,
    options: CaptureOptions,
) -> Result<RgbaImage, EngineError> {
    let CaptureOptions {
        size,
        light,
        resolution,
        ..
    } = options;
    let gpu = Gpu::headless()?;
    // Refused and created first, so that neither a GPU without rays nor a bad
    // size costs any simulation.
    if let CaptureLight::Reference { .. } = light
        && let Some(reason) = gpu.no_ray_tracing()
    {
        return Err(RenderError::NoRayTracing(reason.to_owned()).into());
    }
    let target = OffscreenTarget::new(&gpu, size.0, size.1)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    renderer.set_resolution(resolution);
    if let CaptureLight::Mode(lighting) = light {
        renderer.set_lighting(lighting);
    }
    app.load(&gpu, &mut renderer)?;

    advance(app, &mut renderer, inputs);
    Ok(match light {
        CaptureLight::Mode(_) => target.capture(&gpu, &mut renderer, app.view()),
        CaptureLight::Reference { samples } => {
            target.capture_reference(&gpu, &mut renderer, app.view(), samples)
        }
    }?)
}

/// [`simulate`] for an app that draws, which may change how on the way.
fn advance(app: &mut dyn App, renderer: &mut Renderer, inputs: impl IntoIterator<Item = Input>) {
    for input in inputs {
        app.update(&input, FIXED_DT);
        follow_choices(app, renderer);
    }
}

/// Runs `app` at the fixed step without a window or a GPU: [`App::load`] is not
/// called.
pub fn simulate(app: &mut dyn App, inputs: impl IntoIterator<Item = Input>) {
    for input in inputs {
        app.update(&input, FIXED_DT);
    }
}

#[cfg(test)]
mod tests {
    use quilha_render::View;

    use super::*;
    use crate::{Action, rays};

    #[derive(Default)]
    struct Steps(Vec<(bool, f32)>);

    impl App for Steps {
        fn title(&self) -> &str {
            "steps"
        }

        fn load(&mut self, _: &Gpu, _: &mut Renderer) -> Result<(), EngineError> {
            panic!("there is no GPU to load into");
        }

        fn update(&mut self, input: &Input, dt: f32) {
            self.0.push((input.pressed(Action::Jump), dt));
        }

        fn view(&self) -> View<'_> {
            View::Triangle
        }
    }

    /// Notes what the renderer is asked for, and asks for traced light after a
    /// jump.
    #[derive(Default)]
    struct Switches {
        found: Option<Lighting>,
        asked: Option<Lighting>,
    }

    impl App for Switches {
        fn title(&self) -> &str {
            "switches"
        }

        fn load(&mut self, _: &Gpu, renderer: &mut Renderer) -> Result<(), EngineError> {
            self.found = Some(renderer.lighting());
            Ok(())
        }

        fn update(&mut self, input: &Input, _: f32) {
            if input.pressed(Action::Jump) {
                self.asked = Some(Lighting::Traced);
            }
        }

        fn view(&self) -> View<'_> {
            View::Triangle
        }

        fn lighting(&self) -> Option<Lighting> {
            self.asked
        }
    }

    #[test]
    fn the_lighting_is_there_at_load_and_then_follows_the_app() {
        let gpu = match Gpu::headless() {
            Ok(gpu) => gpu,
            Err(RenderError::NoAdapter { .. }) if std::env::var("QUILHA_REQUIRE_GPU").is_err() => {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        renderer.set_lighting(Lighting::Traced);
        let mut app = Switches::default();
        app.load(&gpu, &mut renderer).unwrap();
        assert_eq!(app.found, Some(Lighting::Traced));

        renderer.set_lighting(Lighting::Baked);
        advance(&mut app, &mut renderer, [Input::default()]);
        // It asks for nothing yet.
        assert_eq!(renderer.lighting(), Lighting::Baked);
        let jump = Input::default().with_pressed(Action::Jump);
        advance(&mut app, &mut renderer, [jump]);
        assert_eq!(renderer.lighting(), Lighting::Traced);
    }

    #[test]
    fn traced_light_draws_anyway_and_a_reference_needs_rays() {
        let take = |light| {
            let options = CaptureOptions {
                size: (32, 16),
                light,
                ..Default::default()
            };
            capture(&mut Switches::default(), options)
        };
        match take(CaptureLight::Mode(Lighting::Traced)) {
            Ok(_) => {}
            Err(EngineError::Render(RenderError::NoAdapter { .. }))
                if std::env::var("QUILHA_REQUIRE_GPU").is_err() =>
            {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        }
        // Without rays, a reference would be a lie.
        let can_trace = rays::can_trace(Gpu::headless().unwrap().no_ray_tracing());
        match take(CaptureLight::Reference { samples: 1 }) {
            Ok(_) => assert!(can_trace),
            Err(EngineError::Render(RenderError::NoRayTracing(_))) => assert!(!can_trace),
            Err(error) => panic!("{error}"),
        }
    }

    /// Loses the GPU, as when its driver is restarted, before the picture.
    struct Loses;

    impl App for Loses {
        fn title(&self) -> &str {
            "loses"
        }

        fn load(&mut self, gpu: &Gpu, _: &mut Renderer) -> Result<(), EngineError> {
            gpu.device().destroy();
            Ok(())
        }

        fn update(&mut self, _: &Input, _: f32) {}

        fn view(&self) -> View<'_> {
            View::Triangle
        }
    }

    #[test]
    fn no_picture_comes_from_a_lost_gpu() {
        match capture(&mut Loses, CaptureOptions::default()) {
            Err(EngineError::Render(RenderError::DeviceLost(_))) => {}
            Err(EngineError::Render(RenderError::NoAdapter { .. }))
                if std::env::var("QUILHA_REQUIRE_GPU").is_err() =>
            {
                eprintln!("SKIPPED: no GPU available");
            }
            Err(error) => panic!("{error}"),
            Ok(_) => panic!("a picture that nothing drew"),
        }
    }

    #[test]
    fn simulating_runs_one_fixed_step_per_input() {
        let mut app = Steps::default();
        let jump = Input::default().with_pressed(Action::Jump);
        simulate(&mut app, [Input::default(), jump]);
        assert_eq!(app.0, [(false, FIXED_DT), (true, FIXED_DT)]);
    }
}
