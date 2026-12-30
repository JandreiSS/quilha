//! What a person chose for the editor, which is not part of any project.
//!
//! It is never worth an error: what cannot be read is as if it were not there,
//! and what cannot be written is only logged.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use quilha_engine::render::{Lighting, Resolution, Upscaler};
use serde::{Deserialize, Serialize};

use crate::gizmo::{Axes, Snap};
use crate::state::{Colliders, Editor, Options};
use crate::texts::Language;
use crate::update::Number;
use crate::window::SMALLEST;

const VERSION: u32 = 1;
/// A file of ours is much smaller.
const MAX_BYTES: u64 = 1 << 20;
/// Scenes to remember.
const MAX_RECENT: usize = 10;

/// The file `Quilha/editor.ron` of the user. What is missing in it has the
/// default value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    version: u32,
    /// `None` until one is chosen: then it is the one of the system.
    pub language: Option<Language>,
    pub axes: Axes,
    pub snapping: bool,
    /// Meters and degrees.
    pub snap: [f64; 2],
    pub colliders: Colliders,
    pub grid: bool,
    /// As chosen, also on a computer that cannot trace rays.
    #[serde(with = "by_name")]
    pub lighting: Lighting,
    #[serde(with = "by_name")]
    pub resolution: Resolution,
    /// As chosen, also on a computer without DLSS.
    #[serde(with = "by_name")]
    pub upscaler: Upscaler,
    pub panels: PanelSizes,
    /// Whole paths of scenes, from the last to the first.
    pub recent: Vec<String>,
    /// A version that the person does not want to be told about.
    pub skipped_update: Option<String>,
}

/// The renderer does not know how to save its own.
mod by_name {
    use std::fmt::Display;
    use std::str::FromStr;

    use serde::{Deserialize, Deserializer, Serializer, de};

    pub fn serialize<T: Display, S: Serializer>(value: &T, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(value)
    }

    pub fn deserialize<'de, T, D>(from: D) -> Result<T, D::Error>
    where
        T: FromStr<Err: Display>,
        D: Deserializer<'de>,
    {
        String::deserialize(from)?
            .parse()
            .map_err(de::Error::custom)
    }
}

/// How large the interface may be, in percents.
pub const SCALES: [u32; 5] = [90, 100, 110, 125, 150];

/// The sizes are in points, and `None` until a person changes them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelSizes {
    pub hierarchy: Option<f32>,
    pub inspector: Option<f32>,
    pub bottom: Option<f32>,
    pub hide_hierarchy: bool,
    pub hide_inspector: bool,
    pub hide_bottom: bool,
    pub files_in_lines: bool,
    /// One of [`SCALES`].
    pub scale: Option<u32>,
}

impl Default for Preferences {
    fn default() -> Self {
        let mut new = Self {
            version: VERSION,
            language: None,
            axes: Axes::default(),
            snapping: false,
            snap: [0.0; 2],
            colliders: Colliders::default(),
            grid: false,
            lighting: Lighting::default(),
            resolution: Resolution::default(),
            upscaler: Upscaler::default(),
            panels: PanelSizes::default(),
            recent: Vec::new(),
            skipped_update: None,
        };
        new.take(&Options::default());
        new
    }
}

impl Preferences {
    fn take(&mut self, options: &Options) {
        let Snap { meters, degrees } = options.snap;
        self.axes = options.axes;
        self.snapping = options.snapping;
        self.snap = [meters, degrees];
        self.colliders = options.colliders;
        self.grid = options.grid;
        self.lighting = options.lighting;
        self.resolution = options.resolution;
        self.upscaler = options.upscaler;
    }

    /// Anyone may have written the file.
    fn check(mut self) -> Self {
        let sane = |value: f64| value.is_finite() && value > 0.0 && value <= 1e4;
        if !self.snap.into_iter().all(sane) {
            self.snap = Self::default().snap;
        }
        let panels = &mut self.panels;
        // Each is also limited by the window that it is in.
        for (size, most) in [
            (&mut panels.hierarchy, SMALLEST.0),
            (&mut panels.inspector, SMALLEST.0),
            (&mut panels.bottom, SMALLEST.1),
        ] {
            size.take_if(|size| !sane(f64::from(*size)));
            *size = size.map(|size| size.min(most as f32));
        }
        panels.scale.take_if(|scale| !SCALES.contains(scale));
        self.recent.truncate(MAX_RECENT);
        self
    }
}

