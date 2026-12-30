//! `quilha package`: the folder that is given to a player, with the program, the
//! files of the scene and the licenses of what is in the program.

mod build;
mod files;
mod install;
mod licenses;
mod output;
mod readme;
mod run;
mod scan;

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use quilha_engine::scene::{Document, LightStatus, check_light, light_path};
use quilha_player::{DATA_FOLDER, MANIFEST_FILE, Manifest, check_name};

use crate::{CliError, scene};

pub use install::installable;

pub struct PackageOptions {
    pub scene: PathBuf,
    pub name: String,
    pub out: PathBuf,
    /// Replace a package that is already at `out`.
    pub overwrite: bool,
    /// Do not try the package on this machine, which needs a GPU.
    pub skip_run: bool,
}

#[derive(Debug)]
pub struct PackageSummary {
    pub out: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

pub fn package(options: &PackageOptions) -> Result<PackageSummary, CliError> {
    check_name(&options.name)
        .map_err(|why| fail(format!("--name {:?} cannot be used: {why}", options.name)))?;
    // An installed Quilha brings the player, and needs no Rust.
    let prebuilt = install::prebuilt();
    let root = match &prebuilt {
        Some(_) => std::env::current_dir().map_err(|e| io_fail("find", Path::new("."), &e))?,
        None => build::workspace_root()?,
    };
    let out = output::check_out(&options.out, &root, options.overwrite)?;

    // Before the minutes that compiling takes.
    let document = Document::open(&options.scene)?;
    scene::validate(&document)?;
    check_baked(&document, &options.scene)?;
    let files = files::files_of(&document, &root)?;
    let scene = files::inside(&options.scene, &root)?;

    let staging = output::Staging::new(&out)?;
    let exe = match &prebuilt {
        Some(folder) => {
            let program = folder.join(build::executable(build::PLAYER.name));
            install::copy_licenses(folder, staging.path())?;
            assemble(staging.path(), options, &root, &program, &files, &scene)?
        }
        None => {
            let triple = build::host_triple()?;
            let programs = build::build(&root, &triple, &[build::PLAYER])?;
            let licenses = licenses::licenses(&root, &triple, &[build::PLAYER.package])?;
            licenses.write(staging.path())?;
            assemble(staging.path(), options, &root, &programs[0], &files, &scene)?
        }
    };

    let needles = scan::Needles::of_this_machine(&root)?;
    let found = scan::find_personal_paths(staging.path(), &needles)?;
    if !found.is_empty() {
        return Err(fail(scan::describe(&found)));
    }
    if options.skip_run {
        tracing::warn!("the package was not run, as --skip-run asks");
    } else {
        run::try_elsewhere(staging.path(), &exe)?;
    }
    let (count, bytes) = size(staging.path())?;
    staging.promote(&out, options.overwrite)?;
    Ok(PackageSummary {
        out,
        files: count,
        bytes,
    })
}

/// A package without its light, or with an old one, would look wrong.
fn check_baked(document: &Document, path: &Path) -> Result<(), CliError> {
    let status = check_light(document).map_err(|source| CliError::Light {
        path: light_path(path),
        source,
    })?;
    match status {
        LightStatus::Missing | LightStatus::Outdated => {
            let advice = status.advice(path).unwrap_or_default();
            Err(fail(format!("{advice} before packaging")))
        }
        LightStatus::NotUsed | LightStatus::Current | LightStatus::Unknown => Ok(()),
    }
}

/// Fills `folder` with everything but the licenses, and returns the name of the
/// program in it.
fn assemble(
    folder: &Path,
    options: &PackageOptions,
    root: &Path,
    program: &Path,
    files: &BTreeSet<PathBuf>,
    scene: &Path,
) -> Result<String, CliError> {
    let exe = format!("{}{}", options.name, std::env::consts::EXE_SUFFIX);
    // Keeps the permission to run it.
    copy(program, &folder.join(&exe))?;
    for file in files {
        copy(&root.join(file), &folder.join(DATA_FOLDER).join(file))?;
    }
    let manifest = Manifest {
        name: options.name.clone(),
        scene: slashed(scene),
    };
    write(&folder.join(MANIFEST_FILE), &manifest.to_ron())?;
    let document = Document::open(&options.scene)?;
    write(
        &folder.join("LEIA-ME.txt"),
        &readme::readme(&options.name, &document, scene),
    )?;
    Ok(exe)
}

/// With `/` on any system, as `game.ron` wants.
fn slashed(path: &Path) -> String {
    let parts: Vec<_> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

fn fail(message: impl Into<String>) -> CliError {
    CliError::Package(message.into())
}

/// An error of the file system, with what was being done to what.
fn io_fail(action: &str, path: &Path, error: &io::Error) -> CliError {
    fail(format!(
        "could not {action} {}: {error}. Check the folder, its permissions and that no other \
         program has it open",
        path.display()
    ))
}

fn copy(from: &Path, to: &Path) -> Result<(), CliError> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder).map_err(|e| io_fail("create", folder, &e))?;
    }
    fs::copy(from, to).map_err(|e| io_fail("copy", from, &e))?;
    Ok(())
}

fn write(path: &Path, text: &str) -> Result<(), CliError> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(|e| io_fail("create", folder, &e))?;
    }
    fs::write(path, text).map_err(|e| io_fail("write", path, &e))
}

/// Every file below `folder`, in order.
fn walk(folder: &Path) -> Result<Vec<PathBuf>, CliError> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        let entries = fs::read_dir(&folder).map_err(|e| io_fail("list", &folder, &e))?;
        for entry in entries {
            let entry = entry.map_err(|e| io_fail("list", &folder, &e))?;
            let kind = entry
                .file_type()
                .map_err(|e| io_fail("read", &entry.path(), &e))?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

/// How many files and bytes there are below `folder`.
fn size(folder: &Path) -> Result<(usize, u64), CliError> {
    let files = walk(folder)?;
    let mut bytes = 0;
    for file in &files {
        bytes += fs::metadata(file)
            .map_err(|e| io_fail("read", file, &e))?
            .len();
    }
    Ok((files.len(), bytes))
}

/// A folder for a test, removed at the end of it.
#[cfg(test)]
pub(crate) struct TestFolder(pub PathBuf);

#[cfg(test)]
impl TestFolder {
    pub fn new(name: &str) -> Self {
        let name = format!("quilha package é {name} {}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn file(&self, name: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        path
    }
}

#[cfg(test)]
impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
