//! The visual editor of scenes.
//!
//! [`Editor`] holds everything that is being edited and changes only through
//! [`Editor::perform`]. It knows no window and no widget, so whatever a person
//! does can also be done by a test. [`Interface`] shows it, [`Workbench`] draws
//! both on any target, and [`Harness`] uses all of it without a window.

mod gizmo;
mod headless;
mod paint;
pub mod pt;
mod state;
mod ui;
mod view;

pub use gizmo::{Drag, Gizmo, Handle, Snap, Tool, Turns};
pub use headless::Harness;
pub use paint::{EditorError, Update, Workbench};
pub use state::{
    Answer, Colliders, Draft, Edit, Editor, Level, Notice, Options, Outline, Question, Request,
    Template, Version,
};
pub use ui::{Interface, Mark, Marks, Picture, UiOutput};
pub use view::View;
