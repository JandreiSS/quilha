//! New versions of an installed editor: finding one, fetching it, and putting it
//! in the place of this one.
//!
//! Nothing is believed before its signature is checked with [`KEY`]. The other
//! half of the key signs the releases, in `.github/workflows/release.yml`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;

use crate::packs::{self, Pack};
use crate::texts::{self, Message, note};

/// Where the releases are.
pub const RELEASES: &str = "https://github.com/JandreiSS/quilha/releases";
const KEY: &str = "RWQARbNZTwiURrNEYz+3iJ6Rw0DrMF/N6kpl/C/BJ/mdXQFgRll1Rzt6";
/// Beside the program, in what is given to people: how it was installed.
const MARKER: &str = "installed";
/// What tells the last version, with its signature in another file.
const NEWS: &str = "latest.ron";
/// Of the temporary folders with an installer.
const FOLDER: &str = "quilha-update-";
const MOST_NEWS: u64 = 64 << 10;
const MOST_BYTES: u64 = 1 << 30;

/// How this program came to this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installed {
    /// By the installer of Windows.
    Setup,
    /// It is a single file, which is here.
    AppImage(PathBuf),
}

impl Installed {
    /// `None` when it was compiled here, which nothing should replace.
    pub fn here() -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        let how = fs::read_to_string(program.with_file_name(MARKER)).ok()?;
        match how.trim() {
            "windows" => Some(Self::Setup),
            "appimage" => Some(Self::AppImage(std::env::var_os("APPIMAGE")?.into())),
            _ => None,
        }
    }

    fn asset(&self) -> &'static str {
        match self {
            Self::Setup => "Quilha-Setup.exe",
            Self::AppImage(_) => "Quilha-x86_64.AppImage",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Number([u32; 3]);

impl Number {
    /// Of `1.2.3`, and nothing else: it goes in addresses and in names of files.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| {
            let digits = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
            digits.then(|| part.parse().ok()).flatten()
        });
        let number = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self(number))
    }

    pub fn of_this() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Self([0; 3]))
    }
}

impl std::fmt::Display for Number {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(to, "{major}.{minor}.{patch}")
    }
}

/// The file [`NEWS`].
#[derive(Deserialize)]
struct News {
    version: String,
    notes_en: String,
    notes_pt: String,
}

/// A version that is newer than this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub number: Number,
    pub notes: Message,
}

/// An installer whose signature is right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    file: PathBuf,
}

/// Where new versions come from.
#[derive(Clone, Debug)]
pub struct Source {
    base: String,
    /// The only protocol that may be used, also after being sent elsewhere.
    protocol: &'static str,
    key: String,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            base: RELEASES.to_owned(),
            protocol: "=https",
            key: KEY.to_owned(),
        }
    }
}

impl Source {
    /// The releases, or else the copy of them that `QUILHA_UPDATES` tells.
    pub fn chosen() -> Self {
        match std::env::var("QUILHA_UPDATES") {
            Ok(address) if address.starts_with("file://") => Self::folder(&address),
            _ => Self::default(),
        }
    }

    /// A copy of the releases in a folder, by its `file://` address. For trying an
    /// update before it is published: the signatures are checked just the same.
    pub fn folder(address: &str) -> Self {
        Self {
            base: address.trim_end_matches('/').to_owned(),
            protocol: "=file",
            ..Self::default()
        }
    }

    /// The last release, if it is newer than `current`.
    pub fn look(&self, current: Number) -> Result<Option<Release>, Message> {
        let from = format!("{}/latest/download/{NEWS}", self.base);
        let news = self.read(&from)?;
        let signature = self.read(&format!("{from}.minisig"))?;
        self.check(&news, &signature, &format!("quilha {NEWS}"))?;
        let strange = || Message::from(note::UPDATE_STRANGE);
        let news = String::from_utf8(news).map_err(|_| strange())?;
        let news: News = ron::from_str(&news).map_err(|error| {
            tracing::warn!("{NEWS} cannot be read: {error}");
            strange()
        })?;
        let number = Number::parse(&news.version).ok_or_else(strange)?;
        let notes = Message::new(news.notes_en, news.notes_pt);
        Ok((number > current).then_some(Release { number, notes }))
    }

