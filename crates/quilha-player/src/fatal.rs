//! What is left for the player when the game cannot go on.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const ERROR_FILE: &str = "erro.txt";

/// Creates `name` in the folder of the program or, if that one cannot be written
/// to, in the folder of temporary files.
pub fn writable_place(folder: &Path, name: &str) -> Option<(PathBuf, File)> {
    let beside = folder.join(name);
    let spare = std::env::temp_dir().join(format!("quilha-{name}"));
    [beside, spare]
        .into_iter()
        .find_map(|path| File::create(&path).ok().map(|file| (path, file)))
}

/// Tells why the game stopped: on stderr and, with a window, in `erro.txt`.
/// `open` shows that file, and is only called if there is no console to read
/// stderr in. A `headless` run has neither.
pub fn report_fatal(
    folder: &Path,
    cause: &str,
    advice: &str,
    headless: bool,
    console: bool,
    open: &mut dyn FnMut(&Path),
) {
    tracing::error!("{cause}");
    // Without a console there is nowhere to fail to.
    let _ = writeln!(std::io::stderr(), "erro: {cause}\n{advice}");
    if headless {
        return;
    }
    let Some((path, mut file)) = writable_place(folder, ERROR_FILE) else {
        return;
    };
    // The mark of UTF-8, for old versions of Notepad.
    let mut text = format!(
        "\u{feff}O jogo não conseguiu continuar.\n\nCausa: {cause}\n\nO que tentar: {advice}\n"
    );
    if cfg!(windows) {
        text = text.replace('\n', "\r\n");
    }
    if let Err(error) = file.write_all(text.as_bytes()) {
        let _ = fs::remove_file(&path);
        tracing::error!("could not write {ERROR_FILE}: {error}");
        return;
    }
    drop(file);
    if !console {
        open(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_written_with_a_window_and_opened_without_a_console() {
        let folder = std::env::temp_dir().join(format!("quilha-fatal-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(ERROR_FILE);
        for (headless, console, written, opened) in [
            (false, false, true, true),
            (false, true, true, false),
            (true, false, false, false),
        ] {
            let _ = fs::remove_file(&file);
            let mut shown = Vec::new();
            report_fatal(
                &folder,
                "a causa",
                "o remédio",
                headless,
                console,
                &mut |path| shown.push(path.to_owned()),
            );
            assert_eq!(file.exists(), written, "{headless} {console}");
            assert_eq!(shown.len(), usize::from(opened), "{headless} {console}");
            if written {
                let text = fs::read_to_string(&file).unwrap();
                assert!(text.contains("Causa: a causa") && text.contains("o remédio"));
            }
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_folder_that_takes_no_file_sends_it_to_the_temporary_one() {
        let missing = Path::new("this folder does not exist").join("at all");
        let name = format!("place-{}.txt", std::process::id());
        let (path, _) = writable_place(&missing, &name).unwrap();
        assert!(path.starts_with(std::env::temp_dir()), "{}", path.display());
        fs::remove_file(path).unwrap();
    }
}