/// The preferences and their file. Only the window has one, so tests and
/// pictures neither read nor change what is of the user.
pub struct Store {
    /// `None` if nothing is to be written.
    path: Option<PathBuf>,
    preferences: Preferences,
    /// Of the interface now, chosen or not.
    language: Language,
    /// What lights the editor now, chosen or not.
    lighting: Lighting,
    /// The same for how many pixels it draws.
    resolution: Resolution,
    /// The same for who enlarges it.
    upscaler: Upscaler,
    /// The last scene that was looked at.
    scene: Option<PathBuf>,
}

impl Store {
    /// The one of the user of the system.
    pub fn user() -> Self {
        let folder = |name| std::env::var_os(name).filter(|path| !path.is_empty());
        let folder = if cfg!(windows) {
            folder("APPDATA").map(PathBuf::from)
        } else {
            let own = folder("XDG_CONFIG_HOME").map(PathBuf::from);
            own.or_else(|| Some(Path::new(&folder("HOME")?).join(".config")))
        };
        Self::at(folder.map(|folder| folder.join("Quilha/editor.ron")))
    }

    /// Without a path, nothing is kept.
    pub fn at(path: Option<PathBuf>) -> Self {
        let (preferences, ours) = path
            .as_deref()
            .map_or((Preferences::default(), false), read);
        Self {
            path: path.filter(|_| ours),
            language: preferences.language.unwrap_or_else(Language::system),
            lighting: preferences.lighting,
            resolution: preferences.resolution,
            upscaler: preferences.upscaler,
            preferences,
            scene: None,
        }
    }

    pub fn preferences(&self) -> &Preferences {
        &self.preferences
    }

    /// Of the interface: the chosen one, or else the one of the system. Once it
    /// is being used, the one it has.
    pub fn language(&self) -> Language {
        self.language
    }

    /// Gives an editor what was chosen. `language` is only for this time.
    pub fn start(&mut self, editor: &mut Editor, language: Option<Language>) {
        self.language = language.unwrap_or(self.language);
        editor.language = self.language;
        let chosen = &self.preferences;
        editor.skipped_update = chosen.skipped_update.as_deref().and_then(Number::parse);
        let [meters, degrees] = chosen.snap;
        editor.options = Options {
            axes: chosen.axes,
            snapping: chosen.snapping,
            snap: Snap { meters, degrees },
            colliders: chosen.colliders,
            grid: chosen.grid,
            lighting: chosen.lighting,
            resolution: chosen.resolution,
            upscaler: chosen.upscaler,
        };
        self.lighting = chosen.lighting;
        self.resolution = chosen.resolution;
        self.upscaler = chosen.upscaler;
    }

    /// Lights a started editor as the command asks, without choosing it.
    pub fn light_only_now(&mut self, editor: &mut Editor, lighting: Lighting) {
        self.lighting = lighting;
        editor.options.lighting = lighting;
    }

    /// The same for how many pixels it draws.
    pub fn draw_only_now(&mut self, editor: &mut Editor, resolution: Resolution) {
        self.resolution = resolution;
        editor.options.resolution = resolution;
    }

    /// The same for who enlarges it.
    pub fn enlarge_only_now(&mut self, editor: &mut Editor, upscaler: Upscaler) {
        self.upscaler = upscaler;
        editor.options.upscaler = upscaler;
    }

