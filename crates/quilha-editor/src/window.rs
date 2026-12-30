//! The editor in a real window. It sleeps until something happens.

use std::any::Any;
use std::mem;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{CursorIcon, Event, PointerButton, Pos2, ViewportId, pos2};
use quilha_engine::EngineError;
use quilha_engine::render::{Gpu, WindowSurface};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{CursorGrabMode, Icon, Window, WindowId};

use crate::jobs::{Jobs, broken};
use crate::paint::{EditorError, Workbench};
use crate::prefs::Store;
use crate::recover::recover;
use crate::state::{Edit, Editor};
use crate::texts::{self, Message};
use crate::thumbnails::user_cache;
use crate::update::clean_up;

/// Between two looks at the file of the scene.
const POLL: Duration = Duration::from_secs(1);
/// Before trying again when the window cannot receive a frame. It doubles each
/// time, up to [`MOST_DOUBLINGS`].
const RETRY: Duration = Duration::from_millis(16);
const MOST_DOUBLINGS: u32 = 5;
/// In points.
const SIZE: (f64, f64) = (1600.0, 900.0);
/// `instalador/quilha.png`, as RGBA in rows.
const ICON: &[u8] = include_bytes!("icon.rgba");
const ICON_SIDE: u32 = 64;
/// The smallest window in which every panel fits, in points.
pub const SMALLEST: (u32, u32) = (960, 600);

/// A thread has something for [`Jobs::collect`].
struct Woken;

/// Opens the window and edits until it is closed. With `active`, it takes the
/// focus. On an error, what was not saved goes to a new file, which the error
/// tells.
///
/// `store` already started `editor`, and keeps what is chosen. After the end it
/// has the language of the interface.
pub fn open_window(editor: Editor, active: bool, store: &mut Store) -> Result<(), EditorError> {
    let event_loop = EventLoop::with_user_event().build();
    let event_loop = event_loop.map_err(EngineError::from)?;
    let mut runner = Runner {
        editor: Some(editor),
        active,
        proxy: event_loop.create_proxy(),
        state: None,
        store,
        error: None,
    };
    let result = event_loop.run_app(&mut runner);
    match runner.error {
        // An error from a callback is the cause; the loop's own is secondary.
        Some(error) => Err(error),
        None => Ok(result.map_err(EngineError::from)?),
    }
}

struct Runner<'a> {
    /// Until there is a window.
    editor: Option<Editor>,
    active: bool,
    proxy: EventLoopProxy<Woken>,
    /// Exists from the first `resumed` until the loop exits.
    state: Option<State>,
    store: &'a mut Store,
    error: Option<EditorError>,
}

/// Field order is drop order: GPU objects go before the window.
struct State {
    surface: WindowSurface,
    bench: Workbench,
    egui: egui_winit::State,
    gpu: Gpu,
    window: Arc<Window>,
    jobs: Jobs,
    schedule: Schedule,
    title: String,
    minimized: bool,
    focused: bool,
    /// The mouse is held and hidden.
    looking: bool,
    /// Buttons that are down.
    held: Vec<PointerButton>,
    pointer: Pos2,
}

