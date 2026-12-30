//! The licenses of what is compiled into the player.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use super::{build, copy, fail, io_fail, write};
use crate::CliError;

/// Copies of the standard texts, for crates that bring none.
const MIT: &str = include_str!("../../licenses/MIT.txt");
const APACHE: &str = include_str!("../../licenses/Apache-2.0.txt");
const BOOST: &str = include_str!("../../licenses/BSL-1.0.txt");
/// Quilha may be used under this one or Apache-2.0. A game goes with this.
const OURS: &str = include_str!("../../../../LICENSE-MIT");

/// Licenses that let a program be given away, with what `LICENCAS.txt` brings.
const ACCEPTED: &[&str] = &[
    "0BSD",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "ISC",
    "MIT",
    "MPL-2.0",
    "Unicode-3.0",
    "Unlicense",
    "Zlib",
];

/// Crates that declare no license, each with the version and the license that
/// reading its files showed. Say here how it was found. None is needed today.
const UNDECLARED: &[(&str, &str, &str)] = &[];

/// The crate whose fonts are in the program, and their licenses.
const FONTS_CRATE: &str = "epaint_default_fonts";
const FONT_LICENSES: &[&str] = &["OFL-1.1", "Ubuntu-font-1.0"];

#[derive(Debug, Clone, Deserialize)]
struct Package {
    id: String,
    name: String,
    version: String,
    license: Option<String>,
    license_file: Option<PathBuf>,
    #[serde(default)]
    authors: Vec<String>,
    /// `None` for the crates of the repository.
    source: Option<String>,
    manifest_path: PathBuf,
}

/// What `cargo metadata` says.
#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    pkg: String,
    dep_kinds: Vec<DependencyKind>,
}

#[derive(Deserialize)]
struct DependencyKind {
    /// `None` for what goes into the program, else `dev` or `build`.
    kind: Option<String>,
}

/// The crates that are not ours and go into the program of `root_name`.
fn crates_of(metadata: &Metadata, root_name: &str) -> Result<Vec<Package>, CliError> {
    let packages: HashMap<&str, &Package> = metadata.packages.iter().map(|p| (&*p.id, p)).collect();
    let nodes: HashMap<&str, &Node> = metadata.resolve.nodes.iter().map(|n| (&*n.id, n)).collect();
    let root = metadata
        .packages
        .iter()
        .find(|p| p.name == root_name && p.source.is_none())
        .ok_or_else(|| fail(format!("cargo metadata does not list {root_name}")))?;
    let mut seen = BTreeSet::new();
    let mut left = vec![root.id.as_str()];
    while let Some(id) = left.pop() {
        if !seen.insert(id) {
            continue;
        }
        for dependency in nodes.get(id).into_iter().flat_map(|node| &node.deps) {
            if dependency.dep_kinds.iter().any(|kind| kind.kind.is_none()) {
                left.push(&dependency.pkg);
            }
        }
    }
    let mut crates: Vec<Package> = seen
        .iter()
        .filter_map(|id| packages.get(id))
        .filter(|package| package.source.is_some())
        .map(|&package| package.clone())
        .collect();
    crates.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    Ok(crates)
}

/// Whether the SPDX `expression` can be followed with only the licenses that
/// `has` takes. `None` if it cannot be understood.
fn satisfied(expression: &str, has: &dyn Fn(&str) -> bool) -> Option<bool> {
    // Old manifests write `/` for `OR`.
    let spaced = expression
        .replace('/', " OR ")
        .replace('(', " ( ")
        .replace(')', " ) ");
    let mut tokens = spaced.split_whitespace().peekable();
    let result = any_of(&mut tokens, has)?;
    tokens.next().is_none().then_some(result)
}

type Tokens<'a> = std::iter::Peekable<std::str::SplitWhitespace<'a>>;

fn any_of(tokens: &mut Tokens, has: &dyn Fn(&str) -> bool) -> Option<bool> {
    let mut result = all_of(tokens, has)?;
    while tokens.next_if_eq(&"OR").is_some() {
        result |= all_of(tokens, has)?;
    }
    Some(result)
}

