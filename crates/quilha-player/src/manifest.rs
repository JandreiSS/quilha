//! `game.ron`: which game the program beside it plays.

use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{ERROR_FILE, LOG_FILE, PlayerError};

pub const MANIFEST_FILE: &str = "game.ron";

/// The folder of the package with the scene and everything it refers to.
pub const DATA_FOLDER: &str = "data";

/// Says that a folder is a package of ours, which may be replaced by another.
const HEADER: &str =
    "// A game packaged by Quilha. The program beside this file reads it: do not edit.\n";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Of the game: the title of the window and the name of the program.
    pub name: String,
    /// The scene, inside [`DATA_FOLDER`] and written with `/`.
    pub scene: String,
}

impl Manifest {
    pub fn to_ron(&self) -> String {
        // Two strings always serialize.
        let body = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default());
        format!("{HEADER}{}\n", body.unwrap_or_default())
    }

    /// Reads the `game.ron` of `folder`.
    pub fn read(folder: &Path) -> Result<Self, PlayerError> {
        let path = folder.join(MANIFEST_FILE);
        let text = fs::read_to_string(&path).map_err(|source| PlayerError::NoManifest {
            path: path.clone(),
            source,
        })?;
        ron::from_str(&text).map_err(|error| PlayerError::BadManifest {
            path,
            reason: error.to_string(),
        })
    }

    /// Whether `folder` has a `game.ron` written by [`Manifest::to_ron`].
    pub fn marks(folder: &Path) -> bool {
        let Ok(text) = fs::read_to_string(folder.join(MANIFEST_FILE)) else {
            return false;
        };
        // Git or an editor may have changed the ends of the lines.
        let text = text.replace("\r\n", "\n");
        text.starts_with(HEADER) && ron::from_str::<Self>(&text).is_ok()
    }

    /// Where the scene is, which cannot be outside the data of `folder`.
    pub fn scene_path(&self, folder: &Path) -> Result<PathBuf, PlayerError> {
        let scene = Path::new(&self.scene);
        let mut parts = scene.components().peekable();
        let inside = parts.peek().is_some()
            && parts.all(|part| matches!(part, Component::Normal(_)))
            // A backslash is part of a name on Linux, and a separator on Windows.
            && !self.scene.contains(['\\', ':']);
        if !inside {
            return Err(PlayerError::BadScene {
                scene: self.scene.clone(),
            });
        }
        Ok(folder.join(DATA_FOLDER).join(scene))
    }
}

/// Whether `name` can name a game: it becomes the name of a file.
pub fn check_name(name: &str) -> Result<(), String> {
    let length = name.chars().count();
    if !(1..=60).contains(&length) {
        return Err(format!("it has {length} characters. Use 1 to 60"));
    }
    let refused = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    if let Some(c) = name.chars().find(|&c| refused(c)) {
        return Err(format!(
            "Windows does not take {c:?} in the name of a file. Leave it out"
        ));
    }
    if name.starts_with([' ', '.']) || name.ends_with([' ', '.']) {
        return Err("it cannot start or end with a space or a dot".to_owned());
    }
    // Windows takes these for devices, with any extension.
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()))
    };
    if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
        return Err("Windows keeps this name for a device. Choose another".to_owned());
    }
    // Without `.exe`, on Linux the program would take the place of these.
    let taken = [
        DATA_FOLDER,
        "licencas",
        MANIFEST_FILE,
        "LEIA-ME.txt",
        "LICENCAS.txt",
        // The program writes these beside itself, over whatever is there.
        ERROR_FILE,
        LOG_FILE,
    ];
    if taken.iter().any(|taken| taken.eq_ignore_ascii_case(name)) {
        return Err("the package has a file or folder with this name. Choose another".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_scene(scene: &str) -> Result<PathBuf, PlayerError> {
        let manifest = Manifest {
            name: "Game".to_owned(),
            scene: scene.to_owned(),
        };
        manifest.scene_path(Path::new("folder"))
    }

    #[test]
    fn the_scene_stays_inside_the_data() {
        let path = with_scene("a/b.ron").unwrap();
        assert_eq!(path, Path::new("folder/data/a/b.ron"));
        for outside in [
            "",
            "../b.ron",
            "a/../../b.ron",
            "/b.ron",
            "C:/b.ron",
            r"..\b.ron",
            r"a\b.ron",
        ] {
            let error = with_scene(outside).unwrap_err();
            assert!(matches!(error, PlayerError::BadScene { .. }), "{outside}");
        }
    }

    #[test]
    fn a_written_manifest_is_read_back_and_marks_its_folder() {
        let folder = std::env::temp_dir().join(format!("quilha-manifest-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let manifest = Manifest {
            name: "O \"bosque\"".to_owned(),
            scene: "a/b.ron".to_owned(),
        };
        let file = folder.join(MANIFEST_FILE);
        fs::write(&file, manifest.to_ron()).unwrap();
        assert_eq!(Manifest::read(&folder).unwrap(), manifest);
        assert!(Manifest::marks(&folder));
        // Someone else's `game.ron` is not ours, even if it reads the same.
        fs::write(&file, "(name: \"a\", scene: \"b.ron\")").unwrap();
        assert!(!Manifest::marks(&folder));
        fs::write(&file, format!("{HEADER}(name: \"a\")")).unwrap();
        assert!(!Manifest::marks(&folder));
        fs::write(&file, format!("{HEADER}(name: \"a\", scene: \"b\", x: 1)")).unwrap();
        assert!(Manifest::read(&folder).is_err());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn names_are_names_of_files() {
        for good in ["Oficina", "Bosque ao entardecer", "Jogo 2.0", "Console"] {
            assert_eq!(check_name(good), Ok(()), "{good}");
        }
        assert!(check_name(&"é".repeat(60)).is_ok());
        let long = "a".repeat(61);
        for bad in [
            "", &long, "a/b", r"a\b", "a:b", "a?", "a\tb", " a", "a.", "..", "nul", "CON.txt",
            "com1", "LPT9", "data", "Licencas", "erro.txt", "Log.TXT",
        ] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }
}
