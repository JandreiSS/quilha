//! `quilha-editor`: opens a project in the visual editor.
//!
//! With the feature `windowed`, as in what is installed, Windows opens no console
//! for it. What goes wrong before the window is written to a file and shown.

#![cfg_attr(feature = "windowed", windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{ArgMatches, Args, FromArgMatches, ValueEnum};
use quilha_editor::texts::{ERROR_MARK, cli as help};
use quilha_editor::{
    Edit, Editor, EditorError, Harness, Installed, Language, Level, Message, SMALLEST, Store,
    default_home, last_words, open_window, play, prepare_home,
};
use quilha_engine::Project;
use quilha_engine::RunOptions;
use quilha_engine::render::{Lighting, Resolution, Upscaler};

/// Its texts are in [`command`], in the language of the user.
#[derive(Args)]
struct Cli {
    scene: Option<String>,
    #[arg(long)]
    project: Option<PathBuf>,
    /// The project of an installed editor when no other is asked for, made with
    /// the demos if it is not there. For the installer
    #[arg(long, hide = true)]
    home: Option<PathBuf>,
    #[arg(long)]
    shot: Option<PathBuf>,
    #[arg(long, default_value = "2560x1440", requires = "shot",
        value_parser = |text: &str| parse_size(text, Language::English))]
    size: (u32, u32),
    #[arg(long, value_name = "ID", requires = "shot")]
    select: Option<String>,
    #[arg(long)]
    language: Option<Language>,
    #[arg(long)]
    lighting: Option<Lighting>,
    #[arg(long)]
    resolution: Option<Resolution>,
    #[arg(long, conflicts_with = "shot")]
    upscaler: Option<Upscaler>,
    /// Opens the window without taking the focus, for who only looks at it
    #[arg(long, hide = true, conflicts_with_all = ["shot", "play"])]
    inactive: bool,
    /// Plays the scene that comes by the standard input. For the editor
    #[arg(long, hide = true, conflicts_with = "shot")]
    play: bool,
    /// Instead of opening the window of the game, takes this many steps
    #[arg(long, hide = true, requires = "play")]
    steps: Option<u64>,
}

fn command(language: Language) -> clap::Command {
    let command = clap::Command::new("quilha-editor")
        .version(env!("CARGO_PKG_VERSION"))
        .about(help::ABOUT.get(language));
    Cli::augment_args(command)
        // Else it would be the one of `Cli`.
        .about(help::ABOUT.get(language))
        .long_about(None)
        .mut_arg("scene", |arg| {
            arg.help(help::SCENE.get(language))
                .value_name(help::SCENE_VALUE.get(language))
        })
        .mut_arg("project", |arg| {
            arg.help(help::PROJECT.get(language))
                .value_name(help::FOLDER_VALUE.get(language))
        })
        .mut_arg("shot", |arg| {
            arg.help(help::SHOT.get(language))
                .value_name(help::SHOT_VALUE.get(language))
                .value_parser(move |text: &str| parse_png(text, language))
        })
        .mut_arg("size", |arg| {
            arg.help(help::SIZE.get(language))
                .value_parser(move |text: &str| parse_size(text, language))
        })
        .mut_arg("select", |arg| arg.help(help::SELECT.get(language)))
        .mut_arg("language", |arg| {
            arg.help(help::LANGUAGE.get(language))
                .value_name(help::LANGUAGE_VALUE.get(language))
        })
        .mut_arg("lighting", |arg| {
            arg.help(help::LIGHTING.get(language))
                .value_name(help::LIGHTING_VALUE.get(language))
                .value_parser(move |text: &str| parse_lighting(text, language))
        })
        .mut_arg("resolution", |arg| {
            arg.help(help::RESOLUTION.get(language))
                .value_name(help::LIGHTING_VALUE.get(language))
                .value_parser(move |text: &str| parse_resolution(text, language))
        })
        .mut_arg("upscaler", |arg| {
            arg.help(help::UPSCALER.get(language))
                .value_name(help::LIGHTING_VALUE.get(language))
                .value_parser(move |text: &str| parse_upscaler(text, language))
        })
}

