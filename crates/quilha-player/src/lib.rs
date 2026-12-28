//! A packaged game: the `game.ron` beside the program, what playing it does and
//! what is told when it cannot.
//!
//! Everything is found from the folder of the program, never from the folder of
//! the process. What the player reads about an error is in Portuguese.

mod fatal;
mod manifest;
mod play;

pub use fatal::{ERROR_FILE, report_fatal, writable_place};
pub use manifest::{DATA_FOLDER, MANIFEST_FILE, Manifest, check_name};
pub use play::{LOG_FILE, PlayerError, execute, is_headless, open_with_notepad};