    /// Brings the installer of a release and checks it.
    pub fn fetch(&self, number: Number, installed: &Installed) -> Result<Fetched, Message> {
        let asset = installed.asset();
        let from = format!("{}/download/v{number}/{asset}", self.base);
        let signature = self.read(&format!("{from}.minisig"))?;
        let file = match installed {
            Installed::Setup => {
                let folder = format!("{FOLDER}{number}-{}", std::process::id());
                let folder = std::env::temp_dir().join(folder);
                // What was there could change what the installer does.
                let _ = fs::remove_dir_all(&folder);
                fs::create_dir(&folder).map_err(|error| cannot_write(&folder, &error))?;
                folder.join(asset)
            }
            // Beside the one it replaces, as only then it is replaced at once.
            Installed::AppImage(place) => {
                let mut name = place.as_os_str().to_owned();
                name.push(".new");
                PathBuf::from(name)
            }
        };
        let about = format!("quilha {number} {asset}");
        self.bring(&from, &signature, &about, &file)?;
        Ok(Fetched { file })
    }

    /// Whether there is somewhere to bring packs of animations from.
    fn has_packs(&self) -> bool {
        packs::PUBLISHED || self.protocol == "=file"
    }

    /// Brings a pack of animations to a file, which is only there once it is whole
    /// and has the right signature.
    pub(crate) fn fetch_pack(&self, pack: &Pack, to: &Path) -> Result<(), Message> {
        if !self.has_packs() {
            return Err(note::PACKS_NOT_YET.into());
        }
        let (release, name) = (packs::RELEASE, pack.file());
        let from = format!("{}/download/{release}/{name}", self.base);
        let fetched = || -> Result<(), Message> {
            let signature = self.read(&format!("{from}.minisig"))?;
            let folder = to.parent().unwrap_or(Path::new(""));
            fs::create_dir_all(folder).map_err(|error| cannot_write(folder, &error))?;
            let part = to.with_extension("part");
            self.bring(
                &from,
                &signature,
                &format!("quilha {release} {name}"),
                &part,
            )?;
            fs::rename(&part, to).map_err(|error| {
                // Tried again from the start.
                let _ = fs::remove_file(&part);
                cannot_write(to, &error)
            })
        };
        fetched().map_err(|error: Message| {
            // Those of the updates speak of versions.
            if error == note::UPDATE_NO_NETWORK.into() {
                note::PACK_NO_NETWORK.into()
            } else if error == note::UPDATE_NOT_OURS.into() {
                note::PACK_NOT_OURS.into()
            } else {
                error
            }
        })
    }

    /// Brings `from` to `file`, which does not stay if the signature is of
    /// something else than `about`.
    fn bring(&self, from: &str, signature: &[u8], about: &str, file: &Path) -> Result<(), Message> {
        // Here, for `curl` does not tell this from being without a network.
        fs::File::create(file).map_err(|error| cannot_write(file, &error))?;
        let fetched = self
            .curl(from, MOST_BYTES, Some(file))
            .and_then(|_| fs::read(file).map_err(|error| cannot_write(file, &error)))
            .and_then(|bytes| self.check(&bytes, signature, about));
        if fetched.is_err() {
            // It may not even be there.
            let _ = fs::remove_file(file);
        }
        fetched
    }

    /// `about` is what the signature has to say that `bytes` are. Else an old
    /// installer, which is also signed, could pass for a new one.
    fn check(&self, bytes: &[u8], signature: &[u8], about: &str) -> Result<(), Message> {
        let wrong = |why: &dyn std::fmt::Display| {
            tracing::error!("refused the signature of {about:?}: {why}");
            Message::from(note::UPDATE_NOT_OURS)
        };
        let signature = std::str::from_utf8(signature).map_err(|error| wrong(&error))?;
        let signature = Signature::decode(signature).map_err(|error| wrong(&error))?;
        let key = PublicKey::from_base64(&self.key).map_err(|error| wrong(&error))?;
        key.verify(bytes, &signature, false)
            .map_err(|error| wrong(&error))?;
        if signature.trusted_comment() != about {
            return Err(wrong(&"it is of something else"));
        }
        Ok(())
    }

    fn read(&self, address: &str) -> Result<Vec<u8>, Message> {
        self.curl(address, MOST_NEWS, None)
    }

    /// Windows and nearly every Linux bring `curl`, which knows the certificates
    /// and the proxies of the system.
    fn curl(&self, address: &str, most: u64, to: Option<&Path>) -> Result<Vec<u8>, Message> {
        let mut curl = Command::new(curl_program());
        curl.args(["--fail", "--silent", "--show-error", "--location"])
            .args(["--proto", self.protocol, "--proto-redir", self.protocol])
            .args(["--connect-timeout", "10", "--max-filesize"])
            .arg(most.to_string())
            // Too slow for half a minute is stopped.
            .args(["--speed-limit", "1000", "--speed-time", "30"]);
        if let Some(to) = to {
            curl.arg("--output").arg(to);
        }
        curl.arg("--").arg(address).stdin(Stdio::null());
        without_console(&mut curl);
        let output = curl.output().map_err(|error| {
            tracing::warn!("could not run curl: {error}");
            Message::from(note::UPDATE_NO_CURL)
        })?;
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            tracing::warn!("could not read {address}: {}", said.trim());
            // Its number for what it cannot write.
            if let (Some(23), Some(to)) = (output.status.code(), to) {
                return Err(cannot_write(to, &io::Error::other(said.trim().to_owned())));
            }
            return Err(note::UPDATE_NO_NETWORK.into());
        }
        Ok(output.stdout)
    }
}

