//! Looks for paths of this machine in the files of a package.
//!
//! Each file is read three ways, as UTF-8 and as UTF-16 from either of the two
//! first bytes, and once more with the `%XX` of URIs decoded. Each way is
//! searched with `\`, `/` and doubled ones taken for the same, without regard to
//! upper and lower case. PNG images, also inside other files, may not bring
//! blocks of metadata, which can be compressed or in another encoding.

use std::fs;
use std::path::{Path, PathBuf};

use super::build::Folders;
use super::{io_fail, walk};
use crate::CliError;

/// Shorter ones, such as `/` or `C:`, say nothing about anyone.
const SHORTEST: usize = 4;

/// Names of users that are also everyday words in paths. Such a name is only
/// looked for as part of the folder of the user.
const COMMON_NAMES: &[&str] = &[
    "admin",
    "administrator",
    "assets",
    "build",
    "code",
    "crates",
    "data",
    "default",
    "docker",
    "game",
    "guest",
    "home",
    "local",
    "owner",
    "player",
    "public",
    "root",
    "runner",
    "rust",
    "target",
    "temp",
    "test",
    "tests",
    "ubuntu",
    "user",
    "users",
    "work",
];

struct Needle {
    text: Vec<u8>,
    what: &'static str,
    /// It only counts where a path can start, not in the middle of another.
    starts: bool,
}

/// What must not be in a package.
pub(super) struct Needles(Vec<Needle>);

