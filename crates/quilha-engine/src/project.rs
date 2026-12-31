//! The folder of a project: what is inside of it and what must not leave it.
//!
//! The paths come from whoever operates the program, so they are not trusted. A
//! path is first judged by its text, which touches nothing on disk, and then by
//! where its links lead.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use quilha_assets::{AssetError, referenced_files};
use thiserror::Error;

use crate::scene::{
    ComponentData, Document, MATERIAL_EXTENSION, MaterialFile, Problem, SceneError, SceneErrors,
    Texture, light_path,
};

/// The most files and folders [`Project::assets`] looks at.
const MAX_ENTRIES: usize = 10_000;
/// Enough to find the first fields of a RON file, after any comments.
const HEAD: u64 = 64 << 10;
/// Longer chains of links are refused.
const MAX_LINKS: usize = 16;

const OUTSIDE: &str = "leads out of the project folder. Copy the file into the project and refer \
                       to the copy";
const NETWORK: &str = "goes through a link to a network share. Copy the file into the project";
const BROKEN: &str =
    "goes through a link that leads nowhere. Remove the link or restore its target";
const ABSOLUTE: &str = "is not relative. Write it from the project folder, such as \
                        \"scenes/room.ron\"";
const HIDDEN: &str = "names a file or folder that starts with a dot, which is off limits. Use \
                      another name";

#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("cannot open the project folder: {0}. Give the path of an existing folder")]
    Open(io::Error),
    /// `path` is as it was given.
    #[error("{path:?} {reason}")]
    Refused { path: String, reason: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    Scene,
    Model,
    Script,
    /// A `.png` file, for sprites.
    Image,
    /// A `.clip` file, for `Animation`.
    Clips,
    /// A `.material.ron` file, for `Surface`.
    Material,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    /// Relative to the project folder, with `/`.
    pub path: String,
    pub kind: AssetKind,
    pub bytes: u64,
}

/// A folder that paths must not leave.
#[derive(Clone, Debug)]
pub struct Project {
    /// As given, to build the paths that are returned; empty for `.`.
    root: PathBuf,
    /// Only to compare with.
    canonical: PathBuf,
}

impl Project {
    pub fn open(root: &Path) -> Result<Self, ProjectError> {
        let canonical = fs::canonicalize(root).map_err(ProjectError::Open)?;
        if !canonical.is_dir() {
            let error = io::Error::other("it is not a folder");
            return Err(ProjectError::Open(error));
        }
        let root = if root == Path::new(".") {
            PathBuf::new()
        } else {
            root.to_owned()
        };
        Ok(Self { root, canonical })
    }

    /// A file that must exist.
    pub fn existing(&self, text: &str) -> Result<PathBuf, ProjectError> {
        let path = self.named(text)?;
        match fs::metadata(&path) {
            Ok(found) if found.is_file() => Ok(path),
            Ok(_) => Err(refused(text, "is not a file. Name a file")),
            Err(_) => Err(refused(
                text,
                "does not exist. Check the name in the list of files of the project",
            )),
        }
    }

    /// A file that may not exist. Its folder may not exist either.
    pub fn writable(&self, text: &str, extension: &str) -> Result<PathBuf, ProjectError> {
        check_text(text).map_err(|reason| refused(text, reason))?;
        if !has_extension(Path::new(text), &[extension]) {
            let reason = format!("does not end in .{extension}. Use a file name that does");
            return Err(refused(text, &reason));
        }
        let path = self.named(text)?;
        if fs::metadata(&path).is_ok_and(|found| !found.is_file()) {
            return Err(refused(text, "is not a file. Use another name"));
        }
        Ok(path)
    }

    /// As [`Self::writable`], for a material.
    pub fn writable_material(&self, text: &str) -> Result<PathBuf, ProjectError> {
        let file = self.writable(text, "ron")?;
        if text.ends_with(MATERIAL_EXTENSION) {
            return Ok(file);
        }
        let reason = format!("does not end in {MATERIAL_EXTENSION}. Use a file name that does");
        Err(refused(text, &reason))
    }

    /// The scenes, models, clips, input scripts, images and materials, sorted by path.
    /// Links are not followed, and `target` and what starts with a dot are left out.
    pub fn assets(&self) -> Vec<Asset> {
        let mut assets = Vec::new();
        let mut folders = vec![String::new()];
        let mut seen = 0;
        while let Some(folder) = folders.pop() {
            let at = match self.root.join(&folder) {
                path if path.as_os_str().is_empty() => PathBuf::from("."),
                path => path,
            };
            let entries = match fs::read_dir(&at) {
                Ok(entries) => entries,
                Err(error) => {
                    tracing::warn!("cannot list the folder {folder:?} of the project: {error}");
                    continue;
                }
            };
            let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
            entries.sort_by_key(fs::DirEntry::file_name);
            for entry in entries {
                seen += 1;
                if seen > MAX_ENTRIES {
                    tracing::warn!(
                        "the project has more than {MAX_ENTRIES} files and folders, so some are \
                         not listed. Open a smaller folder"
                    );
                    folders.clear();
                    break;
                }
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let path = if folder.is_empty() {
                    name.clone()
                } else {
                    format!("{folder}/{name}")
                };
                // What `existing` would refuse is not offered.
                if check_text(&path).is_err() {
                    continue;
                }
                // Neither of these follows a link or a junction.
                let Ok(found) = entry.metadata() else {
                    continue;
                };
                if found.is_dir() {
                    if !name.eq_ignore_ascii_case("target") {
                        folders.push(path);
                    }
                } else if found.is_file()
                    && let Some(kind) = kind_of(&entry.path())
                {
                    assets.push(Asset {
                        path,
                        kind,
                        bytes: found.len(),
                    });
                }
            }
        }
        assets.sort_by(|a, b| a.path.cmp(&b.path));
        assets
    }