#[derive(Debug)]
enum CliError {
    Editor(EditorError),
    Folder {
        path: PathBuf,
        error: std::io::Error,
    },
    Scene(Message),
    NoEntity {
        id: String,
        known: String,
    },
    Save {
        path: PathBuf,
        error: String,
    },
}

impl From<EditorError> for CliError {
    fn from(error: EditorError) -> Self {
        Self::Editor(error)
    }
}

impl CliError {
    fn text(&self, language: Language) -> String {
        match self {
            Self::Editor(error) => error.text(language),
            Self::Folder { path, error } => help::bad_folder(language, path, error),
            Self::Scene(problems) => problems.get(language).to_owned(),
            Self::NoEntity { id, known } => help::no_entity(language, id, known),
            Self::Save { path, error } => help::cannot_save(language, path, error),
        }
    }
}

fn main() -> ExitCode {
    let given = given_language(std::env::args().skip(1));
    let matches = command(given.unwrap_or_else(Language::system)).get_matches();
    let cli = match parsed(&matches) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    let silent = cfg!(feature = "windowed") && !cli.play && cli.shot.is_none();
    start_log(silent);
    // It may change in the window.
    let mut language = given.unwrap_or_else(Language::system);
    let playing = cli.play;
    match run(cli, &mut language) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if playing => {
            eprintln!("{}", last_words(|language| error.text(language)));
            ExitCode::FAILURE
        }
        Err(error) => {
            let text = format!("{}{}", ERROR_MARK.get(language), error.text(language));
            eprintln!("{text}");
            if silent {
                show_error(language, &text);
            }
            ExitCode::FAILURE
        }
    }
}

/// `silent` is for a program whose errors nobody would see: it keeps them in a file.
fn start_log(silent: bool) {
    /// The file starts again when it gets larger.
    const MOST: u64 = 1 << 20;
    if !silent {
        return quilha_core::init_logging();
    }
    let path = std::env::temp_dir().join("quilha-editor-log.txt");
    if std::fs::metadata(&path).is_ok_and(|log| log.len() > MOST) {
        // It fails if another window is writing to it.
        let _ = std::fs::remove_file(&path);
    }
    // Two windows may share it.
    let mut options = std::fs::OpenOptions::new();
    match options.append(true).create(true).open(path) {
        Ok(file) => quilha_core::init_logging_to(file),
        Err(_) => quilha_core::init_logging(),
    }
}

/// Shows why the window did not open to who has no console.
fn show_error(language: Language, text: &str) {
    let file = std::env::temp_dir().join("quilha-editor-erro.txt");
    // The mark of UTF-8, for old versions of Notepad.
    let title = help::NOT_OPENED.get(language);
    let text = format!("\u{feff}{title}\r\n\r\n{text}\r\n");
    if cfg!(windows) && std::fs::write(&file, text).is_ok() {
        // There is nowhere left to tell that it failed.
        let _ = std::process::Command::new("notepad.exe").arg(file).spawn();
    }
}

fn parsed(matches: &ArgMatches) -> Result<Cli, clap::Error> {
    Cli::from_arg_matches(matches)
}

/// Before the options are read, to tell in it what is wrong with them.
fn given_language(args: impl Iterator<Item = String>) -> Option<Language> {
    let mut args = args.take_while(|arg| arg != "--");
    while let Some(arg) = args.next() {
        let value = match arg.strip_prefix("--language") {
            Some("") => args.next(),
            Some(rest) => rest.strip_prefix('=').map(str::to_owned),
            None => None,
        };
        if let Some(value) = value {
            return Language::from_str(&value, false).ok();
        }
    }
    None
}

