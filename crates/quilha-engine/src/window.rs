use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use quilha_core::FrameClock;
use quilha_render::{Gpu, Renderer, WindowSurface};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use crate::{App, EngineError, Input};

/// Pause before trying again when the window cannot receive a frame.
const RETRY_DELAY: Duration = Duration::from_millis(16);

/// How to run an app in a window.
#[derive(Debug, Clone, Copy)]
pub struct RunOptions {
    /// Size of the drawing area in physical pixels, as in a capture.
    pub size: (u32, u32),
    /// Closes the window after presenting this many frames.
    pub frames: Option<u64>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            size: (1280, 720),
            frames: None,
        }
    }
}

/// Opens a window and drives `app` until it is closed or Escape is pressed.
pub fn run(app: &mut dyn App, options: RunOptions) -> Result<(), EngineError> {
    let event_loop = EventLoop::new()?;
    let mut runner = Runner {
        app,
        options,
        input: Input::default(),
        state: None,
        presented: 0,
        error: None,
    };
    let result = event_loop.run_app(&mut runner);
    // An error from a callback is the cause; the loop's own is secondary.
    match runner.error {
        Some(error) => Err(error),
        None => Ok(result?),
    }
}

struct Runner<'a> {
    app: &'a mut dyn App,
    options: RunOptions,
    input: Input,
    /// Exists from the first `resumed` until the loop exits.
    state: Option<State>,
    presented: u64,
    error: Option<EngineError>,
}

/// Field order is drop order: GPU objects go before the window.
struct State {
    surface: WindowSurface,
    renderer: Renderer,
    gpu: Gpu,
    window: Arc<Window>,
    clock: FrameClock,
    minimized: bool,
}

impl State {
    fn new(
        event_loop: &ActiveEventLoop,
        title: &str,
        size: (u32, u32),
    ) -> Result<Self, EngineError> {
        let attributes = Window::default_attributes()
            .with_title(title)
            .with_inner_size(PhysicalSize::new(size.0, size.1));
        let window = Arc::new(event_loop.create_window(attributes)?);
        let physical = window.inner_size();
        let (gpu, surface) = Gpu::for_window(
            event_loop.owned_display_handle(),
            Arc::clone(&window),
            (physical.width, physical.height),
        )?;
        let renderer = Renderer::new(&gpu, surface.format());
        Ok(Self {
            surface,
            renderer,
            gpu,
            window,
            clock: FrameClock::new(Instant::now()),
            minimized: physical.width == 0 || physical.height == 0,
        })
    }

    fn resize(&mut self, event_loop: &ActiveEventLoop, width: u32, height: u32) {
        if width == 0 || height == 0 {
            self.minimized = true;
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        if self.minimized {
            self.minimized = false;
            // The time spent minimized is not part of the next step.
            self.clock = FrameClock::new(Instant::now());
        }
        self.surface.resize(&self.gpu, width, height);
        self.window.request_redraw();
    }

    fn grab_cursor(&self) {
        // Not every platform can lock the cursor in place.
        let grabbed = self
            .window
            .set_cursor_grab(CursorGrabMode::Locked)
            .or_else(|_| self.window.set_cursor_grab(CursorGrabMode::Confined));
        if let Err(error) = grabbed {
            tracing::warn!("could not grab the cursor: {error}");
        }
        self.window.set_cursor_visible(false);
    }

    fn release_cursor(&self) {
        if let Err(error) = self.window.set_cursor_grab(CursorGrabMode::None) {
            tracing::warn!("could not release the cursor: {error}");
        }
        self.window.set_cursor_visible(true);
    }
}

impl Runner<'_> {
    fn redraw(&mut self, event_loop: &ActiveEventLoop) -> Result<(), EngineError> {
        let limit_reached = |presented| self.options.frames.is_some_and(|limit| presented >= limit);
        let Some(state) = &mut self.state else {
            return Ok(());
        };
        if state.minimized {
            return Ok(());
        }
        if limit_reached(self.presented) {
            event_loop.exit();
            return Ok(());
        }

        let dt = state.clock.tick(Instant::now());
        self.app.update(&self.input, dt);
        self.input.end_frame();
        if let Some(fps) = state.clock.take_fps() {
            let title = format!("{} | {fps:.0} FPS", self.app.title());
            state.window.set_title(&title);
        }

        let window = &state.window;
        let drawn = state
            .surface
            .draw(&state.gpu, &mut state.renderer, self.app.view(), || {
                window.pre_present_notify()
            })?;
        if drawn {
            self.presented += 1;
            if limit_reached(self.presented) {
                event_loop.exit();
                return Ok(());
            }
        } else {
            thread::sleep(RETRY_DELAY);
        }
        state.window.request_redraw();
        Ok(())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: EngineError) {
        self.error = Some(error);
        event_loop.exit();
    }

    fn set_looking(&mut self, looking: bool) {
        let Some(state) = &self.state else {
            return;
        };
        if looking == self.input.is_looking() {
            return;
        }
        self.input.set_looking(looking);
        if looking {
            state.grab_cursor();
        } else {
            state.release_cursor();
        }
    }
}

impl ApplicationHandler for Runner<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let loaded =
            State::new(event_loop, self.app.title(), self.options.size).and_then(|mut state| {
                self.app.load(&state.gpu, &mut state.renderer)?;
                Ok(state)
            });
        match loaded {
            Ok(state) => {
                state.window.request_redraw();
                self.state = Some(state);
            }
            Err(error) => self.fail(event_loop, error),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(state) = &mut self.state {
                    state.resize(event_loop, size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                if !event_loop.exiting()
                    && let Err(error) = self.redraw(event_loop)
                {
                    self.fail(event_loop, error);
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                if is_exit_key(event.physical_key, event.state, is_synthetic) {
                    event_loop.exit();
                } else {
                    self.input.key_event(event.physical_key, event.state);
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Right,
                ..
            } => self.set_looking(state.is_pressed()),
            WindowEvent::Focused(false) => {
                self.set_looking(false);
                self.input.clear();
            }
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            self.input.mouse_motion(delta);
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Freed while the event loop, which owns the display, is still alive.
        self.state = None;
    }
}

/// Synthetic presses report keys already down when the window gained focus,
/// which must not close it.
fn is_exit_key(key: PhysicalKey, state: ElementState, is_synthetic: bool) -> bool {
    !is_synthetic && state.is_pressed() && key == PhysicalKey::Code(KeyCode::Escape)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_escape_press_exits() {
        let escape = PhysicalKey::Code(KeyCode::Escape);
        let other = PhysicalKey::Code(KeyCode::KeyW);
        assert!(is_exit_key(escape, ElementState::Pressed, false));
        assert!(!is_exit_key(escape, ElementState::Pressed, true));
        assert!(!is_exit_key(escape, ElementState::Released, false));
        assert!(!is_exit_key(other, ElementState::Pressed, false));
    }
}