    /// `Model.path` for a model of the project used in `scene`.
    pub fn model_path(&self, scene: &Path, model: &str) -> Result<String, ProjectError> {
        let refusal = "is not a model. Use a .gltf or .glb file";
        self.path_from(scene, model, &["gltf", "glb"], refusal)
    }

    /// `Sprite.image` for an image of the project used in `scene`.
    pub fn image_path(&self, scene: &Path, image: &str) -> Result<String, ProjectError> {
        self.path_from(scene, image, &["png"], "is not an image. Use a .png file")
    }

    /// `Animation.file`, or a clip of a `Locomotion`, for clips of the project
    /// used in `scene`.
    pub fn clips_path(&self, scene: &Path, clips: &str) -> Result<String, ProjectError> {
        let refusal = "is not an animation. Use a .clip file, which `quilha import` makes";
        self.path_from(scene, clips, &["clip"], refusal)
    }

    /// A path of `Surface` for a material of the project used in `scene`.
    pub fn material_path(&self, scene: &Path, material: &str) -> Result<String, ProjectError> {
        let refusal = "is not a material. Use a .material.ron file";
        if !material.ends_with(MATERIAL_EXTENSION) {
            return Err(refused(material, refusal));
        }
        self.path_from(scene, material, &["ron"], refusal)
    }

    /// A path of the images of the material at `material` for an image of the project.
    pub fn texture_path(&self, material: &Path, image: &str) -> Result<String, ProjectError> {
        self.path_from(
            material,
            image,
            &["png"],
            "is not an image. Use a .png file",
        )
    }

    /// Where a path of `Surface`, of the scene at `scene`, is from the project folder.
    /// `None` if it leaves the project.
    pub fn from_scene(&self, scene: &Path, path: &str) -> Option<String> {
        let parts = join_inside(&self.folder_of(scene)?, Path::new(path))?;
        let parts: Option<Vec<&str>> = parts.iter().map(|part| part.to_str()).collect();
        Some(parts?.join("/"))
    }

    /// The images of a material that will be at `file`, a path of the project, do not
    /// leave it.
    pub fn check_material(&self, file: &Path, material: &MaterialFile) -> Result<(), Problem> {
        let Texture::Images(images) = &material.texture else {
            return Ok(());
        };
        let folder = self
            .folder_of(file)
            .ok_or_else(|| Problem::OutsideProject(format!("the material {OUTSIDE}")))?;
        for (field, path) in images.paths() {
            if !path.is_empty() {
                self.check_file(&folder, &format!("texture.{field}"), path)?;
            }
        }
        Ok(())
    }

    /// The way from the folder of `scene` to a file of the project.
    fn path_from(
        &self,
        scene: &Path,
        file: &str,
        extensions: &[&str],
        refusal: &str,
    ) -> Result<String, ProjectError> {
        self.existing(file)?;
        if !has_extension(Path::new(file), extensions) {
            return Err(refused(file, refusal));
        }
        let folder = self.folder_of(scene).ok_or_else(|| {
            let name = scene.file_name().unwrap_or_default().to_string_lossy();
            refused(
                &name,
                "is a scene outside the project. Save it inside first",
            )
        })?;
        let target: Vec<&str> = file.split(['/', '\\']).collect();
        // The file name stays, even where a folder has the same one.
        let common = folder
            .iter()
            .zip(&target[..target.len() - 1])
            .take_while(|(a, b)| a.as_os_str() == OsStr::new(b))
            .count();
        let mut parts = vec![".."; folder.len() - common];
        parts.extend(&target[common..]);
        Ok(parts.join("/"))
    }