    /// Writes what is different from the last time.
    pub fn follow(&mut self, editor: &Editor, panels: PanelSizes) {
        let mut now = self.preferences.clone();
        now.take(&editor.options);
        now.panels = panels;
        now.skipped_update = editor.skipped_update.map(|number| number.to_string());
        if editor.options.lighting == self.lighting {
            now.lighting = self.preferences.lighting;
        } else {
            self.lighting = editor.options.lighting;
        }
        if editor.options.resolution == self.resolution {
            now.resolution = self.preferences.resolution;
        } else {
            self.resolution = editor.options.resolution;
        }
        if editor.options.upscaler == self.upscaler {
            now.upscaler = self.preferences.upscaler;
        } else {
            self.upscaler = editor.options.upscaler;
        }
        if editor.language != self.language {
            self.language = editor.language;
            now.language = Some(editor.language);
        }
        let scene = editor.document().path();
        if scene != self.scene.as_deref()
            && let Some(scene) = scene
            // A new one is not there until it is saved.
            && scene.is_file()
        {
            self.scene = Some(scene.to_owned());
            let whole = std::path::absolute(scene).unwrap_or_else(|_| scene.to_owned());
            let whole = whole.to_string_lossy().into_owned();
            now.recent.retain(|other| *other != whole);
            now.recent.insert(0, whole);
            now.recent.truncate(MAX_RECENT);
        }
        if now == self.preferences {
            return;
        }
        self.preferences = now;
        if let Some(path) = &self.path
            && let Err(error) = write(path, &self.preferences)
        {
            tracing::warn!(
                "could not keep the preferences in {}: {error}. Check the permissions of the \
                 folder",
                path.display()
            );
        }
    }
}

/// Also whether the file may be replaced: not if it cannot be read, nor if it is
/// of a newer editor, which would lose what this one does not know.
fn read(path: &Path) -> (Preferences, bool) {
    let mut text = String::new();
    let result = File::open(path).and_then(|file| file.take(MAX_BYTES).read_to_string(&mut text));
    match result {
        Ok(_) => {}
        Err(error) => {
            // It is replaced if it is not a text.
            let ours = matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::InvalidData
            );
            if error.kind() != io::ErrorKind::NotFound {
                tracing::warn!("could not read {}: {error}", path.display());
            }
            return (Preferences::default(), ours);
        }
    }
    #[derive(Deserialize)]
    struct Header {
        version: u32,
    }
    let newer = ron::from_str::<Header>(&text).is_ok_and(|header| header.version > VERSION);
    let found = ron::from_str::<Preferences>(&text).unwrap_or_else(|error| {
        tracing::warn!("ignored the preferences of {}: {error}", path.display());
        Preferences::default()
    });
    let version = if newer { found.version } else { VERSION };
    (Preferences { version, ..found }.check(), !newer)
}

/// The file is either the last one or the new one, whole.
fn write(path: &Path, preferences: &Preferences) -> io::Result<()> {
    let text = ron::ser::to_string_pretty(preferences, ron::ser::PrettyConfig::default())
        .map_err(io::Error::other)?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // Of this process, for another editor may be doing the same.
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    let written = File::create(&temporary).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    let done = written.and_then(|()| fs::rename(&temporary, path));
    if done.is_err() {
        // The first error is the one worth telling.
        let _ = fs::remove_file(&temporary);
    }
    done
}

#[cfg(test)]
mod tests {
    use quilha_engine::Project;

    use super::*;
    use crate::state::Edit;

