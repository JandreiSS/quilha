//! Moving and turning the selection with the keyboard.
//!
//! What a key does while it is held depends on how long that is and not on how
//! many frames there were, nor on how the system repeats keys.

use egui::{Event, Key, Modifiers, Ui};
use quilha_engine::glam::DVec3;

use super::handles::Base;
use crate::gizmo::Frame;
use crate::state::{Edit, Editor};
use crate::texts::{Text, label};

const KEYS: [Key; 6] = [
    Key::ArrowLeft,
    Key::ArrowRight,
    Key::ArrowUp,
    Key::ArrowDown,
    Key::PageUp,
    Key::PageDown,
];
/// Seconds that a key is held before it repeats.
const DELAY: f64 = 0.3;
/// Steps per second after that.
const RATE: f64 = 25.0;
/// Seconds without a key that end a sequence, which is one step to undo.
const PAUSE: f64 = 0.8;
/// Seconds that a frame counts for at most. The editor may have been stopped.
const LONGEST: f64 = 0.1;

#[derive(Default)]
pub struct Nudge {
    /// For how long each key is down.
    held: [Option<f64>; 6],
    run: Option<Run>,
}

/// A sequence of keys.
struct Run {
    base: Base,
    /// Before the first key, and before the last change of what it turns around.
    start: Frame,
    turned: Frame,
    /// Meters of the world.
    moved: DVec3,
    /// Degrees around an axis.
    turn: Option<(usize, f64)>,
    /// When the last key was down.
    last: f64,
}

impl Nudge {
    /// Leaves what was done as one step to undo.
    pub fn settle(&mut self, editor: &mut Editor) {
        self.held = [None; 6];
        if let Some(run) = self.run.take()
            && run.base.holds(editor)
            && run.base.has_changed()
        {
            editor.perform(Edit::Commit);
        }
    }

    /// Goes on with the keys that are down. `listens` tells whether they are for
    /// this. Returns whether Esc was.
    pub fn update(&mut self, ui: &Ui, editor: &mut Editor, listens: bool) -> bool {
        if self.run.as_ref().is_some_and(|run| !run.base.holds(editor)) {
            // Someone else took it from here. What the keys that are still down
            // were for is over.
            if let Some(run) = self.run.take() {
                run.base.cancel(editor);
            }
            self.held = [None; 6];
        }
        if !listens || editor.selection().is_none() {
            self.settle(editor);
            return false;
        }
        if self.run.is_some() && ui.input(|input| input.key_pressed(Key::Escape)) {
            if let Some(run) = self.run.take() {
                run.base.cancel(editor);
            }
            // They count again when they are pressed again.
            self.held = [None; 6];
            return true;
        }
        let (now, modifiers, steps) = ui.input(|input| {
            let dt = f64::from(input.unstable_dt).min(LONGEST);
            let steps = std::array::from_fn(|index| {
                let key = KEYS[index];
                let presses = input.events.iter().filter(|event| {
                    matches!(event, Event::Key { key: pressed, pressed: true, repeat: false, .. }
                        if *pressed == key)
                });
                self.steps(index, presses.count(), input.key_down(key), dt)
            });
            (input.time, input.modifiers, steps)
        });
        if steps != [0; 6] {
            self.step(editor, modifiers, steps, now);
        }
        let down = self.held.iter().any(Option::is_some);
        if down {
            ui.ctx().request_repaint();
        }
        let Some(run) = &mut self.run else {
            return false;
        };
        if down {
            run.last = now;
        } else if now - run.last >= PAUSE {
            self.settle(editor);
        } else {
            let rest = std::time::Duration::from_secs_f64(run.last + PAUSE - now);
            ui.ctx().request_repaint_after(rest);
        }
        false
    }

    /// How many a key gives in this frame.
    fn steps(&mut self, index: usize, presses: usize, down: bool, dt: f64) -> u32 {
        let count = |held: f64| {
            // A little more, for the first one to come right at the end of it.
            let after = held - DELAY + 1e-9;
            if after < 0.0 {
                0
            } else {
                1 + (after * RATE) as u32
            }
        };
        let held = &mut self.held[index];
        if presses > 0 {
            *held = down.then_some(0.0);
            return presses as u32;
        }
        match held {
            Some(time) if down => {
                let before = count(*time);
                *time += dt;
                count(*time) - before
            }
            _ => {
                *held = None;
                0
            }
        }
    }