    /// Every file the scene would read is inside: models, what a .gltf refers
    /// to, images, materials, light. A file that does not exist is left for whoever loads it.
    pub fn check_references(&self, document: &Document) -> Result<(), SceneErrors> {
        let scene = document.path();
        let error = |entity: Option<&str>, problem| SceneError {
            file: scene.map(|path| self.hide_root(&path.display().to_string()).into()),
            entity: entity.map(str::to_owned),
            ..SceneError::from(problem)
        };
        let outside =
            |what: String, reason: &str| Problem::OutsideProject(format!("{what} {reason}"));
        let folder = match scene {
            Some(path) => self.folder_of(path),
            None => Some(Vec::new()),
        };
        let Some(folder) = folder else {
            let problem = outside("the scene file".to_owned(), OUTSIDE);
            return Err(SceneErrors(vec![error(None, problem)]));
        };

        let mut errors = Vec::new();
        if let Some(path) = scene {
            let light = light_path(path);
            let name = light.file_name().unwrap_or_default();
            let mut parts = folder.clone();
            parts.push(name.to_owned());
            if let Err(reason) = self.prove(&parts) {
                let what = format!("the light file {name:?}");
                errors.push(error(None, outside(what, reason)));
            }
        }
        // Many entities show the same model, and reading one takes long.
        let mut checked: HashMap<&str, Result<(), Problem>> = HashMap::new();
        for entity in document.entities() {
            for data in &entity.components {
                let clips = data.clip_files().into_iter();
                let clips = clips.map(|(field, path)| (format!("{}.{field}", data.kind()), path));
                let model = match data {
                    ComponentData::Model(model) => Some(&*model.path),
                    _ => None,
                };
                let model = model.map(|path| ("Model.path".to_owned(), path));
                for (field, path) in model.into_iter().chain(clips) {
                    if let Err(problem) = checked
                        .entry(path)
                        .or_insert_with(|| self.check_model(&folder, &field, path))
                    {
                        errors.push(error(Some(&entity.id), problem.clone()));
                    }
                }
                if let ComponentData::Surface(surface) = data {
                    for path in surface.paths() {
                        let check = || self.check_material_file(&folder, path);
                        if let Err(problem) = checked.entry(path).or_insert_with(check) {
                            errors.push(error(Some(&entity.id), problem.clone()));
                        }
                    }
                }
                if let ComponentData::Sprite(sprite) = data
                    && let Err(problem) = self.check_file(&folder, "Sprite.image", &sprite.image)
                {
                    errors.push(error(Some(&entity.id), problem));
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(SceneErrors(errors))
        }
    }

    /// A material of a scene in `folder`, and its images.
    fn check_material_file(&self, folder: &[OsString], text: &str) -> Result<(), Problem> {
        let (_, file) = self.check_file(folder, "Surface", text)?;
        if !file.is_file() {
            return Ok(());
        }
        let (material, _) = MaterialFile::open(&file)
            .map_err(|error| Problem::BadMaterial(self.hide_root(&error.to_string())))?;
        // From the folder that the path resolves to, without its `..`.
        let parts = join_inside(folder, Path::new(text));
        let file = self
            .root
            .join(parts.into_iter().flatten().collect::<PathBuf>());
        self.check_material(&file, &material)
    }

    /// A path of a scene in `folder`, written in `field`, does not leave the
    /// project. Returns it in parts from the root, and as the loader joins it.
    fn check_file(
        &self,
        folder: &[OsString],
        field: &str,
        text: &str,
    ) -> Result<(Vec<OsString>, PathBuf), Problem> {
        let outside = |reason: &str| Problem::OutsideProject(format!("{field} {text:?} {reason}"));
        // By the text alone: merely looking at a network share gives away the
        // credentials of the user.
        if text.starts_with(['/', '\\']) || text.contains(':') {
            return Err(outside(ABSOLUTE));
        }
        let parts = join_inside(folder, Path::new(text)).ok_or_else(|| outside(OUTSIDE))?;
        // As the loader joins them, `..` and all.
        let mut file = self.root.clone();
        file.extend(folder);
        let file = file.join(text);
        self.confirm(&parts, &file).map_err(outside)?;
        Ok((parts, file))
    }

    /// A `Model.path` or a file of clips of a scene in `folder`, and what its
    /// file, which is a glTF in both cases, refers to.
    fn check_model(&self, folder: &[OsString], field: &str, text: &str) -> Result<(), Problem> {
        #[cfg(test)]
        tests::CHECKED.set(tests::CHECKED.get() + 1);
        let (parts, file) = self.check_file(folder, field, text)?;
        let bad = |reason| match field {
            "Model.path" => Problem::BadModel(reason),
            _ => Problem::BadClips(reason),
        };
        if !file.is_file() {
            return Ok(());
        }

        let base = file.parent().unwrap_or(Path::new(""));
        let references = referenced_files(&file).map_err(|cause| match cause {
            // Then nothing is known about what it refers to.
            AssetError::Read { cause, .. } => bad(format!("cannot read {text:?}: {cause}")),
            other => bad(self.hide_root(&other.to_string())),
        })?;
        let model_folder = &parts[..parts.len().saturating_sub(1)];
        for reference in references {
            let relative = reference.strip_prefix(base).unwrap_or(&reference);
            let refuse = |reason: &str| {
                Problem::OutsideProject(format!(
                    "the file {text:?} refers to {relative:?}, which {reason}"
                ))
            };
            let parts = join_inside(model_folder, relative).ok_or_else(|| refuse(OUTSIDE))?;
            self.confirm(&parts, &reference).map_err(refuse)?;
        }
        Ok(())
    }

    /// Proves both what `path` resolves to as text, in `parts`, and what the
    /// system makes of `path` itself, which differ where `..` follows a link.
    fn confirm(&self, parts: &[OsString], path: &Path) -> Result<(), &'static str> {
        self.prove(parts)?;
        match fs::canonicalize(path) {
            Ok(real) if !real.starts_with(&self.canonical) => Err(OUTSIDE),
            _ => Ok(()),
        }
    }

    /// The path of `text`, if it stays inside and out of what is hidden.
    fn named(&self, text: &str) -> Result<PathBuf, ProjectError> {
        check_text(text).map_err(|reason| refused(text, reason))?;
        let parts: Vec<OsString> = text.split(['/', '\\']).map(OsString::from).collect();
        let (real, rest) = self.prove(&parts).map_err(|reason| refused(text, reason))?;
        // Links and short names of Windows can reach what the text rules hide.
        let hidden = real
            .strip_prefix(&self.canonical)
            .is_ok_and(|below| below.iter().any(starts_with_dot));
        if hidden {
            return Err(refused(text, HIDDEN));
        }
        if rest > 0 && !real.is_dir() {
            let reason = "has a file where a folder is needed. Use another folder";
            return Err(refused(text, reason));
        }
        let mut path = self.root.clone();
        path.extend(&parts);
        Ok(path)
    }

    /// Where the longest existing start of `parts`, which have no `..`, really
    /// is, if that is inside; and how many of them do not exist.
    fn prove(&self, parts: &[OsString]) -> Result<(PathBuf, usize), &'static str> {
        let mut path = self.root.clone();
        let mut real = self.canonical.clone();
        for (i, part) in parts.iter().enumerate() {
            path.push(part);
            match fs::symlink_metadata(&path) {
                Ok(found) => {
                    if found.is_symlink() {
                        self.check_link(&path, 0)?;
                    }
                    real = fs::canonicalize(&path).map_err(|_| BROKEN)?;
                    if !real.starts_with(&self.canonical) {
                        return Err(OUTSIDE);
                    }
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) =>
                {
                    return Ok((real, parts.len() - i));
                }
                Err(_) => return Err("cannot be checked. Check the name and its permissions"),
            }
        }
        Ok((real, 0))
    }

