use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use glam::Vec2;
use quilha_core::FrameClock;
use quilha_render::{Gpu, Renderer, WindowSurface};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

use crate::{Action, App, CursorMode, EngineError, Input, WindowMode};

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

/// Opens a window and drives `app` until it is closed. Its [`WindowMode`] says
/// whether Escape closes it too, and may ask to quit.
pub fn run(app: &mut dyn App, options: RunOptions) -> Result<(), EngineError> {
    let event_loop = EventLoop::new()?;
    let mut runner = Runner {
        app,
        options,
        input: Input::default(),
        state: None,
        mode: WindowMode::default(),
        focused: false,
        right_held: false,
        cursor: None,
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
    /// What the app asked for after its latest update.
    mode: WindowMode,
    focused: bool,
    right_held: bool,
    /// Where the cursor last was in the window.
    cursor: Option<PhysicalPosition<f64>>,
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
        let frames = self.options.frames;
        let limit_reached = move |presented| frames.is_some_and(|limit| presented >= limit);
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
        let size = state.window.inner_size();
        let cursor = self
            .cursor
            .filter(|_| self.mode.cursor == CursorMode::Free)
            .map(|at| to_points(at, (size.width, size.height)));
        self.input.set_cursor(cursor);
        self.app.update(&self.input, dt);
        self.input.end_frame();
        self.mode = self.app.window_mode();
        if self.mode.quit {
            event_loop.exit();
            return Ok(());
        }
        self.sync_cursor();
        let Some(state) = &mut self.state else {
            return Ok(());
        };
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

    /// Grabs or releases the cursor as the mode of the app asks.
    fn sync_cursor(&mut self) {
        let looking = looks(self.mode.cursor, self.focused, self.right_held);
        self.set_looking(looking);
    }

    fn lose_focus(&mut self) {
        self.focused = false;
        self.right_held = false;
        self.sync_cursor();
        // Release events may never arrive.
        self.input.clear();
        if self.mode.cursor == CursorMode::Captured {
            self.input.press(Action::Pause);
        }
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
                self.app.window_opened();
                self.mode = self.app.window_mode();
                self.focused = state.window.has_focus();
                state.window.request_redraw();
                self.state = Some(state);
                self.sync_cursor();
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
                let key = event.physical_key;
                if self.mode.escape_closes && is_exit_key(key, event.state, is_synthetic) {
                    event_loop.exit();
                } else if event.state.is_pressed() && (event.repeat || is_synthetic) {
                    self.input.key_still_down(key);
                } else {
                    self.input.key_event(key, event.state);
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Right,
                ..
            } => {
                self.right_held = state.is_pressed();
                self.sync_cursor();
            }
            WindowEvent::MouseInput { state, button, .. } => self.input.button_event(button, state),
            WindowEvent::CursorMoved { position, .. } => self.cursor = Some(position),
            WindowEvent::CursorLeft { .. } => self.cursor = None,
            WindowEvent::Focused(true) => {
                self.focused = true;
                self.sync_cursor();
            }
            WindowEvent::Focused(false) => self.lose_focus(),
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

/// Whether the mouse turns the view, with the cursor grabbed.
fn looks(mode: CursorMode, focused: bool, right_held: bool) -> bool {
    match mode {
        CursorMode::LookWithRightButton => right_held,
        CursorMode::Captured => focused,
        CursorMode::Free => false,
    }
}

/// Pixels of one point of the interface.
// Same rule as `quilha_render::point_size`, which replaces this when it exists.
fn point_size((width, height): (u32, u32)) -> f32 {
    (height as f32 / 720.0).min(width as f32 / 960.0)
}

/// From pixels of the window to points from the center of the picture.
fn to_points(at: PhysicalPosition<f64>, size: (u32, u32)) -> Vec2 {
    let center = Vec2::new(size.0 as f32, size.1 as f32) / 2.0;
    (Vec2::new(at.x as f32, at.y as f32) - center) / point_size(size)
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
    fn a_point_follows_the_height_or_a_narrow_width() {
        assert_eq!(point_size((1280, 720)), 1.0);
        assert_eq!(point_size((2560, 1440)), 2.0);
        // Wider than 4:3, the height decides; narrower, the width.
        assert_eq!(point_size((3440, 1440)), 2.0);
        assert_eq!(point_size((480, 720)), 0.5);
    }

    #[test]
    fn the_cursor_is_measured_from_the_center() {
        let at = PhysicalPosition::new(1280.0, 720.0);
        assert_eq!(to_points(at, (2560, 1440)), Vec2::ZERO);
        let at = PhysicalPosition::new(0.0, 1440.0);
        assert_eq!(to_points(at, (2560, 1440)), Vec2::new(-640.0, 360.0));
    }

    #[test]
    fn each_mode_decides_when_the_mouse_looks() {
        use CursorMode::{Captured, Free, LookWithRightButton};
        assert!(looks(LookWithRightButton, true, true));
        assert!(!looks(LookWithRightButton, true, false));
        assert!(looks(Captured, true, false));
        assert!(!looks(Captured, false, true));
        assert!(!looks(Free, true, true));
    }

    struct Still;

    impl App for Still {
        fn title(&self) -> &str {
            "still"
        }

        fn update(&mut self, _: &Input, _: f32) {}

        fn view(&self) -> quilha_render::View<'_> {
            quilha_render::View::Triangle
        }
    }

    #[test]
    fn losing_focus_releases_all_and_pauses_only_a_captured_cursor() {
        for (cursor, pauses) in [(CursorMode::Captured, true), (CursorMode::Free, false)] {
            let mut app = Still;
            let mut runner = Runner {
                app: &mut app,
                options: RunOptions::default(),
                input: Input::default().with_held(Action::Forward),
                state: None,
                mode: WindowMode {
                    cursor,
                    ..Default::default()
                },
                focused: true,
                right_held: true,
                cursor: None,
                presented: 0,
                error: None,
            };
            runner.lose_focus();
            assert!(!runner.input.is_down(Action::Forward));
            assert_eq!(runner.input.pressed(Action::Pause), pauses, "{cursor:?}");
            assert!(!runner.focused && !runner.right_held);
        }
    }

    #[test]
    fn demos_keep_escape_and_the_right_button() {
        let mode = WindowMode::default();
        assert_eq!(mode.cursor, CursorMode::LookWithRightButton);
        assert!(mode.escape_closes && !mode.quit);
    }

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
