//! The visual editor of scenes.
//!
//! [`Editor`] holds everything that is being edited and changes only through
//! [`Editor::perform`]. It knows no window and no widget, so whatever a person
//! does can also be done by a test. [`Interface`] shows it, [`Workbench`] draws
//! both on any target, [`Jobs`] does what takes long, and [`open_window`] puts it all
//! in a window. [`Harness`] uses it without one.

mod film;
mod flat;
mod gizmo;
mod headless;
mod home;
mod jobs;
mod packs;
mod paint;
mod play;
mod prefs;
mod recover;
mod state;
pub mod texts;
mod thumbnails;
mod ui;
mod update;
mod view;
mod window;

pub use gizmo::{
    Axes, Drag, Form, Frame, Gizmo, Handle, Manner, Part, Pulled, Ring, Snap, Subject, Turns,
};
pub use headless::Harness;
pub use home::{default_home, prepare_home};
pub use jobs::Jobs;
pub use packs::{PACKS, Pack};
pub use paint::{EditorError, Update, Workbench};
pub use play::{Playing, last_words, play};
pub use prefs::{PanelSizes, Preferences, Store};
pub use recover::recover;
pub use state::{
    Answer, Colliders, Draft, Edit, Editor, Level, Notice, OpenMaterial, Options, Outline,
    Question, Request, Template, TextPlace, Typed, Updating, Use, UsedMaterial, Version,
};
pub use texts::{Language, Message, Text};
pub use thumbnails::user_cache;
pub use ui::{Interface, Mark, Marks, Picture, UiOutput};
pub use update::{Installed, Number, RELEASES, Release, Source};
pub use view::View;
pub use window::{SMALLEST, open_window};