    /// Refuses a link that leads to a network share, even through other links,
    /// reading them one by one so that the share is never reached.
    fn check_link(&self, link: &Path, depth: usize) -> Result<(), &'static str> {
        if depth == MAX_LINKS {
            return Err(BROKEN);
        }
        let target = fs::read_link(link).map_err(|_| BROKEN)?;
        if is_network(&target) && !target.starts_with(&self.canonical) {
            return Err(NETWORK);
        }
        let target = link.parent().unwrap_or(Path::new("")).join(target);
        let mut steps: Vec<&Path> = target.ancestors().collect();
        steps.reverse();
        for step in steps {
            if fs::symlink_metadata(step).is_ok_and(|found| found.is_symlink()) {
                self.check_link(step, depth + 1)?;
            }
        }
        Ok(())
    }

    /// The folder of a file of the project, from its root.
    fn folder_of(&self, file: &Path) -> Option<Vec<OsString>> {
        let folder = file.parent().unwrap_or(Path::new(""));
        // The canonical form first: an empty root is a prefix of anything.
        let below = folder
            .strip_prefix(&self.canonical)
            .or_else(|_| folder.strip_prefix(&self.root))
            .ok()?;
        let parts = join_inside(&[], below)?;
        self.prove(&parts).ok()?;
        Some(parts)
    }

    /// Takes the folder of the project out of a message of another module.
    pub fn hide_root(&self, message: &str) -> String {
        let root = self.root.display().to_string();
        // A relative one shows nothing, and could be part of any word.
        if !self.root.is_absolute() {
            return message.to_owned();
        }
        message
            .replace(&format!("{root}{}", std::path::MAIN_SEPARATOR), "")
            .replace(&format!("{root}/"), "")
    }
}

fn refused(path: &str, reason: &str) -> ProjectError {
    ProjectError::Refused {
        path: path.to_owned(),
        reason: reason.to_owned(),
    }
}

/// The rules that need no disk. They are the same on every system, so that a
/// project stays portable.
fn check_text(text: &str) -> Result<(), &'static str> {
    if text.is_empty() {
        return Err("is empty. Name a file");
    }
    if text.chars().any(char::is_control) {
        return Err("has control characters. Remove them");
    }
    if text.starts_with(['/', '\\']) {
        return Err(ABSOLUTE);
    }
    if text.contains([':', '<', '>', '"', '|', '?', '*']) {
        return Err("has one of : < > \" | ? *. Write a relative path without them");
    }
    for part in text.split(['/', '\\']) {
        if part.is_empty() {
            return Err("has an empty part. Separate folders with a single /");
        }
        if part == ".." {
            return Err("uses \"..\". Write the path from the project folder");
        }
        if part.starts_with('.') {
            return Err(HIDDEN);
        }
        if part.ends_with(['.', ' ']) {
            return Err("has a part that ends in a dot or a space. Remove it");
        }
        if is_reserved(part) {
            return Err(
                "uses a device name reserved by Windows, such as CON or NUL. Use \
                        another name",
            );
        }
    }
    Ok(())
}

/// Whether Windows takes the name for a device, whatever its extension.
fn is_reserved(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or(part);
    let stem = stem.trim_end_matches(' ').to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    port.is_some_and(|number| {
        let mut chars = number.chars();
        matches!(chars.next(), Some('1'..='9' | '¹' | '²' | '³')) && chars.next().is_none()
    })
}

fn starts_with_dot(part: &OsStr) -> bool {
    part.as_encoded_bytes().starts_with(b".")
}

/// `relative` seen from `base`, without `.` and `..`, or `None` if it goes
/// above where `base` starts.
fn join_inside(base: &[OsString], relative: &Path) -> Option<Vec<OsString>> {
    let mut parts = base.to_vec();
    for component in relative.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            // Windows may read dots followed by spaces as `..`.
            Component::Normal(part)
                if part.as_encoded_bytes().iter().all(|b| b". ".contains(b)) =>
            {
                return None;
            }
            Component::Normal(part) => parts.push(part.to_owned()),
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(parts)
}

