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
    let gpu = Gpu::headless()?;
    // Created first so that a bad size fails before any simulation.
    let target = OffscreenTarget::new(&gpu, options.size.0, options.size.1)?;
    let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
    app.load(&gpu, &mut renderer)?;

    let input = Input::default();
    for _ in 0..options.frames {
        app.update(&input, FIXED_DT);
    }
    Ok(target.capture(&gpu, &mut renderer, app.view())?)
}