impl Fetched {
    /// Puts the new version in place and opens it. This program has to end right
    /// after it.
    pub fn install(self, installed: &Installed) -> io::Result<()> {
        match installed {
            Installed::Setup => {
                // It waits for this program and opens the new one.
                Command::new(&self.file)
                    .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/update=1"])
                    .spawn()?;
            }
            Installed::AppImage(place) => {
                fs::set_permissions(&self.file, fs::metadata(place)?.permissions())?;
                fs::rename(&self.file, place)?;
                Command::new(place).stdin(Stdio::null()).spawn()?;
            }
        }
        Ok(())
    }
}

/// Removes the installers of updates that are over. One of the last hour may
/// still be in use.
pub(crate) fn clean_up() {
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with(FOLDER);
        if ours && entry.metadata().is_ok_and(|folder| is_old(&folder)) {
            // The next time, if it does not go now.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn is_old(folder: &fs::Metadata) -> bool {
    let age = folder.modified().ok().and_then(|time| time.elapsed().ok());
    folder.is_dir() && age.is_some_and(|age| age.as_secs() > 3600)
}

fn cannot_write(path: &Path, error: &io::Error) -> Message {
    Message::of(|language| texts::update_not_written(language, path, error))
}

/// By its whole path in Windows, so that no other takes its name.
fn curl_program() -> PathBuf {
    match std::env::var_os("SystemRoot").filter(|_| cfg!(windows)) {
        Some(root) => Path::new(&root).join("System32").join("curl.exe"),
        None => "curl".into(),
    }
}

/// Else a black window would blink.
pub(crate) fn without_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texts::Language;

    /// The key of `tests/data/update`, which signs nothing else.
    const TEST_KEY: &str = include_str!("../tests/data/update/key.pub");

    fn data() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/update")
    }

    /// Releases in a folder of their own, to be spoiled at will.
    struct Releases(PathBuf);

    impl Releases {
        fn new(name: &str) -> Self {
            let name = format!("quilha-releases-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            for (from, to) in [("latest", "latest/download"), ("v9.8.7", "download/v9.8.7")] {
                fs::create_dir_all(folder.join(to)).unwrap();
                for entry in fs::read_dir(data().join(from)).unwrap() {
                    let entry = entry.unwrap();
                    fs::copy(entry.path(), folder.join(to).join(entry.file_name())).unwrap();
                }
            }
            Self(folder)
        }

        fn source(&self) -> Source {
            let folder = self.0.to_string_lossy().replace('\\', "/");
            let address = format!("file:///{}", folder.trim_start_matches('/'));
            Source {
                key: TEST_KEY.lines().last().unwrap().to_owned(),
                ..Source::folder(&address)
            }
        }
    }

    impl Drop for Releases {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn number(text: &str) -> Number {
        Number::parse(text).unwrap()
    }

    #[test]
    fn numbers_are_compared_as_numbers() {
        assert!(number("0.10.0") > number("0.9.9"));
        assert!(number("1.0.0") > number("0.99.99"));
        assert_eq!(number("1.2.3").to_string(), "1.2.3");
        assert_eq!(Number::of_this().to_string(), env!("CARGO_PKG_VERSION"));
        for wrong in [
            "", "1", "1.2", "1.2.3.4", "v1.2.3", "1.2.+3", "1.2.3-a", "../1.2.3",
        ] {
            assert_eq!(Number::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_newer_release_is_found_and_an_equal_one_is_not() {
        let releases = Releases::new("found");
        let source = releases.source();
        let found = source.look(number("9.8.6")).unwrap().unwrap();
        assert_eq!(found.number, number("9.8.7"));
        assert_eq!(found.notes.get(Language::Portuguese), "Mais rápida.");
        assert_eq!(found.notes.get(Language::English), "Faster.");
        assert_eq!(source.look(number("9.8.7")).unwrap(), None);
        assert_eq!(source.look(number("10.0.0")).unwrap(), None);
    }

    #[test]
    fn what_was_changed_is_refused() {
        let releases = Releases::new("changed");
        let news = releases.0.join("latest/download/latest.ron");
        let text = fs::read_to_string(&news).unwrap().replace("9.8.7", "9.9.9");
        fs::write(&news, text).unwrap();
        let error = releases.source().look(number("0.1.0")).unwrap_err();
        assert_eq!(error, note::UPDATE_NOT_OURS.into());

        let releases = Releases::new("other-key");
        let other = Source {
            key: KEY.to_owned(),
            ..releases.source()
        };
        let error = other.look(number("0.1.0")).unwrap_err();
        assert_eq!(error, note::UPDATE_NOT_OURS.into());
    }

    #[test]
    fn an_installer_is_fetched_only_if_it_is_the_one_of_the_release() {
        let releases = Releases::new("fetched");
        let source = releases.source();
        let place = releases.0.join("Quilha.AppImage");
        fs::write(&place, "the old one").unwrap();
        let installed = Installed::AppImage(place.clone());
        let new = releases.0.join("Quilha.AppImage.new");

        let fetched = source.fetch(number("9.8.7"), &installed).unwrap();
        assert_eq!(fetched.file, new);
        assert_eq!(fs::read_to_string(&new).unwrap(), "a new Quilha\n");
        fs::remove_file(&new).unwrap();

        // Signed by us, but for another version.
        let later = releases.0.join("download/v9.9.0");
        fs::rename(releases.0.join("download/v9.8.7"), &later).unwrap();
        let error = source.fetch(number("9.9.0"), &installed).unwrap_err();
        assert_eq!(error, note::UPDATE_NOT_OURS.into());

        // Where nothing can be written, it is not told as a lack of network.
        let nowhere = Installed::AppImage(releases.0.join("missing/Quilha.AppImage"));
        let error = source.fetch(number("9.9.0"), &nowhere).unwrap_err();
        assert!(
            error
                .get(Language::English)
                .contains("could not be written")
        );

        fs::write(later.join("Quilha-x86_64.AppImage"), "something else").unwrap();
        assert!(source.fetch(number("9.9.0"), &installed).is_err());
        assert!(!new.exists(), "what was refused is not left behind");
        assert_eq!(fs::read_to_string(&place).unwrap(), "the old one");
    }

    #[test]
    fn a_pack_is_fetched_only_if_it_is_the_one_that_was_signed() {
        let releases = Releases::new("packs");
        let from = data().with_file_name("packs");
        let there = releases.0.join("download").join(packs::RELEASE);
        fs::create_dir_all(&there).unwrap();
        for name in ["quaternius-1.clip", "quaternius-1.clip.minisig"] {
            fs::copy(from.join(name), there.join(name)).unwrap();
        }
        let key = fs::read_to_string(from.join("key.pub")).unwrap();
        let source = Source {
            key: key.lines().last().unwrap().to_owned(),
            ..releases.source()
        };
        let folder = releases.0.join("project/characters");
        let [first, second] = &packs::PACKS;
        let place = folder.join(first.file());
        source.fetch_pack(first, &place).unwrap();
        assert_eq!(
            fs::read(&place).unwrap(),
            fs::read(from.join("quaternius-1.clip")).unwrap()
        );
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

        // It is not there, which is the same as being without a network.
        let other = folder.join(second.file());
        let error = source.fetch_pack(second, &other).unwrap_err();
        assert_eq!(error, note::PACK_NO_NETWORK.into());
        // One pack in the place of another.
        for end in ["clip", "clip.minisig"] {
            let name = |pack: &Pack| there.join(format!("{}.{end}", pack.id));
            fs::copy(name(first), name(second)).unwrap();
        }
        let error = source.fetch_pack(second, &other).unwrap_err();
        assert_eq!(error, note::PACK_NOT_OURS.into());
        fs::remove_file(&place).unwrap();
        fs::write(there.join(first.file()), "something else").unwrap();
        let error = source.fetch_pack(first, &place).unwrap_err();
        assert_eq!(error, note::PACK_NOT_OURS.into());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0, "nothing is left");
    }

    /// Without touching the network.
    #[test]
    fn packs_that_were_not_published_are_told_so() {
        let place = std::env::temp_dir().join("quilha-no-pack.clip");
        let error = Source::default().fetch_pack(&packs::PACKS[0], &place);
        if !packs::PUBLISHED {
            assert_eq!(error, Err(note::PACKS_NOT_YET.into()));
        }
        assert!(!place.exists());
    }

    #[test]
    fn a_program_that_was_compiled_here_is_not_installed() {
        assert_eq!(Installed::here(), None);
    }

    #[test]
    fn the_key_of_the_releases_can_be_read() {
        PublicKey::from_base64(KEY).unwrap();
        assert_eq!(Source::default().protocol, "=https");
    }
}
