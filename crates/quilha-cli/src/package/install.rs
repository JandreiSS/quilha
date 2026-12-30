//! The folder that the installers give to people: the programs, the demos, and
//! the player that `quilha package` uses where there is no Rust.

use std::path::{Path, PathBuf};

use super::build::{self, PLAYER, Program};
use super::{copy, fail, licenses, output, scan, walk, write};
use crate::CliError;

/// Says that a program was installed, and how. The editor reads it too.
const MARKER: &str = "installed";
/// The player and its own licenses, for the games of people.
const PLAYER_FOLDER: &str = "player";
const DEMOS: [&str; 4] = ["basic", "grove", "model", "workshop"];

const PROGRAMS: [Program; 4] = [
    PLAYER,
    Program {
        package: "quilha-cli",
        name: "quilha",
        features: None,
    },
    Program {
        package: "quilha-editor",
        name: "quilha-editor",
        features: Some("quilha-editor/windowed"),
    },
    Program {
        package: "quilha-mcp",
        name: "quilha-mcp",
        features: None,
    },
];

/// The folder of the player beside this program, if it was installed.
pub(super) fn prebuilt() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    beside(program.parent()?)
}

fn beside(folder: &Path) -> Option<PathBuf> {
    let player = folder.join(PLAYER_FOLDER);
    let whole =
        folder.join(MARKER).is_file() && player.join(build::executable(PLAYER.name)).is_file();
    whole.then_some(player)
}

/// Everything beside the player but itself.
pub(super) fn copy_licenses(player: &Path, to: &Path) -> Result<(), CliError> {
    let program = player.join(build::executable(PLAYER.name));
    for file in walk(player)?.iter().filter(|file| **file != program) {
        if let Ok(place) = file.strip_prefix(player) {
            copy(file, &to.join(place))?;
        }
    }
    Ok(())
}

/// Makes `out`, which must not exist, from the repository.
pub fn installable(out: &Path) -> Result<(), CliError> {
    let how = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "linux") {
        "appimage"
    } else {
        return Err(fail("there are only installers for Windows and Linux"));
    };
    let root = build::workspace_root()?;
    let out = output::check_out(out, &root, false)?;
    let triple = build::host_triple()?;
    let programs = build::build(&root, &triple, &PROGRAMS)?;
    let names = PROGRAMS.map(|program| program.package);
    let ours = licenses::licenses(&root, &triple, &names)?;
    let of_player = licenses::licenses(&root, &triple, &[PLAYER.package])?;

    let staging = output::Staging::new(&out)?;
    let folder = staging.path();
    let player = folder.join(PLAYER_FOLDER);
    for (program, file) in PROGRAMS.iter().zip(&programs) {
        let place = if program.name == PLAYER.name {
            &player
        } else {
            folder
        };
        copy(file, &place.join(build::executable(program.name)))?;
    }
    ours.write(folder)?;
    of_player.write(&player)?;
    for license in ["LICENSE-MIT", "LICENSE-APACHE"] {
        copy(&root.join(license), &folder.join(license))?;
    }
    for demo in DEMOS {
        for part in ["assets", "scenes", "scripts"] {
            let from = root.join("demos").join(demo).join(part);
            if !from.is_dir() {
                continue;
            }
            for file in walk(&from)? {
                if let Ok(place) = file.strip_prefix(&root) {
                    copy(&file, &folder.join(place))?;
                }
            }
        }
    }
    write(&folder.join(MARKER), how)?;

    let found = scan::find_personal_paths(folder, &scan::Needles::of_this_machine(&root)?)?;
    if !found.is_empty() {
        return Err(fail(scan::describe(&found)));
    }
    staging.promote(&out, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::TestFolder;

    #[test]
    fn only_a_whole_installation_has_a_player() {
        let folder = TestFolder::new("prebuilt");
        assert_eq!(beside(&folder.0), None);
        let player = format!("player/{}", build::executable("quilha-player"));
        folder.file(&player, "program");
        assert_eq!(beside(&folder.0), None, "it was compiled, not installed");
        folder.file("installed", "windows");
        assert_eq!(beside(&folder.0), Some(folder.0.join("player")));
    }

    #[test]
    #[ignore = "needs the crates of both systems: `cargo fetch --locked`"]
    fn every_program_may_be_given_away_on_both_systems() {
        let root = build::workspace_root().unwrap();
        let names = PROGRAMS.map(|program| program.package);
        for triple in ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"] {
            licenses::licenses(&root, triple, &names).unwrap();
        }
    }

    #[test]
    fn a_game_gets_the_licenses_of_the_player_and_not_a_second_program() {
        let folder = TestFolder::new("prebuilt-licenses");
        folder.file(
            &format!("a/{}", build::executable("quilha-player")),
            "program",
        );
        folder.file("a/LICENCAS.txt", "all");
        folder.file("a/licencas/rust-std.html", "std");
        let to = folder.0.join("b");
        copy_licenses(&folder.0.join("a"), &to).unwrap();
        let copied = walk(&to).unwrap();
        assert_eq!(
            copied,
            [to.join("LICENCAS.txt"), to.join("licencas/rust-std.html")]
        );
    }
}