impl Runner<'_> {
    fn open(&mut self, event_loop: &ActiveEventLoop) {
        let Some(editor) = self.editor.take() else {
            return;
        };
        match State::new(event_loop, editor, self.active, self.proxy.clone()) {
            Ok(mut state) => {
                let chosen = self.store.preferences();
                state.bench.set_panel_sizes(chosen.panels);
                state.bench.set_recent(&chosen.recent);
                state.bench.use_system_fonts();
                state.bench.draw_thumbnails(user_cache());
                self.state = Some(state);
            }
            Err(error) => self.fail(event_loop, error),
        }
    }

    fn happened(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        let Some(state) = &mut self.state else {
            return;
        };
        if event_loop.exiting() {
            return;
        }
        if event == WindowEvent::RedrawRequested {
            match state.frame(event_loop) {
                Err(error) => self.fail(event_loop, error),
                // Not at every step of a drag.
                Ok(()) if state.held.is_empty() => {
                    let bench = &mut state.bench;
                    let last = self.store.preferences().recent.first().cloned();
                    self.store.follow(&bench.editor, bench.panel_sizes());
                    let recent = &self.store.preferences().recent;
                    if recent.first() != last.as_ref() {
                        bench.set_recent(recent);
                    }
                }
                Ok(()) => {}
            }
            return;
        }
        if state.egui.on_window_event(&state.window, &event).repaint {
            state.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => state.close(event_loop),
            WindowEvent::Resized(size) => state.resize(size.width, size.height),
            WindowEvent::MouseInput {
                state: now, button, ..
            } => state.button(button, now),
            WindowEvent::CursorMoved { position, .. } => {
                let scale = egui_winit::pixels_per_point(state.bench.context(), &state.window);
                state.pointer = pos2(position.x as f32 / scale, position.y as f32 / scale);
            }
            WindowEvent::Focused(focused) => {
                state.focused = focused;
                if !focused {
                    state.lose_focus();
                }
            }
            _ => {}
        }
    }

    /// Until when to sleep.
    fn rest(&mut self, event_loop: &ActiveEventLoop) {
        let Some(state) = &mut self.state else {
            return;
        };
        if state.minimized {
            // A thread that ends still wakes it.
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        let now = Instant::now();
        if state.schedule.takes_poll(now) && state.bench.editor.poll_disk() {
            state.window.request_redraw();
        }
        if state.schedule.takes_frame(now) {
            state.window.request_redraw();
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(state.schedule.next()));
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: EditorError) {
        self.error = Some(match &mut self.state {
            Some(state) => {
                let cause = Message::of(|language| error.text(language));
                stopped(cause, &mut state.bench.editor)
            }
            None => error,
        });
        event_loop.exit();
    }

    /// Runs a callback. After a panic in it, the editor ends in order: winit would
    /// go on for a while, and what was not saved would be lost.
    fn guard(&mut self, event_loop: &ActiveEventLoop, work: impl FnOnce(&mut Self)) {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| work(self))) {
            self.error = Some(self.after_panic(&*panic));
            event_loop.exit();
        }
    }

    fn after_panic(&mut self, panic: &(dyn Any + Send)) -> EditorError {
        let cause = broken(panic);
        let Some(mut state) = self.state.take() else {
            return EditorError::Scene(cause);
        };
        let error = stopped(cause, &mut state.bench.editor);
        // What broke could break again while it is dropped. The process ends now.
        mem::forget(state);
        error
    }
}

/// The end of the editor, after trying to keep what was not saved.
fn stopped(cause: Message, editor: &mut Editor) -> EditorError {
    let kept = recover(editor);
    let kept = Message::of(|language| texts::recovered(language, kept.as_ref()));
    EditorError::Stopped { cause, kept }
}