impl Needles {
    fn new(folders: &Folders, root: &Path) -> Self {
        let mut needles: Vec<Needle> = Vec::new();
        let mut add = |text: Vec<u8>, what, starts| {
            if !needles.iter().any(|needle| needle.text == text) {
                needles.push(Needle { text, what, starts });
            }
        };
        let folded = |text: &str| fold(text.chars().map(|c| (0, Ok(c)))).0;
        for (folder, what) in [
            (root, "the folder of the repository"),
            (&folders.cargo_home, "CARGO_HOME"),
            (&folders.rustup_home, "RUSTUP_HOME"),
            (&folders.home, "the folder of the user"),
        ] {
            let mut text = folded(&folder.to_string_lossy());
            if text.len() < SHORTEST {
                continue;
            }
            // A folder right under the root, such as `/root`, is also the end of
            // many a path that is nobody's.
            let below = text.split(|&b| b == b'/');
            let shallow = below
                .filter(|p| !p.is_empty() && !p.ends_with(b":"))
                .count()
                < 2;
            if shallow && text.last() != Some(&b'/') {
                text.push(b'/');
            }
            add(text, what, shallow);
        }
        // Not `file_name`, which on Linux does not take `\` for a separator.
        let home = folders.home.to_string_lossy();
        if let Some(user) = home.rsplit(['/', '\\']).find(|part| !part.is_empty()) {
            let distinctive = user.chars().count() >= SHORTEST
                && !COMMON_NAMES.contains(&user.to_lowercase().as_str());
            // Between separators: alone it could be any word.
            if distinctive {
                add(folded(&format!("/{user}/")), "the name of the user", false);
            }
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

/// The bytes with each `%XX` taken for the byte it stands for, and where each
/// came from.
fn percent_decoded(bytes: &[u8]) -> (Vec<u8>, Vec<usize>) {
    let digit = |b: u8| char::from(b).to_digit(16);
    let (mut text, mut offsets) = (Vec::new(), Vec::new());
    let mut at = 0;
    while at < bytes.len() {
        let escaped = match bytes.get(at..at + 3) {
            Some(&[b'%', high, low]) => digit(high).zip(digit(low)),
            _ => None,
        };
        offsets.push(at);
        match escaped {
            Some((high, low)) => {
                text.push((high * 16 + low) as u8);
                at += 3;
            }
            None => {
                text.push(bytes[at]);
                at += 1;
            }
        }
    }
    (text, offsets)
}

fn position(text: &[u8], needle: &Needle) -> Option<usize> {
    let &first = needle.text.first()?;
    let last = text.len().checked_sub(needle.text.len())?;
    let in_a_name = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
    (0..=last).find(|&at| {
        text[at] == first
            && text[at..].starts_with(&needle.text)
            && !(needle.starts && at > 0 && in_a_name(text[at - 1]))
    })
}

/// The first of each needle in `bytes`, by where it is.
fn search(bytes: &[u8], needles: &Needles) -> Vec<(usize, &'static str)> {
    let mut found: Vec<Option<usize>> = vec![None; needles.0.len()];
    let mut look = |(text, offsets): (Vec<u8>, Vec<usize>)| {
        for (needle, found) in needles.0.iter().zip(&mut found) {
            if let Some(at) = position(&text, needle) {
                let offset = offsets[at];
                *found = Some(found.map_or(offset, |old| old.min(offset)));
            }
        }
    };
    look(fold(utf8(bytes)));
    look(fold(utf16(bytes, 0)));
    look(fold(utf16(bytes, 1)));
    if bytes.contains(&b'%') {
        let (decoded, from) = percent_decoded(bytes);
        let (text, offsets) = fold(utf8(&decoded));
        look((text, offsets.into_iter().map(|at| from[at]).collect()));
    }
    let mut all: Vec<_> = found
        .into_iter()
        .zip(&needles.0)
        .filter_map(|(offset, needle)| Some((offset?, needle.what)))
        .collect();
    all.sort_unstable();
    all
}

/// The blocks of metadata of the PNG images in `bytes`, which may be a PNG or a
/// file that carries some, such as a GLB.
fn png_metadata(bytes: &[u8]) -> Vec<(usize, &'static str)> {
    // The signature and the start of the header, which every PNG has: the
    // program has the signature alone, to know the files it reads.
    const START: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR";
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = bytes[from..].windows(START.len()).position(|w| w == START) {
        let mut chunk = from + at + 8;
        from += at + START.len();
        while let Some(&[a, b, c, d, ref kind @ ..]) = bytes.get(chunk..chunk + 8) {
            let what = match kind {
                b"tEXt" => "a PNG with a tEXt block",
                b"zTXt" => "a PNG with a zTXt block",
                b"iTXt" => "a PNG with an iTXt block",
                b"eXIf" => "a PNG with an eXIf block",
                b"IEND" => break,
                _ => "",
            };
            if !what.is_empty() {
                found.push((chunk, what));
            }
            // Length, name, contents and checksum.
            let length = u32::from_be_bytes([a, b, c, d]) as usize;
            chunk = chunk.saturating_add(length).saturating_add(12);
        }
    }
    found
}

/// Every file below `folder` with a path of this machine in it, or with a place
/// where one could hide.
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
        let mut in_bytes = search(&bytes, needles);
        in_bytes.extend(png_metadata(&bytes));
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
        "the package could carry paths of this machine, so it was not made:\n{}\nTake them out \
         of the files (save a PNG without metadata), or report it if they are in the program",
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
    fn paths_written_as_uris_are_found() {
        for planted in [
            "file:///C:/Users/Z%C3%A9%20Ningu%C3%A9m/a.png",
            "file:///c%3a/users/z%c3%a9%20ningu%c3%a9m",
            "D%3A%5Ctools%5Ccargo%5Cregistry",
        ] {
            let found = search(&binary(planted.as_bytes()), &needles());
            assert!(!found.is_empty(), "{planted}");
        }
        // Where it is in the file, not in what it was decoded to.
        let found = search(b"%41%41 D:/tools/c%61rgo", &needles());
        assert_eq!(found, [(7, "CARGO_HOME")]);
        assert_eq!(search(b"100% %zz %4", &needles()), []);
    }

    fn needles_of(home: &str, root: &str) -> Needles {
        let folders = Folders {
            home: home.into(),
            cargo_home: format!("{home}/.cargo").into(),
            rustup_home: format!("{home}/.rustup").into(),
        };
        Needles::new(&folders, Path::new(root))
    }

    #[test]
    fn a_short_or_common_folder_of_the_user_does_not_accuse_everyone() {
        let needles = needles_of("/root", "/srv/quilha");
        for innocent in [
            "crates/x/src/root.rs",
            "crates/x/src/root/mod.rs",
            "quilha/root/a",
            "/rootfs/etc",
            "the /root of the tree",
        ] {
            assert_eq!(
                search(&binary(innocent.as_bytes()), &needles),
                [],
                "{innocent}"
            );
        }
        for planted in ["/root/x.rs", "at /root/.cargo/registry", "file:///root/a"] {
            let found = search(&binary(planted.as_bytes()), &needles);
            assert!(!found.is_empty(), "{planted}");
        }

        let needles = needles_of("/home/lib", "/srv/quilha");
        assert_eq!(search(b"crates/lib/x.rs /lib/ld.so", &needles), []);
        assert!(!search(b"x/home/lib/a", &needles).is_empty());
        // Short names are not looked for alone either, but distinctive ones are.
        let needles = needles_of("/home/ana", "/srv/quilha");
        assert_eq!(search(b"/ana/x", &needles), []);
        let needles = needles_of("/home/joana", "/srv/quilha");
        assert_eq!(
            search(b"x/joana/y", &needles),
            [(1, "the name of the user")]
        );
    }

    fn png(kinds: &[&str]) -> Vec<u8> {
        let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
        for kind in [&["IHDR"], kinds, &["IEND"]].concat() {
            let length: u32 = if kind == "IHDR" { 13 } else { 3 };
            file.extend_from_slice(&length.to_be_bytes());
            file.extend_from_slice(kind.as_bytes());
            file.resize(file.len() + length as usize + 4, 0);
        }
        file
    }

    #[test]
    fn a_png_with_metadata_is_refused_wherever_it_is() {
        for kind in ["tEXt", "zTXt", "iTXt", "eXIf"] {
            let inside = binary(&[png(&["IDAT"]), png(&["IDAT", kind])].concat());
            let found = png_metadata(&inside);
            assert!(
                matches!(found[..], [(_, what)] if what.contains(kind)),
                "{kind}: {found:?}"
            );
        }
        assert_eq!(png_metadata(&png(&["gAMA", "IDAT"])), []);
        // The signature alone, as the decoder has it, and a length beyond the file.
        assert_eq!(png_metadata(b"\x89PNG\r\n\x1a\n then tEXt"), []);
        let mut broken = png(&["IDAT"]);
        broken[33..37].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(png_metadata(&broken), []);

        let folder = TestFolder::new("png");
        folder.file("data/a.png", png(&["zTXt"]));
        let found = find_personal_paths(&folder.0, &needles()).unwrap();
        assert_eq!(found[0].what, "a PNG with a zTXt block");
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
