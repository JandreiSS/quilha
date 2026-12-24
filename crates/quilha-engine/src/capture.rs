use quilha_core::FIXED_DT;
use quilha_render::{Gpu, OffscreenTarget, Renderer, RgbaImage};

use crate::{App, EngineError, Input};

/// How to run an app without a window.
#[derive(Debug, Clone, Copy)]
pub struct CaptureOptions {
    /// Image size in pixels.
    pub size: (u32, u32),
    /// Updates to simulate, at a fixed step, before the image is taken.
    pub frames: u32,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            size: (1280, 720),
            frames: 1,
        }
    }
}

/// Simulates `app` with no input and returns its last frame.
pub fn capture(app: &mut dyn App, options: CaptureOptions) -> Result<RgbaImage, EngineError> {
    let inputs = std::iter::repeat_n(Input::default(), options.frames as usize);
    capture_after(app, inputs, options.size)
}

/// Runs one fixed step per input and returns the last frame.
pub fn capture_after(
    app: &mut dyn App,
    inputs: impl IntoIterator<Item = Input>,
    size: (u32, u32),
) -> Result<RgbaImage, EngineError> {
    let gpu = Gpu::headless()?;
    // Created first so that a bad size fails before any simulation.
    let target = OffscreenTarget::new(&gpu, size.0, size.1)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    app.load(&gpu, &mut renderer)?;

    simulate(app, inputs);
    Ok(target.capture(&gpu, &mut renderer, app.view())?)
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
    use crate::Action;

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

    #[test]
    fn simulating_runs_one_fixed_step_per_input() {
        let mut app = Steps::default();
        let jump = Input::default().with_pressed(Action::Jump);
        simulate(&mut app, [Input::default(), jump]);
        assert_eq!(app.0, [(false, FIXED_DT), (true, FIXED_DT)]);
    }
}