impl State {
    fn new(
        event_loop: &ActiveEventLoop,
        editor: Editor,
        active: bool,
        proxy: EventLoopProxy<Woken>,
    ) -> Result<Self, EditorError> {
        let title = title(&editor);
        let mut size = LogicalSize::new(SIZE.0, SIZE.1);
        if let Some(monitor) = event_loop.primary_monitor() {
            let screen = monitor.size().to_logical::<f64>(monitor.scale_factor());
            size.width = size.width.min(screen.width * 0.9);
            size.height = size.height.min(screen.height * 0.85);
        }
        let attributes = Window::default_attributes()
            .with_title(&title)
            .with_window_icon(Icon::from_rgba(ICON.to_vec(), ICON_SIDE, ICON_SIDE).ok())
            .with_active(active)
            .with_inner_size(size)
            .with_min_inner_size(LogicalSize::new(SMALLEST.0, SMALLEST.1));
        let window = event_loop.create_window(attributes);
        let window = Arc::new(window.map_err(EngineError::from)?);
        let physical = window.inner_size();
        let (gpu, mut surface) = Gpu::for_window(
            event_loop.owned_display_handle(),
            Arc::clone(&window),
            (physical.width, physical.height),
        )?;
        // What is dragged is right under the mouse, where a delay is seen.
        surface.set_latency(&gpu, 1);
        let mut bench = Workbench::new(&gpu, surface.format(), editor);
        let mut egui = egui_winit::State::new(
            bench.context().clone(),
            ViewportId::ROOT,
            &event_loop.owned_display_handle(),
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(gpu.device().limits().max_texture_dimension_2d as usize),
        );
        let focused = window.has_focus();
        egui.egui_input_mut().focused = focused;
        let jobs = Jobs::new(move || {
            // It only fails when the loop is over.
            let _ = proxy.send_event(Woken);
        });
        if jobs.can_update() {
            clean_up();
            bench.editor.look_quietly_for_update();
        }
        window.request_redraw();
        Ok(Self {
            surface,
            bench,
            egui,
            gpu,
            window,
            jobs,
            schedule: Schedule::new(Instant::now()),
            title,
            minimized: physical.width == 0 || physical.height == 0,
            focused,
            looking: false,
            held: Vec::new(),
            pointer: Pos2::ZERO,
        })
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) -> Result<(), EditorError> {
        if self.minimized {
            return Ok(());
        }
        let input = self.egui.take_egui_input(&self.window);
        let mut update = self.bench.update(&self.gpu, input)?;
        self.look(update.look && self.focused);
        if self.looking {
            // Or egui would show it again when it changes the icon.
            update.platform.cursor_icon = CursorIcon::None;
        }
        self.egui
            .handle_platform_output(&self.window, update.platform);
        self.serve(event_loop);

        let (gpu, bench, window) = (&self.gpu, &mut self.bench, &self.window);
        let drawn = self.surface.draw_with(
            gpu,
            |target, size| bench.paint(gpu, target, size),
            || window.pre_present_notify(),
        )?;
        let after = drawn.then_some(update.repaint_after);
        self.schedule.drawn(Instant::now(), after);
        Ok(())
    }

    /// Does what the editor requests from the window.
    fn serve(&mut self, event_loop: &ActiveEventLoop) {
        if self.jobs.serve(&mut self.bench.editor) {
            event_loop.exit();
        }
        let title = title(&self.bench.editor);
        if title != self.title {
            self.window.set_title(&title);
            self.title = title;
        }
    }