/// Whether the target of a link is on another machine.
fn is_network(target: &Path) -> bool {
    let target = target.to_string_lossy().replace('/', "\\");
    let target = target.strip_prefix(r"\??\").unwrap_or(&target);
    match target.strip_prefix(r"\\?\") {
        Some(rest) => rest.starts_with(r"UNC\"),
        None => target.starts_with(r"\\") || target.starts_with(r"UNC\"),
    }
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension().is_some_and(|found| {
        extensions
            .iter()
            .any(|extension| found.eq_ignore_ascii_case(extension))
    })
}

fn kind_of(path: &Path) -> Option<AssetKind> {
    if has_extension(path, &["gltf", "glb"]) {
        return Some(AssetKind::Model);
    }
    if has_extension(path, &["png"]) {
        return Some(AssetKind::Image);
    }
    if has_extension(path, &["clip"]) {
        return Some(AssetKind::Clips);
    }
    if !has_extension(path, &["ron"]) {
        return None;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if name.ends_with(MATERIAL_EXTENSION) {
        return Some(AssetKind::Material);
    }
    let mut head = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(HEAD).read_to_end(&mut head))
        .ok()?;
    kind_of_ron(&head)
}

/// Tells a scene from an input script by the fields of the outer struct, without
/// parsing it, so that a broken one is still listed.
fn kind_of_ron(text: &[u8]) -> Option<AssetKind> {
    let mut depth = 0_usize;
    let mut word: &[u8] = b"";
    let mut at = 0;
    while let Some(&byte) = text.get(at) {
        let rest = &text[at..];
        let mut length = 1;
        if rest.starts_with(b"//") {
            length = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
        } else if rest.starts_with(b"/*") {
            length = rest
                .windows(2)
                .position(|w| w == b"*/")
                .map(|end| end + 2)?;
        } else if byte == b'"' {
            while *rest.get(length)? != b'"' {
                length += if rest[length] == b'\\' { 2 } else { 1 };
            }
            length += 1;
        } else if depth == 0 && byte == b'#' {
            length = rest.iter().position(|&b| b == b']')? + 1;
        } else if byte.is_ascii_alphanumeric() || byte == b'_' {
            length = rest
                .iter()
                .position(|&b| !(b.is_ascii_alphanumeric() || b == b'_'))
                .unwrap_or(rest.len());
            word = &rest[..length];
        } else if byte == b'(' {
            depth += 1;
        } else if matches!(byte, b'[' | b'{') {
            // A list, such as one of commands.
            if depth == 0 {
                return None;
            }
            depth += 1;
        } else if matches!(byte, b')' | b']' | b'}') {
            depth = depth.checked_sub(1)?;
        } else if byte == b':' && depth == 1 {
            match word {
                b"entities" => return Some(AssetKind::Scene),
                b"steps" => return Some(AssetKind::Script),
                _ => {}
            }
        }
        at += length;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    thread_local! {
        /// How many models were checked.
        pub(super) static CHECKED: Cell<usize> = const { Cell::new(0) };
    }

    /// A project, and a folder next to it that nothing may reach.
    struct Temp {
        base: PathBuf,
        project: Project,
    }

    impl Temp {
        fn new(name: &str) -> Self {
            let base =
                std::env::temp_dir().join(format!("quilha-project-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            fs::create_dir_all(base.join("project")).unwrap();
            fs::create_dir_all(base.join("outside")).unwrap();
            let project = Project::open(&base.join("project")).unwrap();
            Self { base, project }
        }

        fn write(&self, path: &str, content: impl AsRef<[u8]>) -> PathBuf {
            let path = self.base.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }

        /// A scene in `project/scenes` whose only entity shows `model`.
        fn scene(&self, model: &str) -> Document {
            let text = format!(
                "(version: 1, entities: [(id: \"boat\", components: [Model(path: \"{model}\")])])"
            );
            let path = self.base.join("project/scenes/a.ron");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            Document::from_text(&text, &path).unwrap()
        }

        fn check(&self, model: &str) -> Result<(), String> {
            let errors = self.project.check_references(&self.scene(model));
            errors.map_err(|errors| {
                let text = errors.to_string();
                let root = self.base.display().to_string();
                assert!(!text.contains(&root), "shows the folder: {text}");
                text
            })
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    /// A folder link that needs no privilege. `false` if it cannot be made.
    fn link_folder(link: &Path, target: &Path) -> bool {
        #[cfg(windows)]
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .is_ok_and(|output| output.status.success());
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(target, link).is_ok();
        made
    }

    /// Windows only lets some users make these.
    fn link_file(link: &Path, target: &Path) -> bool {
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(target, link).is_ok();
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(target, link).is_ok();
        made
    }

    fn gltf(uri: &str) -> String {
        format!(r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":1,"uri":"{uri}"}}]}}"#)
    }

    fn glb(json: &str) -> Vec<u8> {
        let mut json = json.as_bytes().to_vec();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut bytes = b"glTF".to_vec();
        for word in [2, 20 + json.len() as u32, json.len() as u32] {
            bytes.extend(word.to_le_bytes());
        }
        bytes.extend(b"JSON");
        bytes.extend(json);
        bytes
    }

    #[test]
    fn a_model_is_checked_once_and_reported_for_each_entity() {
        let temp = Temp::new("shared");
        temp.write(
            "project/scenes/good.glb",
            glb(r#"{"asset":{"version":"2.0"}}"#),
        );
        temp.write("project/scenes/bad.gltf", gltf("../../outside/a.bin"));
        let models = ["good.glb", "bad.gltf", "good.glb", "bad.gltf", "bad.gltf"];
        let entities = models.iter().enumerate().map(|(index, model)| {
            format!("(id: \"m{index}\", components: [Model(path: \"{model}\")]),")
        });
        let text = format!("(version: 1, entities: [{}])", entities.collect::<String>());
        let scene = temp.base.join("project/scenes/a.ron");
        let document = Document::from_text(&text, &scene).unwrap();
        let before = CHECKED.get();
        let errors = temp.project.check_references(&document).unwrap_err();
        assert_eq!(CHECKED.get() - before, 2);
        let entities: Vec<_> = errors
            .0
            .iter()
            .filter_map(|e| e.entity.as_deref())
            .collect();
        assert_eq!(entities, ["m1", "m3", "m4"]);
    }

    #[test]
    fn each_bad_path_is_refused_for_its_reason() {
        let temp = Temp::new("text");
        let project = &temp.project;
        for (text, reason) in [
            ("", "is empty"),
            ("a\nb.ron", "control"),
            ("a\0.ron", "control"),
            ("/a.ron", "not relative"),
            ("\\a.ron", "not relative"),
            ("\\\\server\\share\\a.ron", "not relative"),
            ("//server/share/a.ron", "not relative"),
            ("\\\\?\\C:\\a.ron", "not relative"),
            ("C:/a.ron", "one of"),
            ("C:a.ron", "one of"),
            ("a.ron:stream", "one of"),
            ("a<.ron", "one of"),
            ("a>.ron", "one of"),
            ("a\".ron", "one of"),
            ("a|.ron", "one of"),
            ("a?.ron", "one of"),
            ("a*.ron", "one of"),
            ("a//b.ron", "empty part"),
            ("a/", "empty part"),
            ("../a.ron", "\"..\""),
            ("a/../../b.ron", "\"..\""),
            ("a\\..\\b.ron", "\"..\""),
            (".git/config.ron", "dot"),
            ("a/.claude/b.ron", "dot"),
            ("./a.ron", "dot"),
            ("a./b.ron", "ends in"),
            ("a.ron ", "ends in"),
            ("a.ron.", "ends in"),
            ("CON", "device"),
            ("nul.ron", "device"),
            ("a/Aux .x.ron", "device"),
            ("prn.ron", "device"),
            ("conin$.ron", "device"),
            ("CONOUT$", "device"),
            ("com1.ron", "device"),
            ("LPT9.ron", "device"),
            ("com¹.ron", "device"),
            ("lpt³", "device"),
        ] {
            for error in [
                project.existing(text).unwrap_err(),
                project.writable(text, "ron").unwrap_err(),
            ] {
                let error = error.to_string();
                assert!(error.contains(reason), "{text:?}: {error}");
            }
        }
        for text in [
            "a.ron",
            "new/folder/a.RON",
            "console.ron",
            "com0.ron",
            "com10.ron",
        ] {
            let path = project.writable(text, "ron").unwrap();
            assert_eq!(path, temp.base.join("project").join(text));
        }
    }

    #[test]
    fn extensions_and_kinds_of_destination_are_checked() {
        let temp = Temp::new("kinds");
        temp.write("project/folder.ron/x", "");
        temp.write("project/a.ron", "");
        let project = &temp.project;
        project.existing("a.ron").unwrap();
        project.writable("a.ron", "ron").unwrap();
        assert!(project.writable("a.rs", "ron").is_err());
        assert!(project.writable("ron", "ron").is_err());
        assert!(project.writable("folder.ron", "ron").is_err());
        assert!(project.existing("folder.ron").is_err());
        assert!(project.existing("missing.ron").is_err());
        assert!(project.writable("a.ron/b.ron", "ron").is_err());
        let error = project.existing("missing.ron").unwrap_err().to_string();
        assert!(!error.contains(&temp.base.display().to_string()), "{error}");
        assert!(Project::open(&temp.base.join("project/a.ron")).is_err());
    }

    #[test]
    fn folder_links_do_not_lead_out() {
        let temp = Temp::new("junction");
        temp.write("outside/a.ron", "");
        temp.write("outside/a.glb", "");
        temp.write("project/.git/a.ron", "");
        temp.write("project/real/a.ron", "");
        let root = temp.base.join("project");
        if !link_folder(&root.join("out"), &temp.base.join("outside")) {
            eprintln!("skipped: no links here");
            return;
        }
        assert!(link_folder(&root.join("in"), &root.join("real")));
        assert!(link_folder(&root.join("dot"), &root.join(".git")));
        assert!(link_folder(&root.join("hop"), &root.join("out")));
        let project = &temp.project;
        for text in ["out/a.ron", "hop/a.ron"] {
            let error = project.existing(text).unwrap_err().to_string();
            assert!(error.contains("leads out"), "{error}");
        }
        assert!(project.writable("out/new.ron", "ron").is_err());
        assert!(project.writable("out/new/deeper.ron", "ron").is_err());
        assert!(project.existing("dot/a.ron").is_err());
        project.existing("in/a.ron").unwrap();
        project.writable("in/new.ron", "ron").unwrap();
        let error = temp.check("../out/a.glb").unwrap_err();
        assert!(error.contains("leads out"), "{error}");
        let listed: Vec<_> = project.assets().into_iter().map(|a| a.path).collect();
        assert_eq!(listed, Vec::<String>::new());

        // The light next to a scene, even as a folder link, which needs no privilege.
        temp.write("project/boat.glb", glb(r#"{"asset":{"version":"2.0"}}"#));
        temp.check("../boat.glb").unwrap();
        assert!(link_folder(
            &root.join("scenes").join("a.light"),
            &temp.base.join("outside")
        ));
        let error = temp.check("../boat.glb").unwrap_err();
        assert!(error.contains("a.light"), "{error}");

        // A link to nothing is not a place for a new file.
        fs::create_dir(temp.base.join("gone")).unwrap();
        assert!(link_folder(&root.join("broken"), &temp.base.join("gone")));
        fs::remove_dir(temp.base.join("gone")).unwrap();
        assert!(project.writable("broken/a.ron", "ron").is_err());
    }

    #[test]
    fn file_links_do_not_lead_out() {
        let temp = Temp::new("symlink");
        let target = temp.write("outside/a.ron", "");
        let root = temp.base.join("project");
        fs::create_dir_all(root.join("scenes")).unwrap();
        if !link_file(&root.join("a.ron"), &target) {
            eprintln!("skipped: file links need a privilege here");
            return;
        }
        assert!(temp.project.existing("a.ron").is_err());
        assert!(temp.project.writable("a.ron", "ron").is_err());
        assert!(link_file(&root.join("scenes/a.light"), &target));
        temp.write("project/boat.glb", glb(r#"{"asset":{"version":"2.0"}}"#));
        let error = temp.check("../boat.glb").unwrap_err();
        assert!(error.contains("a.light"), "{error}");
    }

    #[test]
    fn network_targets_are_told_by_their_text() {
        for target in [
            r"\\server\share",
            r"\\?\UNC\server\share",
            "//server/x",
            r"\??\UNC\s\x",
        ] {
            assert!(is_network(Path::new(target)), "{target}");
        }
        for target in [r"C:\a", r"\\?\C:\a", r"\??\C:\a", "../a", "/a"] {
            assert!(!is_network(Path::new(target)), "{target}");
        }
    }

    #[test]
    fn models_must_stay_inside() {
        let temp = Temp::new("models");
        temp.write("outside/boat.glb", glb(r#"{"asset":{"version":"2.0"}}"#));
        temp.write("project/boat.glb", glb(r#"{"asset":{"version":"2.0"}}"#));
        temp.check("../boat.glb").unwrap();
        temp.check("../missing.glb").unwrap();
        for model in ["../../outside/boat.glb", "../../project/boat.glb"] {
            let error = temp.check(model).unwrap_err();
            assert!(error.contains("leads out"), "{error}");
            assert!(error.contains("\"boat\""), "{error}");
        }
        // A scene cannot hold these, but the check does not count on that.
        for text in ["/a.glb", r"\\server\a.glb", "C:/a.glb"] {
            let error = temp
                .project
                .check_model(&[], "Model.path", text)
                .unwrap_err()
                .to_string();
            assert!(error.contains("not relative"), "{error}");
        }
        let elsewhere = Document::from_text(
            "(version: 1, entities: [])",
            &temp.base.join("outside/a.ron"),
        )
        .unwrap();
        assert!(temp.project.check_references(&elsewhere).is_err());
    }

    #[test]
    fn what_a_model_refers_to_must_stay_inside() {
        let temp = Temp::new("references");
        temp.write("outside/far.bin", "x");
        for (uri, allowed) in [
            ("near.bin", true),
            ("../scenes/missing.bin", true),
            ("data:application/octet-stream;base64,AA==", true),
            ("../../outside/far.bin", false),
            ("%2e%2e%2f%2e%2e%2foutside%2ffar.bin", false),
            ("sub/../../../outside/missing.bin", false),
            ("%2Fetc%2Fpasswd", false),
            ("file%3A%2F%2F%2Fc", false),
            ("%5C%5Cserver%5Cshare%5Ca.bin", false),
        ] {
            temp.write("project/models/a.gltf", gltf(uri));
            temp.write("project/models/a.glb", glb(&gltf(uri)));
            for model in ["../models/a.gltf", "../models/a.glb"] {
                let result = temp.check(model);
                assert_eq!(result.is_ok(), allowed, "{uri} {model}: {result:?}");
            }
        }
        // An image counts too.
        temp.write(
            "project/models/a.gltf",
            r#"{"asset":{"version":"2.0"},"images":[{"uri":"../../outside/far.bin"}]}"#,
        );
        assert!(temp.check("../models/a.gltf").is_err());
        // What cannot be listed is not let through.
        temp.write("project/models/a.gltf", "not a model");
        assert!(temp.check("../models/a.gltf").is_err());
    }

    #[test]
    fn an_image_that_leads_out_is_refused_as_a_model_is() {
        let temp = Temp::new("sprite-outside");
        temp.write("outside/far.png", "");
        temp.write("project/art/near.png", "");
        let check = |image: &str| {
            let text = format!(
                "(version: 1, entities: [(id: \"hero\", components: [Sprite(image: \"{image}\")])])"
            );
            let path = temp.base.join("project/scenes/a.ron");
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let document = Document::from_text(&text, &path).unwrap();
            temp.project.check_references(&document)
        };
        assert!(check("../art/near.png").is_ok());
        // A missing one is left for whoever loads it.
        assert!(check("../art/gone.png").is_ok());
        for image in ["../../outside/far.png", "../../nowhere.png"] {
            let error = check(image).unwrap_err().to_string();
            assert!(error.contains("Sprite.image"), "{error}");
            assert!(error.contains("leads out of the project folder"), "{error}");
        }
    }

    #[test]
    fn assets_are_listed_in_order_by_their_content() {
        let temp = Temp::new("assets");
        for (path, content) in [
            ("z.ron", "// entities\n(version: 1, entities: [])"),
            (
                "scenes/b.RON",
                "#![enable(implicit_some)]\nScene(version: 1, /* steps: */ entities: [])",
            ),
            ("scenes/a.ron", "(version: 1, steps: [(count: 2)])"),
            ("commands.ron", "[Load(path: \"z.ron\")]"),
            ("other.ron", "(name: \"entities: \", list: (steps: 1))"),
            ("models/m.GLB", "1234"),
            ("models/m.gltf", "{}"),
            ("models/m.bin", ""),
            ("moves/walk.clip", ""),
            ("moves/walk.fbx", ""),
            ("target/t.glb", ""),
            (".hidden/h.glb", ""),
            (".h.glb", ""),
            ("out/o.glb", ""),
            ("art/hero.PNG", ""),
            ("art/hero.psd", ""),
        ] {
            temp.write(&format!("project/{path}"), content);
        }
        let assets = temp.project.assets();
        let listed: Vec<_> = assets.iter().map(|a| (a.path.as_str(), a.kind)).collect();
        assert_eq!(
            listed,
            [
                ("art/hero.PNG", AssetKind::Image),
                ("models/m.GLB", AssetKind::Model),
                ("models/m.gltf", AssetKind::Model),
                ("moves/walk.clip", AssetKind::Clips),
                ("out/o.glb", AssetKind::Model),
                ("scenes/a.ron", AssetKind::Script),
                ("scenes/b.RON", AssetKind::Scene),
                ("z.ron", AssetKind::Scene),
            ]
        );
        assert_eq!(assets[1].bytes, 4);
    }

    #[test]
    fn model_paths_start_at_the_folder_of_the_scene() {
        let temp = Temp::new("model-path");
        temp.write("project/assets/boat.glb", "");
        temp.write("project/scenes/near.glb", "");
        temp.write("project/a.txt", "");
        let root = temp.base.join("project");
        let of = |scene: &str, model| temp.project.model_path(&root.join(scene), model);
        assert_eq!(
            of("scenes/a.ron", "assets/boat.glb").unwrap(),
            "../assets/boat.glb"
        );
        assert_eq!(of("a.ron", "assets/boat.glb").unwrap(), "assets/boat.glb");
        assert_eq!(of("scenes/a.ron", "scenes/near.glb").unwrap(), "near.glb");
        assert_eq!(
            of("new/deep/a.ron", "assets/boat.glb").unwrap(),
            "../../assets/boat.glb"
        );
        temp.write("project/moves/walk.clip", "");
        let clips = |file| temp.project.clips_path(&root.join("scenes/a.ron"), file);
        assert_eq!(clips("moves/walk.clip").unwrap(), "../moves/walk.clip");
        assert!(clips("assets/boat.glb").is_err());
        assert!(of("a.ron", "a.txt").is_err());
        assert!(of("a.ron", "../outside/boat.glb").is_err());
        assert!(of("../a.ron", "assets/boat.glb").is_err());
    }

    #[test]
    fn materials_and_their_images_stay_inside() {
        let temp = Temp::new("materials");
        let material = |image: &str| format!("(version: 1, texture: Images(color: \"{image}\"))");
        temp.write("outside/a.png", "x");
        temp.write("outside/a.material.ron", "(version: 1)");
        temp.write(
            "project/materials/good.material.ron",
            material("../art/a.png"),
        );
        temp.write(
            "project/materials/bad.material.ron",
            material("../../outside/a.png"),
        );
        temp.write("project/materials/broken.material.ron", "x");
        let check = |path: &str| {
            let text = format!(
                "(version: 1, entities: [(id: \"box\", components: [Shape(Cube), \
                 Surface(path: \"{path}\")])])"
            );
            let scene = temp.base.join("project/scenes/a.ron");
            let document = Document::from_text(&text, &scene).unwrap();
            let checked = temp.project.check_references(&document);
            checked.map_err(|errors| errors.to_string())
        };
        check("../materials/good.material.ron").unwrap();
        // For whoever loads it.
        check("../materials/none.material.ron").unwrap();
        for (path, expected) in [
            ("../materials/bad.material.ron", "outside/a.png"),
            ("../../outside/a.material.ron", "leads out"),
            ("../materials/broken.material.ron", "broken.material.ron"),
        ] {
            let error = check(path).unwrap_err();
            assert!(error.contains(expected), "{path}: {error}");
            let root = temp.base.display().to_string();
            assert!(!error.contains(&root), "shows the folder: {error}");
        }
        let found = temp.project.assets();
        let materials = found
            .iter()
            .filter(|asset| asset.kind == AssetKind::Material);
        assert_eq!(materials.count(), 3);
        let scene = temp.base.join("project/scenes/a.ron");
        let project = &temp.project;
        let path = project
            .material_path(&scene, "materials/good.material.ron")
            .unwrap();
        assert_eq!(path, "../materials/good.material.ron");
        assert_eq!(
            project.from_scene(&scene, &path).unwrap(),
            "materials/good.material.ron"
        );
        assert_eq!(project.from_scene(&scene, "../../a.material.ron"), None);
        temp.write("project/scenes/b.ron", "(version: 1, entities: [])");
        assert!(project.material_path(&scene, "scenes/b.ron").is_err());
    }
}
