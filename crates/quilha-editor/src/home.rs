//! The folder of projects of who installed the editor, with the demos to start
//! from.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const DEMOS: &str = "demos";

/// For when the installer did not choose one: `Quilha` in the folder of the user.
pub fn default_home() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join("Quilha"))
}

/// Makes `home` and, if it has no `demos`, copies them from `installed`, the
/// folder of the program. What is already there is of the user and stays.
pub fn prepare_home(home: &Path, installed: &Path) -> io::Result<()> {
    fs::create_dir_all(home)?;
    let from = installed.join(DEMOS);
    let to = home.join(DEMOS);
    if to.exists() || !from.is_dir() {
        return Ok(());
    }
    // Aside, so that half of a copy is never taken for a whole one.
    let aside = home.join(format!("{DEMOS}.{}.tmp", std::process::id()));
    let copied = copy(&from, &aside).and_then(|()| fs::rename(&aside, &to));
    if copied.is_err() {
        // The first error is the one worth telling.
        let _ = fs::remove_dir_all(&aside);
    }
    copied
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &to)?;
        } else {
            // Not `fs::copy`: from a read-only place, the copy would be read-only.
            fs::write(&to, fs::read(entry.path())?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demos_are_copied_once_and_what_is_of_the_user_stays() {
        let folder = std::env::temp_dir().join(format!("quilha-home-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let (home, installed) = (folder.join("documents/Quilha"), folder.join("program"));
        let scene = Path::new("demos/a/scenes/a.ron");
        fs::create_dir_all(installed.join(scene).parent().unwrap()).unwrap();
        fs::write(installed.join(scene), "new").unwrap();

        prepare_home(&home, &installed).unwrap();
        assert_eq!(fs::read_to_string(home.join(scene)).unwrap(), "new");
        assert_eq!(fs::read_dir(&home).unwrap().count(), 1);

        fs::write(home.join(scene), "mine").unwrap();
        prepare_home(&home, &installed).unwrap();
        assert_eq!(fs::read_to_string(home.join(scene)).unwrap(), "mine");

        // Without demos there is still a folder.
        let bare = folder.join("bare");
        prepare_home(&bare, &folder.join("nothing")).unwrap();
        assert!(bare.is_dir());
        fs::remove_dir_all(folder).unwrap();
    }
}