fn run(cli: Cli, language: &mut Language) -> Result<(), CliError> {
    let folder = |path: &Path| {
        let path = path.to_owned();
        move |error| CliError::Folder { path, error }
    };
    // It is given from here, and not from the project.
    let shot = match &cli.shot {
        Some(shot) => Some(std::path::absolute(shot).map_err(folder(shot))?),
        None => None,
    };
    // From inside of it every path is short, in the documents and in what is told.
    let project = match &cli.project {
        Some(project) => project.clone(),
        // A scene is found from where the person is.
        None if cli.play
            || cli.shot.is_some()
            || (cli.scene.is_some() && cli.home.is_none())
            || Installed::here().is_none() =>
        {
            ".".into()
        }
        None => {
            let home = cli.home.clone().or_else(default_home);
            let home = home.unwrap_or_else(|| ".".into());
            let program = std::env::current_exe().map_err(folder(&home))?;
            let installed = program.parent().unwrap_or(Path::new("."));
            prepare_home(&home, installed).map_err(folder(&home))?;
            home
        }
    };
    std::env::set_current_dir(&project).map_err(folder(&project))?;

    if cli.play {
        let path = cli.scene.as_deref().map(Path::new);
        let options = RunOptions {
            lighting: cli.lighting.unwrap_or_default(),
            resolution: cli.resolution.unwrap_or_default(),
            upscaler: cli.upscaler.unwrap_or_default(),
            ..RunOptions::default()
        };
        return Ok(play(path, cli.steps, *language, options)?);
    }
    match shot {
        Some(shot) => save_shot(&cli, &shot, *language),
        None => edit(&cli, language),
    }
}

/// A scene that does not open is told in the window, where another can be chosen.
fn edit(cli: &Cli, language: &mut Language) -> Result<(), CliError> {
    let mut store = Store::user();
    let project = Project::open(Path::new(".")).map_err(EditorError::from)?;
    let mut editor = Editor::new(project);
    store.start(&mut editor, cli.language);
    if let Some(lighting) = cli.lighting {
        store.light_only_now(&mut editor, lighting);
    }
    if let Some(resolution) = cli.resolution {
        store.draw_only_now(&mut editor, resolution);
    }
    if let Some(upscaler) = cli.upscaler {
        store.enlarge_only_now(&mut editor, upscaler);
    }
    if let Some(path) = &cli.scene {
        editor.perform(Edit::Open {
            path: without_dots(path),
            discard: false,
        });
    }
    let end = open_window(editor, !cli.inactive, &mut store);
    *language = store.language();
    Ok(end?)
}

fn save_shot(cli: &Cli, shot: &Path, language: Language) -> Result<(), CliError> {
    let scene = cli.scene.as_deref().map(without_dots);
    let mut editor = Harness::open(Path::new("."), scene.as_deref(), cli.size)?;
    editor.editor_mut().language = language;
    let options = &mut editor.editor_mut().options;
    options.lighting = cli.lighting.unwrap_or_default();
    options.resolution = cli.resolution.unwrap_or_default();
    editor.dress()?;
    let notices = editor.editor().notices().iter();
    let errors: Vec<_> = notices
        .filter(|notice| notice.level == Level::Error)
        .collect();
    if !errors.is_empty() {
        return Err(CliError::Scene(Message::of(|language| {
            let texts: Vec<&str> = errors.iter().map(|n| n.text.get(language)).collect();
            texts.join("\n")
        })));
    }
    if let Some(id) = cli.select.clone() {
        let document = editor.editor().document();
        if document.entity(&id).is_none() {
            let known = document.entities().iter().map(|record| record.id.as_str());
            let known: Vec<&str> = known.collect();
            let known = known.join(", ");
            return Err(CliError::NoEntity { id, known });
        }
        editor.editor_mut().perform(Edit::Select(Some(id)));
    }
    editor.settle()?;
    let image = editor.image()?;
    let failed = |error: String| CliError::Save {
        path: shot.to_owned(),
        error,
    };
    if let Some(folder) = shot.parent() {
        std::fs::create_dir_all(folder).map_err(|error| failed(error.to_string()))?;
    }
    image
        .save(shot)
        .map_err(|error| failed(error.to_string()))?;
    println!("{}", shot.display());
    Ok(())
}

/// The path without the `.` that a shell completes it with, as in `.\\room.ron`.
/// The names of files of the project have none.
fn without_dots(path: &str) -> String {
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    if !parts.contains(&".") {
        return path.to_owned();
    }
    let parts: Vec<&str> = parts.into_iter().filter(|part| *part != ".").collect();
    parts.join("/")
}

