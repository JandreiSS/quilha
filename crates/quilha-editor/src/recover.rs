//! Keeps what was not saved when the editor has to stop.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use crate::state::{Edit, Editor};

/// More than anyone would leave behind.
const MOST: u32 = 1000;

/// Writes the scene to a new file next to its own, or in the temporary folder if
/// that fails. Returns `None` if leaving would lose nothing, and what could not
/// be written as the error.
pub fn recover(editor: &mut Editor) -> Option<Result<PathBuf, String>> {
    if !editor.has_unsaved() {
        return None;
    }
    // It may be what broke. The document is whole without it.
    let _ = catch_unwind(AssertUnwindSafe(|| editor.perform(Edit::Commit)));
    if let Some(typed) = editor.typed() {
        tracing::warn!(
            "the text {:?}, typed in {}, was refused and is not in it",
            typed.text,
            typed.entity
        );
    }
    let document = editor.document();
    let text = match document.to_ron() {
        Ok(text) => text,
        Err(errors) => return Some(Err(crate::pt::errors(&errors))),
    };
    let nameless = || editor.project().writable("cena.ron", "ron");
    let own = match document.path() {
        Some(path) => path.to_owned(),
        None => nameless().unwrap_or_else(|_| "cena.ron".into()),
    };
    let name = own.file_name().unwrap_or("cena.ron".as_ref());
    let elsewhere = std::env::temp_dir().join(name);
    let saved = write_beside(&own, &text).or_else(|first| {
        tracing::warn!("could not write next to {}: {first}", own.display());
        write_beside(&elsewhere, &text)
    });
    Some(saved.map_err(|error| error.to_string()))
}

/// `sala.ron` goes to `sala.recuperada.ron`, or to `sala.recuperada-2.ron` and
/// so on: nothing is replaced.
fn write_beside(scene: &Path, text: &str) -> io::Result<PathBuf> {
    let stem = scene.file_stem().unwrap_or_default().to_string_lossy();
    for number in 1..=MOST {
        let name = match number {
            1 => format!("{stem}.recuperada.ron"),
            _ => format!("{stem}.recuperada-{number}.ron"),
        };
        let path = scene.with_file_name(name);
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        return Ok(path);
    }
    Err(io::ErrorKind::AlreadyExists.into())
}
