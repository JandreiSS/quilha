//! The visual editor of scenes.
//!
//! [`Editor`] holds everything that is being edited and changes only through
//! [`Editor::perform`]. It knows no window and no widget, so whatever a person
//! does can also be done by a test.

mod gizmo;
pub mod pt;
mod state;
mod view;

pub use gizmo::{Drag, Gizmo, Handle, Snap, Tool, Turns};
pub use state::{
    Answer, Colliders, Draft, Edit, Editor, Level, Notice, Options, Outline, Question, Request,
    Template, Version,
};
pub use view::View;
