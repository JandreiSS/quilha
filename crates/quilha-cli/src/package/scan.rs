//! Looks for paths of this machine in the files of a package.
//!
//! Each file is read three ways, as UTF-8 and as UTF-16 from either of the two
//! first bytes, and each way is searched with `\`, `/` and doubled ones taken
//! for the same, without regard to upper and lower case.

use std::fs;
use std::path::{Path, PathBuf};

use super::build::Folders;
use super::{io_fail, walk};
use crate::CliError;

/// Shorter ones, such as `/` or `C:`, say nothing about anyone.
const SHORTEST: usize = 4;

/// What must not be in a package, each with what it is.
pub(super) struct Needles(Vec<(Vec<u8>, &'static str)>);

impl Needles {
    fn new(folders: &Folders, root: &Path) -> Self {
        let mut needles = Vec::new();
        let mut add = |text: String, what| {
            let text = fold(text.chars().map(|c| (0, Ok(c)))).0;
            let known = needles.iter().any(|(needle, _)| *needle == text);
            if text.len() >= SHORTEST && !known {
                needles.push((text, what));
            }
        };
        for (folder, what) in [
            (root, "the folder of the repository"),
            (&folders.cargo_home, "CARGO_HOME"),
            (&folders.rustup_home, "RUSTUP_HOME"),
            (&folders.home, "the folder of the user"),
        ] {
            add(folder.to_string_lossy().into_owned(), what);
        }
        if let Some(user) = folders.home.file_name() {
            // Between separators: alone it could be any word.
            add(
                format!("/{}/", user.to_string_lossy()),
                "the name of the user",
            );
        }
        Self(needles)
    }

    pub fn of_this_machine(root: &Path) -> Result<Self, CliError> {
        Ok(Self::new(&Folders::of_this_machine()?, root))
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Finding {
    /// From the folder of the package.
    pub file: PathBuf,
    /// In bytes, from the start of the file.
    pub offset: usize,
    /// Not the path itself, which would end up in logs.
    pub what: &'static str,
}

/// A character, or a byte that is not part of any.
type Unit = (usize, Result<char, u8>);

/// In lower case and with each run of separators as one `/`, along with where
/// each byte came from.
fn fold(units: impl Iterator<Item = Unit>) -> (Vec<u8>, Vec<usize>) {
    let (mut text, mut offsets) = (Vec::new(), Vec::new());
    for (offset, unit) in units {
        match unit {
            Ok('\\' | '/') => {
                if text.last() != Some(&b'/') {
                    text.push(b'/');
                }
            }
            Ok(c) => {
                let mut bytes = [0; 4];
                for lower in c.to_lowercase() {
                    text.extend_from_slice(lower.encode_utf8(&mut bytes).as_bytes());
                }
            }
            Err(byte) => text.push(byte),
        }
        offsets.resize(text.len(), offset);
    }
    (text, offsets)
}

fn utf8(bytes: &[u8]) -> impl Iterator<Item = Unit> + '_ {
    let mut start = 0;
    bytes.utf8_chunks().flat_map(move |chunk| {
        let from = start;
        let valid = chunk.valid();
        start += valid.len() + chunk.invalid().len();
        let characters = valid.char_indices().map(move |(at, c)| (from + at, Ok(c)));
        let rest = from + valid.len();
        let others = chunk.invalid().iter().enumerate();
        characters.chain(others.map(move |(at, &byte)| (rest + at, Err(byte))))
    })
}

/// The pairs of bytes from `first` on, as little-endian UTF-16.
fn utf16(bytes: &[u8], first: usize) -> impl Iterator<Item = Unit> + '_ {
    let (pairs, _) = bytes.get(first..).unwrap_or_default().as_chunks::<2>();
    pairs.iter().enumerate().map(move |(at, &pair)| {
        let unit = u16::from_le_bytes(pair);
        // Half of a surrogate pair ends a match, as any other character would.
        let c = char::from_u32(unit.into()).unwrap_or('\u{fffd}');
        (first + 2 * at, Ok(c))
    })
}

fn position(text: &[u8], needle: &[u8]) -> Option<usize> {
    let &first = needle.first()?;
    let last = text.len().checked_sub(needle.len())?;
    (0..=last).find(|&at| text[at] == first && text[at..].starts_with(needle))
}

/// The first of each needle in `bytes`, by where it is.
fn search(bytes: &[u8], needles: &Needles) -> Vec<(usize, &'static str)> {
    let mut found: Vec<Option<usize>> = vec![None; needles.0.len()];
    let views: [Box<dyn Iterator<Item = Unit> + '_>; 3] = [
        Box::new(utf8(bytes)),
        Box::new(utf16(bytes, 0)),
        Box::new(utf16(bytes, 1)),
    ];
    for view in views {
        let (text, offsets) = fold(view);
        for ((needle, _), found) in needles.0.iter().zip(&mut found) {
            if let Some(at) = position(&text, needle) {
                let offset = offsets[at];
                *found = Some(found.map_or(offset, |old| old.min(offset)));
            }
        }
    }
    let mut all: Vec<_> = found
        .into_iter()
        .zip(&needles.0)
        .filter_map(|(offset, (_, what))| Some((offset?, *what)))
        .collect();
    all.sort_unstable();
    all
}

/// Every file below `folder` with a path of this machine in it.
pub(super) fn find_personal_paths(
    folder: &Path,
    needles: &Needles,
) -> Result<Vec<Finding>, CliError> {
    let mut findings = Vec::new();
    for file in walk(folder)? {
        let bytes = fs::read(&file).map_err(|e| io_fail("read", &file, &e))?;
        let relative = file.strip_prefix(folder).unwrap_or(&file).to_owned();
        // The names of the files travel too.
        let name = relative.to_string_lossy();
        let in_name = search(format!("/{name}/").as_bytes(), needles);
        let in_bytes = search(&bytes, needles);
        findings.extend(
            in_name
                .into_iter()
                .map(|(_, what)| (0, what))
                .chain(in_bytes)
                .map(|(offset, what)| Finding {
                    file: relative.clone(),
                    offset,
                    what,
                }),
        );
    }
    Ok(findings)
}

pub(super) fn describe(found: &[Finding]) -> String {
    let lines: Vec<_> = found
        .iter()
        .map(|finding| {
            format!(
                "  {} at byte {}: {}",
                finding.file.display(),
                finding.offset,
                finding.what
            )
        })
        .collect();
    format!(
        "the package would carry paths of this machine, so it was not made:\n{}\nTake them out \
         of the files, or report it if they are in the program",
        lines.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::TestFolder;

    fn needles() -> Needles {
        let folders = Folders {
            home: r"C:\Users\Zé Ninguém".into(),
            cargo_home: r"D:\tools\cargo".into(),
            rustup_home: r"D:\tools\rustup".into(),
        };
        Needles::new(&folders, Path::new(r"E:\work\quilha"))
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// Between bytes that are not text, as in a program.
    fn binary(inside: &[u8]) -> Vec<u8> {
        [&[0xff, 0x00, 0xfe][..], inside, &[0xff, 0x80]].concat()
    }

    #[test]
    fn planted_paths_are_found_however_they_are_written() {
        for planted in [
            r"C:\Users\Zé Ninguém\x.rs",
            r"c:/users/zé ninguém/x.rs",
            r"C:\\Users\\Zé Ninguém",
            r"C:/USERS\ZÉ NINGUÉM",
            r"at d:\Tools\Cargo\registry",
            r"D:/tools/rustup",
            r"E:\\work\\Quilha\\crates",
            r"/home/zé ninguém/x",
            r"x\Zé Ninguém\y",
        ] {
            for bytes in [planted.as_bytes().to_vec(), wide(planted)] {
                // At an even and at an odd place.
                for padding in [&b""[..], b"\x01"] {
                    let file = binary(&[padding, &bytes].concat());
                    assert!(!search(&file, &needles()).is_empty(), "{planted}");
                }
            }
        }
    }

    #[test]
    fn what_only_looks_alike_is_left_alone() {
        for innocent in [
            "Zé Ninguém",
            "/Zé Ninguéme/",
            r"C:\Users\",
            "D:/tools/",
            "quilha",
            r"crates\quilha-1.0\src",
        ] {
            for bytes in [innocent.as_bytes().to_vec(), wide(innocent)] {
                assert_eq!(search(&binary(&bytes), &needles()), [], "{innocent}");
            }
        }
    }

    #[test]
    fn a_finding_says_where_without_saying_the_path() {
        let folder = TestFolder::new("scan");
        folder.file("clean.txt", "nothing here");
        let mut program = binary(b"some code ");
        let offset = program.len();
        program.extend_from_slice(&wide(r"D:\tools\cargo"));
        folder.file("data/program.bin", &program);
        let found = find_personal_paths(&folder.0, &needles()).unwrap();
        assert_eq!(
            found,
            [Finding {
                file: Path::new("data").join("program.bin"),
                offset,
                what: "CARGO_HOME",
            }]
        );
        let said = describe(&found);
        assert!(said.contains("program.bin") && said.contains(&offset.to_string()));
        assert!(!said.to_lowercase().contains("tools"), "{said}");
    }

    #[test]
    fn short_folders_are_not_looked_for() {
        let folders = Folders {
            home: "/r".into(),
            cargo_home: "/".into(),
            rustup_home: "/x".into(),
        };
        let needles = Needles::new(&folders, Path::new("/q"));
        assert_eq!(search(b"/r/ /x/ /q/", &needles), []);
    }
}
