//! The editor without a window: a test or a command does what a person would,
//! by the names of the controls, and looks at the result.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use quilha_engine::Project;
use quilha_engine::render::{Gpu, OffscreenTarget, RgbaImage};

use crate::paint::{EditorError, Workbench};
use crate::state::{Edit, Editor};
use crate::ui;

const STEP: f64 = 1.0 / 60.0;
/// Seconds between two clicks, for them not to count as a double one.
const APART: f64 = 1.0;
/// Seconds of the clock that [`Harness::settle`] waits.
const LONGEST: u64 = 120;

/// An editor with invented input and time, which goes on 1/60 s per frame
/// unless it is given another [`Harness::pace`].
pub struct Harness {
    gpu: Gpu,
    bench: Workbench,
    size: (u32, u32),
    time: f64,
    /// Seconds between two frames.
    step: f64,
    look: bool,
    rest: Duration,
    modifiers: Modifiers,
    /// On the window, until the next frame.
    dropped: Vec<egui::DroppedFileHandle>,
}

/// A file from outside of the window.
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

impl Harness {
    /// `project` is a folder, and `scene` a path from it. A scene that does not
    /// open is told by [`Editor::notices`], as to a person.
    pub fn open(
        project: &Path,
        scene: Option<&str>,
        size: (u32, u32),
    ) -> Result<Self, EditorError> {
        let gpu = Gpu::headless()?;
        let mut editor = Editor::new(Project::open(project)?);
        if let Some(scene) = scene {
            editor.perform(Edit::Open {
                path: scene.to_owned(),
                discard: false,
            });
        }
        let bench = Workbench::new(&gpu, OffscreenTarget::FORMAT, editor);
        let mut harness = Self {
            gpu,
            bench,
            size,
            time: 0.0,
            step: STEP,
            look: false,
            rest: Duration::ZERO,
            modifiers: Modifiers::NONE,
            dropped: Vec::new(),
        };
        // The panels find their places in the first ones.
        for _ in 0..3 {
            harness.frame(Vec::new())?;
        }
        Ok(harness)
    }

    pub fn editor(&self) -> &Editor {
        &self.bench.editor
    }

    pub fn editor_mut(&mut self) -> &mut Editor {
        &mut self.bench.editor
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    pub fn bench(&self) -> &Workbench {
        &self.bench
    }

    /// Looks as in the window: the letters of the system and pictures of the files,
    /// which are not kept.
    pub fn dress(&mut self) -> Result<(), EditorError> {
        self.bench.use_system_fonts();
        self.bench.draw_thumbnails(None);
        for _ in 0..3 {
            self.frame(Vec::new())?;
        }
        Ok(())
    }

    /// The scenes that were open before, by their whole paths.
    pub fn set_recent(&mut self, paths: &[String]) {
        self.bench.set_recent(paths);
    }

    /// Whether the window would be holding the mouse.
    pub fn is_looking(&self) -> bool {
        self.look
    }

    /// How long the window would sleep after the last frame, if nothing happens.
    pub fn rest(&self) -> Duration {
        self.rest
    }

    /// One frame with what happened since the last.
    pub fn frame(&mut self, events: Vec<Event>) -> Result<(), EditorError> {
        // In points, as the window tells it.
        let zoom = self.bench.context().zoom_factor();
        let (width, height) = (self.size.0 as f32 / zoom, self.size.1 as f32 / zoom);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
            time: Some(self.time),
            predicted_dt: self.step as f32,
            events,
            focused: true,
            dropped_files: std::mem::take(&mut self.dropped),
            ..RawInput::default()
        };
        self.time += self.step;
        let update = self.bench.update(&self.gpu, input)?;
        self.look = update.look;
        self.rest = update.repaint_after;
        Ok(())
    }

    /// Where a control is, after opening the menu or the tab it is in and scrolling
    /// to it.
    pub fn find(&mut self, mark: &str) -> Result<Rect, EditorError> {
        if self.bench.marks().get(mark).is_none()
            && let Some(way) = ui::way_to(mark)
        {
            // Else the error is about what was asked for.
            if self.click(&way).is_ok() {
                self.frame(Vec::new())?;
            }
        }
        let seen = |harness: &Self| {
            let mark = harness.bench.marks().get(mark)?;
            // All of it, or as much as there is room for.
            let shown = mark.visible.height() >= mark.rect.height().min(12.0);
            (shown && mark.visible.width() > 0.0).then_some(*mark)
        };
        if seen(self).is_none() {
            self.bench.reveal(mark);
            for _ in 0..3 {
                self.frame(Vec::new())?;
            }
        }
        let Some(found) = seen(self) else {
            let marks = self.bench.marks();
            if marks.get(mark).is_some() {
                return Err(EditorError::Hidden(mark.to_owned()));
            }
            let start = mark.rsplit_once('/').map_or(mark, |(start, _)| start);
            let names = marks.names().chain(ui::BEHIND);
            let close = names.filter(|name| name.starts_with(start));
            let close: Vec<&str> = close.take(12).collect();
            return Err(EditorError::NoMark {
                name: mark.to_owned(),
                close: close.join(", "),
            });
        };
        if !found.enabled {
            return Err(EditorError::Disabled(mark.to_owned()));
        }
        Ok(found.visible)
    }

    pub fn click(&mut self, mark: &str) -> Result<(), EditorError> {
        let at = self.find(mark)?.center();
        self.click_at(at, PointerButton::Primary, 1)
    }

    pub fn double_click(&mut self, mark: &str) -> Result<(), EditorError> {
        let at = self.find(mark)?.center();
        self.click_at(at, PointerButton::Primary, 2)
    }

