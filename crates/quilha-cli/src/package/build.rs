//! Compiles the player so that nothing of this machine is left in it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::fail;
use crate::CliError;

/// `cargo` as it was called, if this program was started by it.
pub(super) fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo")))
}

/// The name of the file of a program on this system.
pub(super) fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// The folder of the repository, found from the folder of the process.
pub(super) fn workspace_root() -> Result<PathBuf, CliError> {
    let manifest =
        output(cargo().args(["locate-project", "--workspace", "--message-format=plain"]))?;
    let root = Path::new(manifest.trim()).parent();
    root.filter(|root| root.join("crates/quilha-player/Cargo.toml").is_file())
        .map(Path::to_owned)
        .ok_or_else(|| {
            fail(
                "there is no player to compile here. Run `quilha package` from the repository \
                 of Quilha",
            )
        })
}

/// What `command` writes, or why it could not.
pub(super) fn output(command: &mut Command) -> Result<String, CliError> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.stderr(Stdio::inherit()).output().map_err(|error| {
        fail(format!(
            "could not run {name}: {error}. Install Rust with rustup and try again"
        ))
    })?;
    if !output.status.success() {
        return Err(fail(format!(
            "{name} failed ({}). What it said is above",
            output.status
        )));
    }
    String::from_utf8(output.stdout).map_err(|_| fail(format!("{name} wrote text not in UTF-8")))
}

pub(super) fn host_triple() -> Result<String, CliError> {
    let version = output(Command::new("rustc").arg("-vV"))?;
    version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(str::to_owned)
        .ok_or_else(|| fail("rustc -vV did not say which system this is. Update Rust"))
}

/// The folders whose paths must not be left in what is compiled.
pub(super) struct Folders {
    pub home: PathBuf,
    pub cargo_home: PathBuf,
    pub rustup_home: PathBuf,
}

impl Folders {
    pub fn of_this_machine() -> Result<Self, CliError> {
        let home = std::env::home_dir()
            .filter(|home| home.is_absolute())
            .ok_or_else(|| {
                fail("the folder of the user is unknown. Set HOME (USERPROFILE on Windows)")
            })?;
        let or = |name, inside: &str| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map_or_else(|| home.join(inside), PathBuf::from)
        };
        Ok(Self {
            cargo_home: or("CARGO_HOME", ".cargo"),
            rustup_home: or("RUSTUP_HOME", ".rustup"),
            home,
        })
    }
}

/// The options of `rustc`, as `CARGO_ENCODED_RUSTFLAGS` separates them: spaces
/// in paths do no harm.
fn rustflags(folders: &Folders, root: &Path, triple: &str) -> OsString {
    let remap = |from: &Path, to: &str| {
        let mut flag = OsString::from("--remap-path-prefix=");
        flag.push(from);
        flag.push("=");
        flag.push(to);
        flag
    };
    // Where two prefixes fit, `rustc` takes the last: from the general one to
    // the specific.
    let mut flags = vec![
        remap(&folders.home, "home"),
        remap(&folders.rustup_home, "rustup"),
        remap(&folders.cargo_home.join("registry").join("src"), "crates"),
        remap(root, "quilha"),
        "-Cstrip=symbols".into(),
    ];
    if triple.ends_with("-msvc") {
        // Without the Visual C++ Redistributable, and without saying where the
        // symbols were.
        flags.push("-Ctarget-feature=+crt-static".into());
        flags.push("-Clink-arg=/PDBALTPATH:%_PDB%".into());
    }
    flags.join(std::ffi::OsStr::new("\x1f"))
}

/// What is compiled: a crate, its program, and options of its own.
pub(super) struct Program {
    pub package: &'static str,
    pub name: &'static str,
    pub features: Option<&'static str>,
}

pub(super) const PLAYER: Program = Program {
    package: "quilha-player",
    name: "quilha-player",
    features: None,
};

/// Compiles `programs` in `target/package` and returns where each is.
pub(super) fn build(
    root: &Path,
    triple: &str,
    programs: &[Program],
) -> Result<Vec<PathBuf>, CliError> {
    let folders = Folders::of_this_machine()?;
    let target = root.join("target").join("package");
    let names: Vec<&str> = programs.iter().map(|program| program.name).collect();
    let names = names.join(", ");
    tracing::info!("compiling {names} for {triple}. The first time takes some minutes");
    let mut cargo = cargo();
    cargo.args(["build", "--release"]);
    for program in programs {
        cargo.args(["--package", program.package]);
        if let Some(features) = program.features {
            cargo.args(["--features", features]);
        }
    }
    let status = cargo
        .current_dir(root)
        .args(["--offline", "--locked", "--target", triple, "--target-dir"])
        .arg(&target)
        .env("CARGO_ENCODED_RUSTFLAGS", rustflags(&folders, root, triple))
        // stdout is for what this command says.
        .stdout(Stdio::null())
        .status()
        .map_err(|error| fail(format!("could not run cargo: {error}")))?;
    if !status.success() {
        return Err(fail(format!(
            "{names} did not compile ({status}). What cargo said is above. If a crate is \
             missing, run `cargo fetch --locked` once, with the network"
        )));
    }
    let folder = target.join(triple).join("release");
    let found = programs.iter().map(|program| {
        let file = folder.join(executable(program.name));
        if !file.is_file() {
            return Err(fail(format!("cargo did not leave {}", file.display())));
        }
        Ok(file)
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_go_from_the_general_to_the_specific_with_their_spaces() {
        let folders = Folders {
            home: "/h".into(),
            cargo_home: "/h/my cargo".into(),
            rustup_home: "/h/r".into(),
        };
        let flags = rustflags(
            &folders,
            Path::new("/h/a repository"),
            "x-unknown-linux-gnu",
        );
        let flags = flags.into_string().unwrap();
        let flags: Vec<_> = flags.split('\x1f').collect();
        let registry = Path::new("/h/my cargo").join("registry").join("src");
        assert_eq!(
            flags,
            [
                "--remap-path-prefix=/h=home".to_owned(),
                "--remap-path-prefix=/h/r=rustup".to_owned(),
                format!("--remap-path-prefix={}=crates", registry.display()),
                "--remap-path-prefix=/h/a repository=quilha".to_owned(),
                "-Cstrip=symbols".to_owned(),
            ]
        );
        let windows = rustflags(&folders, Path::new("/h/a"), "x86_64-pc-windows-msvc");
        let windows = windows.into_string().unwrap();
        assert!(windows.contains("+crt-static") && windows.contains("/PDBALTPATH:%_PDB%"));
    }
}