fn all_of(tokens: &mut Tokens, has: &dyn Fn(&str) -> bool) -> Option<bool> {
    let mut result = one(tokens, has)?;
    while tokens.next_if_eq(&"AND").is_some() {
        result &= one(tokens, has)?;
    }
    Some(result)
}

fn one(tokens: &mut Tokens, has: &dyn Fn(&str) -> bool) -> Option<bool> {
    match tokens.next()? {
        "(" => {
            let result = any_of(tokens, has)?;
            (tokens.next()? == ")").then_some(result)
        }
        "OR" | "AND" | "WITH" | ")" => None,
        name => {
            if tokens.next_if_eq(&"WITH").is_some() {
                let exception = tokens.next()?;
                Some(has(&format!("{name} WITH {exception}")))
            } else {
                Some(has(name))
            }
        }
    }
}

/// What the manifest of `package` declares, or what `known` found for it. A file
/// called `LICENSE` can say anything, so it is not enough on its own.
fn declared<'a>(package: &'a Package, known: &[(&str, &str, &'a str)]) -> Option<&'a str> {
    package.license.as_deref().or_else(|| {
        known
            .iter()
            .find(|(name, version, _)| (*name, *version) == (&package.name, &package.version))
            .map(|&(_, _, license)| license)
    })
}

/// The license texts in the folder of a crate, and whether any is a license and
/// not only a notice.
fn files_in(folder: &Path, license_file: Option<&Path>) -> Result<(Vec<PathBuf>, bool), CliError> {
    let mut files = BTreeSet::new();
    let mut licensed = false;
    let entries = fs::read_dir(folder).map_err(|e| io_fail("list", folder, &e))?;
    for entry in entries {
        let path = entry.map_err(|e| io_fail("list", folder, &e))?.path();
        let name = path.file_name().unwrap_or_default();
        let name = name.to_string_lossy().to_ascii_uppercase();
        let is_license = ["LICENSE", "LICENCE", "COPYING", "UNLICENSE"]
            .iter()
            .any(|start| name.starts_with(start));
        if path.is_dir() {
            if name == "LICENSES" {
                for file in super::walk(&path)? {
                    licensed = true;
                    files.insert(file);
                }
            }
        } else if is_license || name.starts_with("NOTICE") {
            licensed |= is_license;
            files.insert(path);
        }
    }
    if let Some(file) = license_file {
        licensed = true;
        files.insert(folder.join(file));
    }
    Ok((files.into_iter().collect(), licensed))
}

/// The standard texts for a crate that brings none, if MIT, Apache-2.0 or
/// BSL-1.0 is all it needs.
fn standard_texts(package: &Package, extra: &[&str]) -> Option<Vec<String>> {
    let expression = package.license.as_deref()?;
    let holders = if package.authors.is_empty() {
        format!("the authors of {}", package.name)
    } else {
        package.authors.join(", ")
    };
    let mit = || format!("MIT License\n\nCopyright (c) {holders}\n\n{MIT}");
    let apache = || format!("Copyright {holders}\n\n{APACHE}");
    let with = |names: &[&str]| {
        satisfied(expression, &|license| {
            names.contains(&license) || extra.contains(&license)
        }) == Some(true)
    };
    if with(&["MIT"]) {
        Some(vec![mit()])
    } else if with(&["Apache-2.0"]) {
        Some(vec![apache()])
    } else if with(&["MIT", "Apache-2.0"]) {
        Some(vec![mit(), apache()])
    } else if with(&["BSL-1.0"]) {
        Some(vec![format!("Copyright {holders}\n\n{BOOST}")])
    } else {
        None
    }
}

#[derive(Debug)]
pub(super) struct Licenses {
    /// Each text once, with the crates that come with it.
    texts: BTreeMap<String, BTreeSet<String>>,
    notes: Vec<String>,
    /// Files for `licencas/`, by their place there.
    extra: Vec<(PathBuf, PathBuf)>,
}

fn collect(crates: &[Package]) -> Result<Licenses, CliError> {
    let mut licenses = Licenses {
        texts: BTreeMap::new(),
        notes: Vec::new(),
        extra: Vec::new(),
    };
    for package in crates {
        let name = format!("{} {}", package.name, package.version);
        let folder = package.manifest_path.parent().unwrap_or(Path::new(""));
        let has_fonts = package.name == FONTS_CRATE;
        let extra: &[&str] = if has_fonts { FONT_LICENSES } else { &[] };
        let unknown = |why: &str| {
            fail(format!(
                "the license of the crate {name} is not known to allow giving the program away: \
                 {why}. Remove the crate, or teach crates/quilha-cli/src/package/licenses.rs \
                 its license"
            ))
        };
        let Some(expression) = declared(package, UNDECLARED) else {
            return Err(unknown("its manifest declares none"));
        };
        let accepted = |license: &str| ACCEPTED.contains(&license) || extra.contains(&license);
        if satisfied(expression, &accepted) != Some(true) {
            return Err(unknown(&format!("it declares {expression:?}")));
        }
        let (files, licensed) = files_in(folder, package.license_file.as_deref())?;
        let mut texts = Vec::new();
        for file in files {
            let bytes = fs::read(&file).map_err(|e| io_fail("read", &file, &e))?;
            texts.push(String::from_utf8_lossy(&bytes).into_owned());
        }
        if !licensed {
            let standard = standard_texts(package, extra).ok_or_else(|| {
                unknown("it brings no license file, and is not only MIT, Apache-2.0 or BSL-1.0")
            })?;
            texts.extend(standard);
        }
        for text in texts {
            licenses.add(&text, &name);
        }
        if expression.contains("MPL-2.0") {
            licenses.notes.push(format!(
                "{name} está sob a Mozilla Public License 2.0. O código-fonte desta versão exata \
                 está em https://crates.io/crates/{}/{}",
                package.name, package.version
            ));
        }
        if has_fonts {
            let fonts = folder.join("fonts");
            let found: Vec<_> = super::walk(&fonts)?
                .into_iter()
                .filter(|file| file.extension().is_some_and(|e| e == "txt"))
                .collect();
            for required in ["OFL.txt", "UFL.txt"] {
                if !found.iter().any(|file| file.ends_with(required)) {
                    return Err(unknown(&format!("fonts/{required} is missing")));
                }
            }
            for file in found {
                if let Some(short) = file.file_name() {
                    let place = Path::new("fontes").join(short);
                    licenses.extra.push((place, file.clone()));
                }
            }
            licenses.notes.push(format!(
                "As fontes de {name} têm licenças próprias, na pasta licencas/fontes."
            ));
        }
    }
    Ok(licenses)
}

impl Licenses {
    fn add(&mut self, text: &str, name: &str) {
        let text = text.replace("\r\n", "\n").trim().to_owned();
        self.texts.entry(text).or_default().insert(name.to_owned());
    }

    fn text(&self) -> String {
        let line = "=".repeat(72);
        let mut out = "Licenças do que está dentro deste programa.\n\nA biblioteca padrão \
                       do Rust está em licencas/rust-std.html.\n"
            .to_owned();
        for note in &self.notes {
            out.push_str(&format!("\n{note}\n"));
        }
        for (text, crates) in &self.texts {
            let crates: Vec<&str> = crates.iter().map(String::as_str).collect();
            out.push_str(&format!(
                "\n{line}\nUsado por: {}\n{line}\n\n{text}\n",
                crates.join(", ")
            ));
        }
        out
    }

    /// `LICENCAS.txt` and `licencas/` in `folder`.
    pub fn write(&self, folder: &Path) -> Result<(), CliError> {
        write(&folder.join("LICENCAS.txt"), &self.text())?;
        for (place, from) in &self.extra {
            copy(from, &folder.join("licencas").join(place))?;
        }
        Ok(())
    }
}

/// The licenses of Quilha, of the crates of `programs` for `triple`, and of the
/// standard library.
pub(super) fn licenses(root: &Path, triple: &str, programs: &[&str]) -> Result<Licenses, CliError> {
    let text = build::output(build::cargo().current_dir(root).args([
        "metadata",
        "--format-version=1",
        "--offline",
        "--locked",
        "--filter-platform",
        triple,
    ]))?;
    let metadata: Metadata = serde_json::from_str(&text)?;
    let mut crates = Vec::new();
    for program in programs {
        crates.extend(crates_of(&metadata, program)?);
    }
    crates.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    crates.dedup_by(|a, b| a.id == b.id);
    let mut licenses = collect(&crates)?;
    licenses.add(OURS, &format!("Quilha {}", env!("CARGO_PKG_VERSION")));

    let sysroot = build::output(
        Command::new("rustc")
            .current_dir(root)
            .args(["--print", "sysroot"]),
    )?;
    let library = Path::new(sysroot.trim()).join("share/doc/rust/COPYRIGHT-library.html");
    if !library.is_file() {
        return Err(fail(
            "the licenses of the standard library are missing. Run `rustup component add \
             rust-docs`",
        ));
    }
    licenses.extra.push(("rust-std.html".into(), library));
    Ok(licenses)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::TestFolder;

    fn package(folder: &TestFolder, name: &str, license: Option<&str>) -> Package {
        Package {
            id: name.to_owned(),
            name: name.to_owned(),
            version: "1.0.0".to_owned(),
            license: license.map(str::to_owned),
            license_file: None,
            authors: vec!["Ana".to_owned()],
            source: Some("registry".to_owned()),
            manifest_path: folder.file(&format!("{name}/Cargo.toml"), ""),
        }
    }

    #[test]
    fn expressions_are_read_as_spdx_writes_them() {
        let has = |license: &str| ["MIT", "Unicode-3.0", "A WITH b"].contains(&license);
        for (expression, expected) in [
            ("MIT", Some(true)),
            ("GPL-3.0 OR MIT", Some(true)),
            ("Apache-2.0/MIT", Some(true)),
            ("MIT AND GPL-3.0", Some(false)),
            ("(MIT OR Apache-2.0) AND Unicode-3.0", Some(true)),
            ("(GPL-3.0 OR Apache-2.0) AND MIT", Some(false)),
            ("A WITH b", Some(true)),
            ("A", Some(false)),
            ("MIT OR", None),
            ("(MIT", None),
            ("MIT MIT", None),
        ] {
            assert_eq!(satisfied(expression, &has), expected, "{expression}");
        }
    }

    #[test]
    fn a_crate_without_a_known_license_stops_the_package() {
        let folder = TestFolder::new("unknown");
        for (license, file) in [
            (None, None),
            (None, Some("LICENSE")),
            (Some("BSD-3-Clause"), None),
            (Some("Zlib"), None),
            (Some("GPL-3.0"), Some("LICENSE")),
            (Some("MIT AND Fancy-1.0"), Some("LICENSE")),
            (None, Some("NOTICE")),
        ] {
            let package = package(&folder, "strange", license);
            if let Some(file) = file {
                folder.file(&format!("strange/{file}"), "words");
            }
            let error = collect(&[package]).unwrap_err().to_string();
            assert!(error.contains("strange 1.0.0"), "{license:?}: {error}");
            fs::remove_dir_all(folder.0.join("strange")).unwrap();
        }
    }

    #[test]
    fn an_undeclared_license_is_known_only_by_name_and_version() {
        let folder = TestFolder::new("undeclared");
        let package = package(&folder, "quiet", None);
        let known = |name, version| declared(&package, &[(name, version, "MIT")]);
        assert_eq!(known("quiet", "1.0.0"), Some("MIT"));
        assert_eq!(known("quiet", "2.0.0"), None);
        assert_eq!(known("loud", "1.0.0"), None);
    }

    #[test]
    fn texts_come_from_the_crate_or_from_the_standard_ones_and_appear_once() {
        let folder = TestFolder::new("texts");
        let both = "MIT OR Apache-2.0";
        let with_file = package(&folder, "a", Some(both));
        folder.file("a/LICENSE-MIT", "Same words\r\n");
        let twin = package(&folder, "b", Some("Zlib"));
        folder.file("b/license.md", "Same words\n");
        folder.file("b/LICENSES/other.txt", "Other words");
        let bare = package(&folder, "c", Some(both));
        let apache = package(&folder, "d", Some("Apache-2.0"));
        let mozilla = package(&folder, "e", Some("MPL-2.0"));
        folder.file("e/LICENSE", "Mozilla words");
        let licenses = collect(&[with_file, twin, bare, apache, mozilla]).unwrap();
        let text = licenses.text();
        assert_eq!(text.matches("Same words").count(), 1);
        assert!(text.contains("Usado por: a 1.0.0, b 1.0.0"), "{text}");
        assert!(text.contains("Other words"));
        assert!(text.contains("MIT License\n\nCopyright (c) Ana"));
        assert!(text.contains("Apache License") && text.contains("Copyright Ana"));
        assert!(text.contains("https://crates.io/crates/e/1.0.0"), "{text}");
    }

    #[test]
    fn the_fonts_bring_their_own_licenses() {
        let folder = TestFolder::new("fonts");
        let expression = "(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0";
        let fonts = package(&folder, FONTS_CRATE, Some(expression));
        folder.file(&format!("{FONTS_CRATE}/fonts/OFL.txt"), "ofl");
        let error = collect(std::slice::from_ref(&fonts))
            .unwrap_err()
            .to_string();
        assert!(error.contains("UFL.txt"), "{error}");
        folder.file(&format!("{FONTS_CRATE}/fonts/UFL.txt"), "ufl");
        folder.file(&format!("{FONTS_CRATE}/fonts/a.ttf"), "font");
        let licenses = collect(&[fonts]).unwrap();
        let out = folder.0.join("out");
        licenses.write(&out).unwrap();
        assert!(out.join("licencas/fontes/OFL.txt").is_file());
        assert!(out.join("licencas/fontes/UFL.txt").is_file());
        assert!(!out.join("licencas/fontes/a.ttf").exists());
        let text = fs::read_to_string(out.join("LICENCAS.txt")).unwrap();
        assert!(text.contains("MIT License") && text.contains("licencas/fontes"));
    }

    #[test]
    fn only_what_goes_into_the_program_is_listed() {
        let metadata: Metadata = serde_json::from_str(
            r#"{"packages": [
                {"id": "p", "name": "quilha-player", "version": "1", "license": null,
                 "license_file": null, "source": null, "manifest_path": "p"},
                {"id": "o", "name": "ours", "version": "1", "license": null,
                 "license_file": null, "source": null, "manifest_path": "o"},
                {"id": "a", "name": "a", "version": "1", "license": "MIT",
                 "license_file": null, "source": "r", "manifest_path": "a"},
                {"id": "d", "name": "d", "version": "1", "license": "MIT",
                 "license_file": null, "source": "r", "manifest_path": "d"}
            ], "resolve": {"nodes": [
                {"id": "p", "deps": [
                    {"pkg": "o", "dep_kinds": [{"kind": null}]},
                    {"pkg": "d", "dep_kinds": [{"kind": "dev"}, {"kind": "build"}]}]},
                {"id": "o", "deps": [{"pkg": "a", "dep_kinds": [{"kind": null}]}]},
                {"id": "a", "deps": []}, {"id": "d", "deps": []}
            ]}}"#,
        )
        .unwrap();
        let crates = crates_of(&metadata, "quilha-player").unwrap();
        let names: Vec<_> = crates.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["a"]);
    }
}
