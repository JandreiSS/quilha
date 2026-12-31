//! `quilha import`: characters and animations of other programs, into the files
//! that a scene uses.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use quilha_assets::{
    ClipSet, HumanBone, Model, bones_path, load_model, load_motion, reduce, write_clips,
    write_model,
};

use crate::CliError;

pub struct ImportOptions {
    pub file: PathBuf,
    /// Without it, nothing is saved.
    pub out: Option<PathBuf>,
    /// All, if empty.
    pub only: Vec<String>,
    /// Name of a single file for the clips.
    pub together: Option<String>,
    pub overwrite: bool,
}

/// Names that say nothing, which programs give to the only clip of a file.
const NAMELESS: &[&str] = &[
    "mixamo.com",
    "mixamo_com",
    "take 001",
    "take001",
    "scene",
    "animation",
    "animation 0",
    "armatureaction",
];

fn fail(reason: impl Into<String>) -> CliError {
    CliError::Import(reason.into())
}

/// Returns what to tell.
pub fn import(options: &ImportOptions) -> Result<String, CliError> {
    let file = &options.file;
    let known = ["fbx", "glb", "gltf"];
    let extension = file.extension().unwrap_or_default().to_string_lossy();
    if !known.contains(&&*extension.to_ascii_lowercase()) {
        return Err(fail(format!(
            "{} does not end in .fbx, .glb or .gltf. Export it as one of them",
            file.display()
        )));
    }
    let mut set = load_motion(file)?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    if let [only] = &mut set.clips[..]
        && NAMELESS.contains(&&*only.name.to_lowercase())
    {
        only.name = stem.clone().into_owned();
    }
    choose(&mut set, &options.only)?;
    let model = load_model(file)?;
    let mut report = describe(&model, &set);
    if let Some(out) = &options.out {
        save(options, out, &stem, &model, set, &mut report)?;
    }
    Ok(report)
}

fn choose(set: &mut ClipSet, only: &[String]) -> Result<(), CliError> {
    if only.is_empty() {
        return Ok(());
    }
    if let Some(unknown) = only
        .iter()
        .find(|name| set.clips.iter().all(|c| c.name != **name))
    {
        let names: Vec<_> = set.clips.iter().map(|clip| clip.name.as_str()).collect();
        return Err(fail(format!(
            "there is no animation `{unknown}`. This file has: {}",
            names.join(", ")
        )));
    }
    set.clips.retain(|clip| only.contains(&clip.name));
    Ok(())
}

fn describe(model: &Model, set: &ClipSet) -> String {
    let mut text = String::new();
    let mut line = |line: String| {
        // Writing to a string does not fail.
        let _ = writeln!(text, "{line}");
    };
    if model.instances.is_empty() {
        line("mesh: none".into());
    } else {
        let corners = model.instances.iter();
        let corners = corners.map(|i| model.primitives[i.primitive].indices.len());
        let triangles = corners.sum::<usize>() / 3;
        line(format!("mesh: {triangles} triangles"));
        if let Some((lo, hi)) = model.bounds() {
            line(format!("height: {:.2} m", hi.y - lo.y));
        }
    }
    if set.bones.is_empty() {
        line("bones: no human bone is known by its name".into());
    } else {
        line("bones:".into());
        for (bone, node) in set.bones.iter() {
            line(format!("  {} = {}", bone.name(), set.nodes[node].name));
        }
        let missing = set.bones.missing();
        let name = |essential| {
            let bones = missing.iter().filter(|b| b.is_essential() == essential);
            let bones: Vec<_> = bones.map(|bone: &HumanBone| bone.name()).collect();
            bones.join(", ")
        };
        let (needed, others) = (name(true), name(false));
        if !needed.is_empty() {
            line(format!(
                "NOT FOUND, and needed to share animations: {needed}. Tell which ones they are \
                 in a file of bones (see `quilha import --help`)"
            ));
        }
        if !others.is_empty() {
            line(format!("not found, and not needed: {others}"));
        }
    }
    if set.clips.is_empty() {
        line("animations: none".into());
    } else {
        line("animations:".into());
        for clip in &set.clips {
            line(format!("  {} ({:.2} s)", clip.name, clip.duration));
        }
    }
    text
}

/// A name for a file on every system.
fn file_name(name: &str) -> String {
    let safe = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
    let name: String = name
        .chars()
        .map(|letter| if safe(letter) { letter } else { '-' })
        .take(100)
        .collect();
    let name = name.trim_matches('-');
    if name.is_empty() { "clip" } else { name }.to_owned()
}

