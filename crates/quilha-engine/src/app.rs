use quilha_render::{Gpu, Lighting, Renderer, Resolution, Upscaler, View};

use crate::{EngineError, Input};

/// What the window does with the cursor while the app runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CursorMode {
    /// Free, until the right button is held to look around.
    #[default]
    LookWithRightButton,
    /// Locked and hidden while the window has focus; the mouse always looks.
    /// Losing focus presses [`Action::Pause`](crate::Action::Pause).
    Captured,
    /// Free and visible, reported by [`Input::cursor`].
    Free,
}

/// How an app wants its window to behave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowMode {
    pub cursor: CursorMode,
    /// Without it, Escape is only [`Action::Pause`](crate::Action::Pause).
    pub escape_closes: bool,
    /// Closes the window.
    pub quit: bool,
}

impl Default for WindowMode {
    fn default() -> Self {
        Self {
            cursor: CursorMode::LookWithRightButton,
            escape_closes: true,
            quit: false,
        }
    }
}

/// A game or demo, independent of how it is driven.
pub trait App {
    /// Window title; the frame rate is appended to it.
    fn title(&self) -> &str;

    /// Sends meshes, textures and materials to the GPU. Called once, before the
    /// first update, by [`run`](crate::run) and [`capture`](crate::capture).
    fn load(&mut self, _gpu: &Gpu, _renderer: &mut Renderer) -> Result<(), EngineError> {
        Ok(())
    }

    /// Advances the simulation by `dt` seconds.
    fn update(&mut self, input: &Input, dt: f32);

    /// What to draw after the latest update.
    fn view(&self) -> View<'_>;

    /// The lighting to draw with from now on. `None` keeps what was chosen
    /// outside of the app, which [`load`](App::load) finds in the renderer. Read
    /// after every update.
    fn lighting(&self) -> Option<Lighting> {
        None
    }

    /// The same for how many pixels to draw.
    fn resolution(&self) -> Option<Resolution> {
        None
    }

    /// The same for who finds the pixels that are not drawn.
    fn upscaler(&self) -> Option<Upscaler> {
        None
    }

    /// How the window treats the cursor and Escape. Read after every update.
    fn window_mode(&self) -> WindowMode {
        WindowMode::default()
    }

    /// The app is on a real window: from now on it may play sounds. Called by
    /// [`run`](crate::run) only, after `load`.
    fn window_opened(&mut self) {}

    /// The window was minimized: there are no updates until it is back, so what
    /// goes on by itself, as sounds do, has to stop here.
    fn window_minimized(&mut self) {}
}

/// Draws with the lighting, the resolution and the upscaler `app` asks for, if it does.
/// [`run`](crate::run) does it after every update. Whoever draws an app in another way
/// has to do it too.
pub fn follow_choices(app: &dyn App, renderer: &mut Renderer) {
    if let Some(resolution) = app.resolution() {
        renderer.set_resolution(resolution);
    }
    if let Some(upscaler) = app.upscaler() {
        renderer.set_upscaler(upscaler);
    }
    if let Some(lighting) = app.lighting() {
        renderer.set_lighting(lighting);
    }
}