    fn step(&mut self, editor: &mut Editor, keys: Modifiers, steps: [u32; 6], now: f64) {
        if self.run.is_none() {
            // What is still in the hands of another field is a step of its own.
            if editor.draft().is_some() || editor.typed().is_some() {
                editor.perform(Edit::Commit);
            }
            let start = editor.frame_of_selection().zip(Base::of(editor));
            self.run = start.map(|(start, base)| Run {
                base,
                turned: start.clone(),
                start,
                moved: DVec3::ZERO,
                turn: None,
                last: now,
            });
        }
        let Some(run) = &mut self.run else {
            return;
        };
        let [left, right, up, down, page_up, page_down] = steps.map(f64::from);
        let flat = run.start.is_flat();
        let (across, away, above) = (right - left, up - down, page_up - page_down);
        let size = |plain: f64, more: f64, less: f64| match keys {
            keys if keys.command => less,
            keys if keys.shift => more,
            _ => plain,
        };
        if keys.alt {
            // As with the arcs: Y goes with the arrows to the sides, X with the
            // others.
            let size = size(5.0, 45.0, 1.0);
            // In a 2D scene only Z turns, and the arrows to the sides turn it
            // too: left is counterclockwise.
            let turns = if flat {
                [(2, above), (2, -across), (0, 0.0)]
            } else {
                [(1, across), (0, -away), (2, above)]
            };
            for (axis, steps) in turns {
                if steps != 0.0 && run.start.turns(axis) {
                    run.turn(axis, steps * size);
                }
            }
        } else {
            let size = size(0.01, 0.1, 0.001);
            run.moved += if flat {
                DVec3::new(across, away, 0.0) * size
            } else {
                let to_right = nearest(editor.view.camera.right().as_dvec3());
                let ahead = DVec3::Y.cross(to_right);
                (to_right * across + ahead * away + DVec3::Y * above) * size
            };
        }
        let mut transform = run.turned.transform().clone();
        if let Some((axis, degrees)) = run.turn {
            transform.rotation = run.turned.turned(axis, degrees).0.rotation;
        }
        transform.position = run.start.moved(run.moved).position;
        run.base.show(editor, &transform);
    }

    /// What the sequence did so far.
    pub fn told(&self) -> Option<(Text, String)> {
        let run = self.run.as_ref()?;
        if let Some((axis, degrees)) = run.turn {
            return Some((
                label::TURNS[axis],
                format!("{:+}°", (degrees * 1e4).round() / 1e4),
            ));
        }
        let moved = run.moved.to_array().into_iter().zip(["X", "Y", "Z"]);
        let moved = moved.map(|(by, axis)| (axis, (by * 1000.0).round() / 1000.0));
        let moved = moved.filter(|(_, by)| *by != 0.0);
        let moved: Vec<String> = moved.map(|(axis, by)| format!("{axis} {by:+.3}")).collect();
        let value = if moved.is_empty() {
            "0 m".to_owned()
        } else {
            format!("{} m", moved.join("   "))
        };
        Some((label::MOVE, value))
    }
}

impl Run {
    fn turn(&mut self, axis: usize, degrees: f64) {
        let sum = match self.turn {
            Some((last, sum)) if last == axis => sum,
            Some((last, sum)) => {
                let (turned, _) = self.turned.turned(last, sum);
                self.turned = self.turned.with(&turned);
                0.0
            }
            None => 0.0,
        };
        // Up to a limit, and not past it: the way back starts at once.
        let (_, sum) = self.turned.turned(axis, sum + degrees);
        self.turn = Some((axis, sum));
    }
}

/// The horizontal axis of the world closest to a way.
fn nearest(way: DVec3) -> DVec3 {
    if way.x.abs() >= way.z.abs() {
        DVec3::X * way.x.signum()
    } else {
        DVec3::Z * way.z.signum()
    }
}