fn save(
    options: &ImportOptions,
    out: &Path,
    stem: &str,
    model: &Model,
    set: ClipSet,
    report: &mut String,
) -> Result<(), CliError> {
    // All is made before anything is saved.
    let mut files: Vec<(PathBuf, Vec<u8>, String)> = Vec::new();
    if !model.instances.is_empty() {
        let path = out.join(file_name(stem)).with_extension("glb");
        let map = bones_path(&options.file);
        if map.is_file() {
            let bytes = fs::read(&map).map_err(|source| CliError::Read { path: map, source })?;
            files.push((bones_path(&path), bytes, String::new()));
        }
        files.push((path, write_model(model)?, String::new()));
    }

    let mut names = BTreeSet::new();
    let mut alone = Vec::new();
    let mut group = ClipSet {
        clips: Vec::new(),
        ..set.clone()
    };
    for clip in &set.clips {
        let (mut reduced, done) = reduce(&set.nodes, clip);
        let note = format!(
            "{} to {} keys, off by {:.2} mm at most",
            done.keys_before,
            done.keys_after,
            done.max_error * 1000.0
        );
        if options.together.is_some() {
            // Clips are found by their names, so another one would never play.
            let mut copy = 2;
            while !names.insert(reduced.name.clone()) {
                reduced.name = format!("{}-{copy}", clip.name);
                copy += 1;
            }
            let _ = writeln!(report, "{}: {note}", reduced.name);
            group.clips.push(reduced);
            continue;
        }
        let base = file_name(&clip.name);
        let mut name = base.clone();
        let mut copy = 2;
        // Some systems take `Run` and `run` for the same file.
        while !names.insert(name.to_ascii_lowercase()) {
            name = format!("{base}-{copy}");
            copy += 1;
        }
        let one = ClipSet {
            clips: vec![reduced],
            ..group.clone()
        };
        alone.push((
            out.join(format!("{name}.clip")),
            write_clips(&one)?,
            format!(" ({note})"),
        ));
    }
    files.extend(alone);
    if let Some(name) = &options.together
        && !group.clips.is_empty()
    {
        let path = out.join(format!("{}.clip", file_name(name)));
        files.push((path, write_clips(&group)?, String::new()));
    }
    if files.is_empty() {
        return Err(fail(format!(
            "{} has neither a mesh nor an animation of a skeleton, so there is nothing to save",
            options.file.display()
        )));
    }

    let source = options.file.canonicalize().ok();
    for (path, bytes, _) in &files {
        if fs::symlink_metadata(path).is_err() {
            continue;
        }
        if path.canonicalize().ok() == source {
            return Err(fail(format!(
                "{} is the file being read. Choose another folder with --out",
                path.display()
            )));
        }
        // The same body comes along with each clip that is taken from a pack.
        let same = fs::read(path).is_ok_and(|now| now == *bytes);
        if !options.overwrite && !same {
            return Err(fail(format!(
                "{} already exists. Choose another folder, or add --overwrite to replace it",
                path.display()
            )));
        }
    }
    let failed = |path: &Path, error: std::io::Error| CliError::Save {
        path: path.to_owned(),
        reason: error.to_string(),
    };
    fs::create_dir_all(out).map_err(|error| failed(out, error))?;
    for (path, bytes, note) in files {
        fs::write(&path, &bytes).map_err(|error| failed(&path, error))?;
        let size = bytes.len() as f64 / 1024.0;
        let _ = writeln!(report, "saved {}, {size:.0} KB{note}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::TestFolder;

    /// The skeleton moves without a mesh.
    const CLIPS: &str = r#"{"asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "mixamorig:Hips", "children": [1]},
            {"name": "mixamorig:LeftUpLeg", "translation": [0.1, 0, 0]}],
        "buffers": [{"byteLength": 32,
            "uri": "data:application/octet-stream;base64,AAAAAAAAgD8AAAAAAAAAAAAAAAAAAAAAAACAPwAAAAA="}],
        "bufferViews": [{"buffer": 0, "byteLength": 8},
            {"buffer": 0, "byteOffset": 8, "byteLength": 24}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "type": "SCALAR", "count": 2},
            {"bufferView": 1, "componentType": 5126, "type": "VEC3", "count": 2}],
        "animations": [{"name": "mixamo.com",
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}],
            "samplers": [{"input": 0, "output": 1}]}]}"#;

    #[test]
    fn a_clip_takes_the_name_of_its_file_and_nothing_is_replaced() {
        let folder = TestFolder::new("import");
        let file = folder.file("Big Jump.gltf", CLIPS);
        let mut options = ImportOptions {
            file,
            out: None,
            only: Vec::new(),
            together: None,
            overwrite: false,
        };
        let report = import(&options).unwrap();
        assert!(report.contains("Hips = mixamorig:Hips"), "{report}");
        assert!(report.contains("Big Jump (1.00 s)"), "{report}");
        assert!(report.contains("needed to share animations: LeftUpperArm"));

        let out = folder.0.join("moves");
        options.out = Some(out.clone());
        import(&options).unwrap();
        // The same again changes nothing, and is not refused.
        import(&options).unwrap();
        let set = quilha_assets::load_clips(&out.join("Big-Jump.clip")).unwrap();
        assert_eq!(set.clips[0].name, "Big Jump");
        assert_eq!(set.bones.iter().count(), 2);
        fs::write(out.join("Big-Jump.clip"), "of someone else").unwrap();
        let error = import(&options).unwrap_err().to_string();
        assert!(error.contains("already exists"), "{error}");
        options.overwrite = true;
        import(&options).unwrap();

        // Two of the same name.
        let start = CLIPS.find("{\"name\": \"mixamo.com\"").unwrap();
        let one = &CLIPS[start..CLIPS.len() - 2].replace("mixamo.com", "Wave");
        let twice = format!("{}{one}, {one}]}}", &CLIPS[..start]);
        let twice = ImportOptions {
            file: folder.file("two.gltf", &twice),
            out: Some(out.clone()),
            only: Vec::new(),
            together: Some("two".into()),
            overwrite: false,
        };
        import(&twice).unwrap();
        let set = quilha_assets::load_clips(&out.join("two.clip")).unwrap();
        let names: Vec<_> = set.clips.iter().map(|clip| &*clip.name).collect();
        assert_eq!(names, ["Wave", "Wave-2"]);

        options.only = vec!["Walk".into()];
        let error = import(&options).unwrap_err().to_string();
        assert!(error.contains("This file has: Big Jump"), "{error}");
    }

    #[test]
    fn names_of_files_work_everywhere() {
        assert_eq!(file_name("Sword|Slash 2:b"), "Sword-Slash-2-b");
        assert_eq!(file_name("../.."), "clip");
    }
}