fn parse_lighting(text: &str, language: Language) -> Result<Lighting, String> {
    let bad = |_| help::BAD_LIGHTING.get(language).to_owned();
    text.parse().map_err(bad)
}

fn parse_resolution(text: &str, language: Language) -> Result<Resolution, String> {
    let bad = |_| help::BAD_RESOLUTION.get(language).to_owned();
    text.parse().map_err(bad)
}

fn parse_upscaler(text: &str, language: Language) -> Result<Upscaler, String> {
    let bad = |_| help::BAD_UPSCALER.get(language).to_owned();
    text.parse().map_err(bad)
}

fn parse_png(text: &str, language: Language) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    match path.extension() {
        Some(extension) if extension.eq_ignore_ascii_case("png") => Ok(path),
        _ => Err(help::BAD_PNG.get(language).to_owned()),
    }
}

fn parse_size(text: &str, language: Language) -> Result<(u32, u32), String> {
    let help = || help::BAD_SIZE.get(language).to_owned();
    let (width, height) = text.split_once('x').ok_or_else(help)?;
    match (width.parse(), height.parse()) {
        (Ok(width), Ok(height)) if width >= SMALLEST.0 && height >= SMALLEST.1 => {
            Ok((width, height))
        }
        (Ok(_), Ok(_)) => Err(help::too_small(language, SMALLEST)),
        _ => Err(help()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_options_are_told_in_both_languages() {
        for (language, expected) in [
            (Language::English, "Scene to open"),
            (Language::Portuguese, "Cena a abrir"),
        ] {
            let mut command = command(language);
            command.clone().debug_assert();
            let shown = command.render_long_help().to_string();
            assert!(shown.contains(expected), "{shown}");
            assert!(shown.contains("--language"), "{shown}");
        }
    }

    #[test]
    fn a_path_completed_by_the_shell_is_one_of_the_project() {
        for (given, expected) in [
            (".\\scenes\\room.ron", "scenes/room.ron"),
            ("./room.ron", "room.ron"),
            ("scenes\\room.ron", "scenes\\room.ron"),
            // These are still refused.
            (".hidden/room.ron", ".hidden/room.ron"),
            ("./../room.ron", "../room.ron"),
            ("/./room.ron", "/room.ron"),
        ] {
            assert_eq!(without_dots(given), expected, "{given}");
        }
    }

    #[test]
    fn the_lighting_goes_with_the_window_the_picture_and_the_game() {
        let parse = |args: &[&str]| {
            let command = command(Language::Portuguese);
            let given = [&["quilha-editor"], args].concat();
            let matches = command.try_get_matches_from(given)?;
            parsed(&matches).map(|cli| cli.lighting)
        };
        let traced = Some(Lighting::Traced);
        for args in [
            &["--lighting", "traced"][..],
            &["--shot", "a.png", "--lighting", "traced"],
            &["--play", "--lighting", "traced"],
        ] {
            assert_eq!(parse(args).unwrap(), traced, "{args:?}");
        }
        assert_eq!(parse(&[]).unwrap(), None);
        let error = parse(&["--lighting", "rays"]).unwrap_err().to_string();
        assert!(error.contains("use baked ou traced"), "{error}");
        let error = parse(&["--resolution", "low"]).unwrap_err().to_string();
        assert!(error.contains("balanced ou performance"), "{error}");
    }

    #[test]
    fn the_language_is_known_before_the_options() {
        let given = |args: &[&str]| given_language(args.iter().map(|&arg| arg.to_owned()));
        let portuguese = Some(Language::Portuguese);
        assert_eq!(given(&["--language", "pt", "--bad"]), portuguese);
        assert_eq!(given(&["a.ron", "--language=pt"]), portuguese);
        assert_eq!(given(&["--language", "fr"]), None);
        assert_eq!(given(&["--language"]), None);
        assert_eq!(given(&["--", "--language", "pt"]), None);
    }
}