    fn close(&mut self, event_loop: &ActiveEventLoop) {
        self.bench.editor.perform(Edit::Close { discard: false });
        self.serve(event_loop);
        if !event_loop.exiting() {
            // There is a question, or something refused, to be seen.
            self.window.set_minimized(false);
            self.window.request_redraw();
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        let was_minimized = self.minimized;
        self.minimized = width == 0 || height == 0;
        self.surface.resize(&self.gpu, width, height);
        if !self.minimized {
            if was_minimized {
                self.schedule.poll = Instant::now();
            }
            self.window.request_redraw();
        }
    }

    fn look(&mut self, looking: bool) {
        if looking == self.looking {
            return;
        }
        self.looking = looking;
        let window = &self.window;
        let done = if looking {
            // Not every platform can lock the cursor in place.
            window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
        } else {
            window.set_cursor_grab(CursorGrabMode::None)
        };
        if let Err(error) = done {
            tracing::warn!("could not change how the cursor is held: {error}");
        }
        window.set_cursor_visible(!looking);
    }

    /// The release of what is down may go to another window.
    fn lose_focus(&mut self) {
        self.look(false);
        let events = &mut self.egui.egui_input_mut().events;
        events.extend(release(&mut self.held, self.pointer));
    }

    fn button(&mut self, button: MouseButton, state: ElementState) {
        let button = match button {
            MouseButton::Left => PointerButton::Primary,
            MouseButton::Right => PointerButton::Secondary,
            MouseButton::Middle => PointerButton::Middle,
            _ => return,
        };
        self.held.retain(|&held| held != button);
        if state.is_pressed() {
            self.held.push(button);
        }
    }
}

impl ApplicationHandler<Woken> for Runner<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.guard(event_loop, |runner| runner.open(event_loop));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, Woken: Woken) {
        self.guard(event_loop, |runner| {
            if let Some(state) = &mut runner.state {
                state.jobs.collect(&mut state.bench.editor);
                // A minimized window draws no frame, and has to close too.
                state.serve(event_loop);
                state.window.request_redraw();
            }
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        self.guard(event_loop, |runner| runner.happened(event_loop, event));
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event
            && let Some(state) = &mut self.state
            && state.looking
        {
            let moved = Event::MouseMoved(egui::vec2(x as f32, y as f32));
            state.egui.egui_input_mut().events.push(moved);
            state.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.guard(event_loop, |runner| runner.rest(event_loop));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Freed while the event loop, which owns the display, is still alive.
        self.state = None;
    }
}

/// When to wake up if nothing happens.
struct Schedule {
    frame: Option<Instant>,
    poll: Instant,
    /// Frames that the window did not receive, in a row.
    missed: u32,
}

impl Schedule {
    fn new(now: Instant) -> Self {
        Self {
            frame: None,
            poll: now + POLL,
            missed: 0,
        }
    }

    /// `after` is when the next frame is wanted, or `None` if the window could
    /// not receive this one.
    fn drawn(&mut self, now: Instant, after: Option<Duration>) {
        self.frame = match after {
            Some(after) => {
                self.missed = 0;
                // "Never" is more than an `Instant` can take.
                now.checked_add(after)
            }
            None => {
                let wait = RETRY * (1 << self.missed.min(MOST_DOUBLINGS));
                self.missed += 1;
                Some(now + wait)
            }
        };
    }

    fn takes_frame(&mut self, now: Instant) -> bool {
        self.frame.take_if(|at| *at <= now).is_some()
    }

    fn takes_poll(&mut self, now: Instant) -> bool {
        let due = self.poll <= now;
        if due {
            self.poll = now + POLL;
        }
        due
    }

    fn next(&self) -> Instant {
        self.frame.map_or(self.poll, |frame| frame.min(self.poll))
    }
}

/// Lets go of every button.
fn release(held: &mut Vec<PointerButton>, pos: Pos2) -> impl Iterator<Item = Event> {
    held.drain(..).map(move |button| Event::PointerButton {
        pos,
        button,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    })
}

fn title(editor: &Editor) -> String {
    texts::window_title(
        editor.language,
        editor.document().path(),
        editor.has_unsaved(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_sleeps_until_the_next_look_at_the_disk() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        schedule.drawn(start, Some(Duration::MAX));
        assert_eq!(schedule.next(), start + POLL);
        let half = Duration::from_millis(500);
        schedule.drawn(start, Some(half));
        assert_eq!(schedule.next(), start + half);
        assert!(!schedule.takes_frame(start) && !schedule.takes_poll(start));
        assert!(schedule.takes_frame(start + half));
        assert!(!schedule.takes_frame(start + half));
        assert!(schedule.takes_poll(start + POLL));
        assert_eq!(schedule.next(), start + POLL * 2);
    }

    #[test]
    fn a_window_that_takes_no_frames_is_asked_less_and_less() {
        let now = Instant::now();
        let mut schedule = Schedule::new(now);
        let mut wait = || {
            schedule.drawn(now, None);
            schedule.frame.unwrap() - now
        };
        let waits: Vec<Duration> = (0..50).map(|_| wait()).collect();
        assert_eq!(waits[..3], [RETRY, RETRY * 2, RETRY * 4]);
        assert_eq!(waits[49], RETRY * 32);
        schedule.drawn(now, Some(Duration::ZERO));
        schedule.drawn(now, None);
        assert_eq!(schedule.frame, Some(now + RETRY));
    }

    #[test]
    fn buttons_are_released_once() {
        let mut held = vec![PointerButton::Primary, PointerButton::Secondary];
        let at = pos2(3.0, 4.0);
        let released: Vec<Event> = release(&mut held, at).collect();
        assert!(held.is_empty());
        assert!(matches!(
            released[..],
            [
                Event::PointerButton { button: PointerButton::Primary, pressed: false, pos, .. },
                Event::PointerButton { button: PointerButton::Secondary, pressed: false, .. },
            ] if pos == at
        ));
    }
}
