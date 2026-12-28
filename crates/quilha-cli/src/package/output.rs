//! The folder that the command leaves: made aside, and put in place only when it
//! is whole. Nothing is ever removed but a package of ours.

use std::fs;
use std::path::{Path, PathBuf};

use quilha_player::Manifest;

use super::{fail, io_fail};
use crate::CliError;

/// The absolute path of `out`, if a package may be put there.
pub(super) fn check_out(out: &Path, root: &Path, overwrite: bool) -> Result<PathBuf, CliError> {
    let out = std::path::absolute(out).map_err(|e| io_fail("find", out, &e))?;
    if out.file_name().is_none() {
        return Err(fail(
            "--out needs the name of a folder, such as out/my-game",
        ));
    }
    let root = std::path::absolute(root).map_err(|e| io_fail("find", root, &e))?;
    if root.starts_with(&out) {
        return Err(fail(format!(
            "--out {} holds the repository itself. Choose a folder of its own, such as \
             out/my-game",
            out.display()
        )));
    }
    if fs::symlink_metadata(&out).is_err() {
        return Ok(out);
    }
    if !overwrite {
        return Err(fail(format!(
            "{} already exists. Choose another --out, or add --overwrite to replace the package \
             that is there",
            out.display()
        )));
    }
    replaceable(&out)?;
    Ok(out)
}

/// A real folder with a `game.ron` of ours.
fn replaceable(out: &Path) -> Result<(), CliError> {
    // A link could lead anywhere.
    let real = fs::symlink_metadata(out).is_ok_and(|kind| kind.is_dir());
    if real && Manifest::marks(out) {
        return Ok(());
    }
    Err(fail(format!(
        "{} is not a package of Quilha, so --overwrite does not replace it. Choose another \
         --out, or move it away yourself",
        out.display()
    )))
}

/// A folder of this process beside `out`, removed unless it becomes `out`.
pub(super) struct Staging(PathBuf);

impl Staging {
    pub fn new(out: &Path) -> Result<Self, CliError> {
        let parent = out.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(|e| io_fail("create", parent, &e))?;
        let path = beside(out, "new");
        // Fails if it is there, so what is removed later was made here.
        fs::create_dir(&path).map_err(|e| io_fail("create", &path, &e))?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Renames to `out`, replacing a package of ours if `overwrite`.
    pub fn promote(self, out: &Path, overwrite: bool) -> Result<(), CliError> {
        if fs::symlink_metadata(out).is_err() {
            return fs::rename(&self.0, out).map_err(|e| io_fail("create", out, &e));
        }
        if !overwrite {
            return Err(fail(format!("{} appeared meanwhile", out.display())));
        }
        // It may have changed since it was checked.
        replaceable(out)?;
        let old = beside(out, "old");
        fs::rename(out, &old).map_err(|e| io_fail("replace", out, &e))?;
        if let Err(error) = fs::rename(&self.0, out) {
            let _ = fs::rename(&old, out);
            return Err(io_fail("create", out, &error));
        }
        if let Err(error) = fs::remove_dir_all(&old) {
            tracing::warn!(
                "the package that was there before is still in {}: {error}",
                old.display()
            );
        }
        Ok(())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // Gone already if it was renamed.
        if fs::symlink_metadata(&self.0).is_ok()
            && let Err(error) = fs::remove_dir_all(&self.0)
        {
            tracing::warn!("could not remove {}: {error}", self.0.display());
        }
    }
}

fn beside(out: &Path, what: &str) -> PathBuf {
    let name = out.file_name().unwrap_or_default().to_string_lossy();
    out.with_file_name(format!(".{name}.quilha-{what}-{}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::TestFolder;

    fn package(name: &str) -> String {
        Manifest {
            name: name.to_owned(),
            scene: "s.ron".to_owned(),
        }
        .to_ron()
    }

    #[test]
    fn only_a_package_of_ours_is_replaced() {
        let folder = TestFolder::new("out");
        let root = folder.0.join("repository");
        let check = |out: &str, overwrite| check_out(&folder.0.join(out), &root, overwrite);
        assert!(check("new", false).is_ok());

        folder.file("photos/holiday.jpg", "x");
        folder.file("foreign/game.ron", "(name: \"a\", scene: \"b\")");
        folder.file("file", "x");
        folder.file("ours/game.ron", package("a"));
        for out in ["photos", "foreign", "file", "ours"] {
            let error = check(out, false).unwrap_err().to_string();
            assert!(error.contains("--overwrite"), "{error}");
        }
        for out in ["photos", "foreign", "file"] {
            let error = check(out, true).unwrap_err().to_string();
            assert!(error.contains("not a package"), "{error}");
        }
        assert!(check("ours", true).is_ok());
        // Even with a `game.ron` of ours, the repository is not a package.
        folder.file("game.ron", package("a"));
        for out in [folder.0.clone(), root.clone()] {
            let error = check_out(&out, &root, true).unwrap_err().to_string();
            assert!(error.contains("repository"), "{error}");
        }
    }

    #[test]
    fn a_package_appears_only_when_promoted() {
        let folder = TestFolder::new("staging");
        let out = folder.0.join("deep/game");
        let make = |name: &str| {
            let staging = Staging::new(&out).unwrap();
            fs::write(staging.path().join("game.ron"), package(name)).unwrap();
            fs::write(staging.path().join(name), "x").unwrap();
            staging
        };
        let left = || fs::read_dir(out.parent().unwrap()).unwrap().count();

        drop(make("abandoned"));
        assert_eq!(left(), 0);
        make("first").promote(&out, false).unwrap();
        assert!(out.join("first").is_file());
        assert!(make("second").promote(&out, false).is_err());
        assert!(out.join("first").is_file());
        make("third").promote(&out, true).unwrap();
        assert!(out.join("third").is_file() && !out.join("first").exists());
        assert_eq!(left(), 1);

        // It stopped being ours between the check and the end.
        fs::remove_file(out.join("game.ron")).unwrap();
        assert!(make("fourth").promote(&out, true).is_err());
        assert!(out.join("third").is_file());
        assert_eq!(left(), 1);
    }
}