    pub fn right_click(&mut self, mark: &str) -> Result<(), EditorError> {
        let at = self.find(mark)?.center();
        self.click_at(at, PointerButton::Secondary, 1)
    }

    pub fn click_at(
        &mut self,
        at: Pos2,
        button: PointerButton,
        times: u32,
    ) -> Result<(), EditorError> {
        self.time += APART;
        self.frame(vec![Event::PointerMoved(at)])?;
        for _ in 0..times {
            self.button(at, button, true)?;
            self.button(at, button, false)?;
        }
        self.frame(Vec::new())
    }

    /// Presses or lets go of a button of the mouse.
    pub fn button(
        &mut self,
        pos: Pos2,
        button: PointerButton,
        pressed: bool,
    ) -> Result<(), EditorError> {
        let modifiers = self.modifiers;
        self.frame(vec![Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        }])
    }

    /// Goes from one point to the other with the left button down.
    pub fn drag(&mut self, from: Pos2, to: Pos2, steps: u32) -> Result<(), EditorError> {
        self.time += APART;
        self.frame(vec![Event::PointerMoved(from)])?;
        self.button(from, PointerButton::Primary, true)?;
        self.slide(from, to, steps)?;
        self.button(to, PointerButton::Primary, false)?;
        self.frame(Vec::new())
    }

    /// Moves the mouse in a line, whatever buttons are down.
    pub fn slide(&mut self, from: Pos2, to: Pos2, steps: u32) -> Result<(), EditorError> {
        for step in 1..=steps {
            let at = from.lerp(to, step as f32 / steps as f32);
            self.frame(vec![Event::PointerMoved(at)])?;
        }
        Ok(())
    }

    /// Drops a file of the computer on the window.
    pub fn drop_file(&mut self, path: &Path) -> Result<(), EditorError> {
        self.dropped.push(Arc::new(Dropped(path.to_owned())));
        self.frame(Vec::new())?;
        self.frame(Vec::new())
    }

    /// From the middle of a control to the middle of another.
    pub fn drag_to(&mut self, from: &str, to: &str) -> Result<(), EditorError> {
        let from = self.find(from)?.center();
        let to = self.find(to)?.center();
        self.drag(from, to, 8)
    }

    /// Clicks a field, types over what it has and presses Enter.
    pub fn type_into(&mut self, mark: &str, text: &str) -> Result<(), EditorError> {
        self.click(mark)?;
        self.press(Key::A, Modifiers::COMMAND)?;
        self.write(text)?;
        self.press(Key::Enter, Modifiers::NONE)
    }

    /// Types in the field that has the focus, one character per frame.
    pub fn write(&mut self, text: &str) -> Result<(), EditorError> {
        for letter in text.chars() {
            self.frame(vec![Event::Text(letter.to_string())])?;
        }
        Ok(())
    }

    /// Presses and lets go of a key.
    pub fn press(&mut self, key: Key, modifiers: Modifiers) -> Result<(), EditorError> {
        self.key(key, modifiers, true)?;
        self.key(key, modifiers, false)?;
        self.frame(Vec::new())
    }

    /// Presses a key and leaves it down, or lets it go.
    pub fn key(
        &mut self,
        key: Key,
        modifiers: Modifiers,
        pressed: bool,
    ) -> Result<(), EditorError> {
        self.hold(if pressed { modifiers } else { Modifiers::NONE });
        self.frame(vec![
            Event::ModifiersChanged(self.modifiers),
            Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            },
        ])
    }

    /// The Ctrl, Shift and Alt that go with the mouse from now on.
    pub fn hold(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
    }

    /// Goes on until the models are loaded and the picture is still.
    pub fn settle(&mut self) -> Result<(), EditorError> {
        let start = Instant::now();
        loop {
            self.frame(Vec::new())?;
            let reading = self.bench.is_reading();
            if !self.bench.is_busy() && !self.bench.is_drawing_thumbnails() && !reading {
                // What was just drawn is shown in the next frame.
                return self.frame(Vec::new());
            }
            if start.elapsed() > Duration::from_secs(LONGEST) {
                return Err(EditorError::Restless(LONGEST));
            }
            if self.bench.editor.is_loading() || self.bench.is_drawing_thumbnails() || reading {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// What the window would show now, always the same after the same steps and a
    /// [`Self::settle`].
    pub fn image(&mut self) -> Result<RgbaImage, EditorError> {
        self.bench.draw_still(&self.gpu)?;
        let target = OffscreenTarget::new(&self.gpu, self.size.0, self.size.1)?;
        self.paint(&target)?;
        Ok(target.read_image(&self.gpu)?)
    }

    /// Paints what the last frame left, as the window does after each one.
    pub fn paint(&mut self, target: &OffscreenTarget) -> Result<(), EditorError> {
        let (gpu, bench) = (&self.gpu, &mut self.bench);
        Ok(target.draw_with(gpu, |view, size| bench.paint(gpu, view, size))?)
    }

    /// The picture of the scene, without the interface.
    pub fn scene_image(&self) -> Result<Option<RgbaImage>, EditorError> {
        let target = self.bench.scene_target();
        let image = target.map(|target| target.read_image(&self.gpu));
        Ok(image.transpose()?)
    }

    /// Takes the mouse away, so that nothing is lit under it.
    pub fn leave(&mut self) -> Result<(), EditorError> {
        self.frame(vec![
            Event::PointerMoved(pos2(-10.0, -10.0)),
            Event::PointerGone,
        ])
    }

    /// How many frames there are in a second from now on.
    pub fn pace(&mut self, frames: f64) {
        self.step = frames.recip();
    }

    /// Changes the size of the window.
    pub fn resize(&mut self, size: (u32, u32)) {
        self.size = size;
    }
}