    /// A folder for one test.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("quilha-prefs-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn file(&self) -> PathBuf {
            self.0.join("Quilha/editor.ron")
        }

        fn store(&self) -> Store {
            Store::at(Some(self.file()))
        }

        fn write(&self, text: impl AsRef<[u8]>) {
            fs::create_dir_all(self.0.join("Quilha")).unwrap();
            fs::write(self.file(), text).unwrap();
        }

        fn editor(&self) -> Editor {
            Editor::new(Project::open(&self.0).unwrap())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn other(language: Language) -> Language {
        match language {
            Language::English => Language::Portuguese,
            Language::Portuguese => Language::English,
        }
    }

    #[test]
    fn what_is_chosen_is_there_the_next_time() {
        let folder = Folder::new("kept");
        let mut store = folder.store();
        let mut editor = folder.editor();
        store.start(&mut editor, None);
        let first = store.language();
        store.follow(&editor, PanelSizes::default());
        assert!(!folder.file().exists(), "nothing was chosen");

        editor.language = other(first);
        editor.options.grid = true;
        editor.options.colliders = Colliders::All;
        assert!(!editor.options.snapping, "free until it is wanted");
        editor.options.axes = Axes::World;
        editor.options.snapping = true;
        editor.options.snap.meters = 0.05;
        editor.options.snap.degrees = 22.5;
        editor.options.lighting = Lighting::Traced;
        editor.options.resolution = Resolution::Balanced;
        editor.options.upscaler = Upscaler::Dlss;
        editor.perform(Edit::New {
            path: "a.ron".to_owned(),
            discard: true,
        });
        let panels = PanelSizes {
            hierarchy: Some(250.0),
            scale: Some(125),
            ..PanelSizes::default()
        };
        store.follow(&editor, panels);
        assert!(store.preferences().recent.is_empty(), "it has no file yet");
        editor.perform(Edit::Save { overwrite: false });
        store.follow(&editor, panels);

        let mut again = folder.store();
        assert_eq!(again.preferences(), store.preferences());
        assert_eq!(again.preferences().panels, panels);
        let recent = &again.preferences().recent;
        assert!(recent.len() == 1 && recent[0].ends_with("a.ron"));
        assert!(Path::new(&recent[0]).is_absolute());
        let options = editor.options;
        let mut editor = folder.editor();
        again.start(&mut editor, None);
        assert_eq!(editor.language, other(first));
        assert_eq!(editor.options, options);
        // Only the file is there: what it was made from is gone.
        assert_eq!(fs::read_dir(folder.0.join("Quilha")).unwrap().count(), 1);
    }

    #[test]
    fn the_language_of_the_command_is_only_for_one_time() {
        let folder = Folder::new("command");
        folder.write("(version: 1, language: Some(en))");
        let mut store = folder.store();
        let mut editor = folder.editor();
        store.start(&mut editor, Some(Language::Portuguese));
        assert_eq!(editor.language, Language::Portuguese);
        editor.options.grid = true;
        store.follow(&editor, PanelSizes::default());
        assert_eq!(folder.store().language(), Language::English);
        editor.language = Language::English;
        store.follow(&editor, PanelSizes::default());
        editor.language = Language::Portuguese;
        store.follow(&editor, PanelSizes::default());
        assert_eq!(folder.store().language(), Language::Portuguese);
    }

    #[test]
    fn the_lighting_is_kept_and_the_one_of_the_command_is_not() {
        let folder = Folder::new("lighting");
        // As written before there was a lighting to choose.
        folder.write("(version: 1, grid: true)");
        let mut store = folder.store();
        assert_eq!(store.preferences().lighting, Lighting::Baked);
        assert!(store.preferences().grid);
        let mut editor = folder.editor();
        store.start(&mut editor, None);
        store.light_only_now(&mut editor, Lighting::Traced);
        store.draw_only_now(&mut editor, Resolution::Quality);
        store.enlarge_only_now(&mut editor, Upscaler::Dlss);
        assert_eq!(editor.options.upscaler, Upscaler::Dlss);
        assert_eq!(editor.options.resolution, Resolution::Quality);
        assert_eq!(editor.options.lighting, Lighting::Traced);
        editor.options.grid = false;
        store.follow(&editor, PanelSizes::default());
        assert!(!folder.store().preferences().grid);
        assert_eq!(folder.store().preferences().lighting, Lighting::Baked);
        assert_eq!(folder.store().preferences().resolution, Resolution::Native);
        assert_eq!(folder.store().preferences().upscaler, Upscaler::Own);

        // Chosen in the menu, one way and back.
        for chosen in [Lighting::Baked, Lighting::Traced] {
            editor.options.lighting = chosen;
            store.follow(&editor, PanelSizes::default());
            assert_eq!(folder.store().preferences().lighting, chosen);
        }
        let text = fs::read_to_string(folder.file()).unwrap();
        assert!(text.contains("lighting: \"traced\""), "{text}");
        let mut again = folder.editor();
        folder.store().start(&mut again, None);
        assert_eq!(again.options.lighting, Lighting::Traced);
    }

    #[test]
    fn a_bad_file_is_as_none_and_is_replaced() {
        let bad: [&[u8]; 5] = [
            b"",
            b"(version: 1, language: Some(",
            b"(version: 1, grid: 3)",
            b"\xff\xfe\x00",
            b"[1, 2]",
        ];
        for text in bad {
            let folder = Folder::new("bad");
            folder.write(text);
            let mut store = folder.store();
            assert_eq!(*store.preferences(), Preferences::default());
            let mut editor = folder.editor();
            store.start(&mut editor, None);
            editor.options.grid = true;
            store.follow(&editor, PanelSizes::default());
            assert!(folder.store().preferences().grid);
        }
    }

    #[test]
    fn what_makes_no_sense_is_not_taken() {
        let folder = Folder::new("odd");
        folder.write(
            "(version: 1, grid: true, more: [1], snap: (0.0, inf), \
             panels: (hierarchy: Some(NaN), bottom: Some(-3.0), inspector: Some(400.0), scale: Some(700)))",
        );
        let store = folder.store();
        let expected = Preferences {
            grid: true,
            panels: PanelSizes {
                inspector: Some(400.0),
                ..PanelSizes::default()
            },
            ..Preferences::default()
        };
        assert_eq!(*store.preferences(), expected);
    }

    #[test]
    fn a_panel_is_not_larger_than_the_smallest_window_can_take() {
        let folder = Folder::new("large");
        folder.write("(version: 1, panels: (inspector: Some(1900), bottom: Some(5000)))");
        let panels = folder.store().preferences().panels;
        assert_eq!(
            (panels.inspector, panels.bottom),
            (Some(960.0), Some(600.0))
        );
    }

    #[test]
    fn the_file_of_a_newer_editor_is_read_and_left_alone() {
        for (text, grid) in [
            ("(version: 2, grid: true, new: \"a\")", true),
            // Not even this is as it was.
            ("(version: 9, grid: Big)", false),
        ] {
            let folder = Folder::new("newer");
            folder.write(text);
            let mut store = folder.store();
            assert_eq!(store.preferences().grid, grid);
            let mut editor = folder.editor();
            store.start(&mut editor, None);
            editor.options.grid = !grid;
            store.follow(&editor, PanelSizes::default());
            assert_eq!(fs::read_to_string(folder.file()).unwrap(), text);
        }
    }

    #[test]
    fn without_access_the_editor_goes_on() {
        // A folder cannot be read as a file, nor replaced by one.
        let folder = Folder::new("folder");
        fs::create_dir_all(folder.file()).unwrap();
        // And there cannot be a folder where there is a file.
        let file = Folder::new("file");
        fs::write(file.0.join("Quilha"), "").unwrap();
        // The file may be read, but not replaced.
        let locked = Folder::new("locked");
        locked.write("(version: 1)");
        let mut permissions = fs::metadata(locked.file()).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(locked.file(), permissions.clone()).unwrap();

        for folder in [&folder, &file, &locked] {
            let mut store = folder.store();
            assert_eq!(*store.preferences(), Preferences::default());
            let mut editor = folder.editor();
            store.start(&mut editor, None);
            editor.options.grid = true;
            store.follow(&editor, PanelSizes::default());
            assert!(store.preferences().grid);
        }
        let mut store = Store::at(None);
        store.follow(&folder.editor(), PanelSizes::default());

        #[expect(clippy::permissions_set_readonly_false, reason = "to delete it")]
        permissions.set_readonly(false);
        let _ = fs::set_permissions(locked.file(), permissions);
    }

    #[test]
    fn recent_scenes_are_few_and_not_repeated() {
        let folder = Folder::new("recent");
        let mut store = folder.store();
        let mut editor = folder.editor();
        for number in 0..MAX_RECENT + 3 {
            editor.perform(Edit::New {
                path: format!("{number}.ron"),
                discard: true,
            });
            editor.perform(Edit::Save { overwrite: false });
            store.follow(&editor, PanelSizes::default());
        }
        editor.perform(Edit::Open {
            path: "5.ron".to_owned(),
            discard: true,
        });
        store.follow(&editor, PanelSizes::default());
        let recent = &store.preferences().recent;
        assert_eq!(recent.len(), MAX_RECENT);
        assert!(recent[0].ends_with("5.ron") && recent[1].ends_with("12.ron"));
        assert_eq!(
            recent.iter().filter(|path| path.ends_with("5.ron")).count(),
            1
        );
    }
}
