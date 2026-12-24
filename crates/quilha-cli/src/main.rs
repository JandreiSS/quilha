//! `quilha`: runs and inspects the engine from the terminal.

mod profile;
mod scene;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use demo_basic::{BasicDemo, TriangleDemo};
use demo_model::{AssetError, ModelDemo};
use quilha_engine::scene::{BatchError, Document, LightFileError, SceneApp, SceneErrors};
use quilha_engine::{App, CaptureOptions, EngineError, ProfileOptions, RunOptions, render};

#[derive(Parser)]
#[command(name = "quilha", version, about = "Quilha game engine")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Open a scene in a window (default command)
    Run {
        #[command(flatten)]
        view: ViewArgs,
        /// Close after this many frames
        #[arg(long)]
        frames: Option<u64>,
    },
    /// Draw a scene without a window and save it as PNG
    Shot {
        #[command(flatten)]
        view: ViewArgs,
        /// Frames to simulate at 60 Hz before the picture
        #[arg(long, default_value_t = 1)]
        frames: u32,
        /// Where to save the image
        #[arg(long, short, default_value = "out/shot.png", value_parser = parse_png)]
        out: PathBuf,
    },
    /// Measure how long a scene takes to draw, without a window
    ///
    /// Prints the median and the 95th percentile, in milliseconds, of each pass
    /// and of the whole frame, after 30 frames of warm-up. The CPU time of a
    /// pass only covers recording its commands, so the passes add up to less
    /// than the total. GPU times are missing if this GPU cannot measure them.
    #[command(mut_arg("size", |arg| arg.default_value("2560x1440")))]
    Profile {
        #[command(flatten)]
        view: ViewArgs,
        /// Frames to measure
        #[arg(long, default_value_t = ProfileOptions::default().frames,
              value_parser = clap::value_parser!(u32).range(1..))]
        frames: u32,
        /// Print the measurements as JSON
        #[arg(long)]
        json: bool,
    },
    /// Validate a scene file and report everything wrong with it
    Check {
        /// Scene file ending in .ron
        file: PathBuf,
    },
    /// Work out the light of a scene ahead of time
    ///
    /// Saves what its LightVolume and ReflectionProbe receive next to the scene
    /// file, as room.light for room.ron, and prints that path. Bake again after
    /// changing anything that lights the scene.
    Bake {
        /// Scene file ending in .ron
        file: PathBuf,
    },
    /// List the entities of a scene file
    Inspect {
        /// Scene file ending in .ron
        file: PathBuf,
        /// Print the whole scene as JSON
        #[arg(long)]
        json: bool,
    },
    /// Describe the components, their fields and limits, as JSON
    Schema,
    /// Run a list of commands on an empty document and print what each did
    Apply {
        /// RON list of commands; it does its own Load and Save
        file: PathBuf,
    },
    /// Show the GPU in use
    Info,
}

#[derive(Args)]
struct ViewArgs {
    #[arg(default_value = "demo", value_parser = parse_scene, help = scene_help())]
    scene: SceneSource,
    /// Size in pixels, as WIDTHxHEIGHT
    #[arg(long, default_value = "1280x720", value_parser = parse_size)]
    size: (u32, u32),
    /// glTF or GLB file for the model scenes, instead of the built-in boat
    #[arg(long, value_name = "PATH")]
    file: Option<PathBuf>,
}

impl ViewArgs {
    fn open(&self) -> Result<Box<dyn App>, CliError> {
        let model = || match &self.file {
            Some(path) => ModelDemo::open(path),
            None => ModelDemo::boat(),
        };
        let name = match &self.scene {
            SceneSource::Named(name) => *name,
            SceneSource::File(_) if self.file.is_some() => return Err(CliError::FileWithoutModel),
            SceneSource::File(path) => return open_scene(path),
        };
        Ok(match name {
            SceneName::Model => Box::new(model()?),
            SceneName::ModelOrtho => Box::new(model()?.orthographic()),
            _ if self.file.is_some() => return Err(CliError::FileWithoutModel),
            SceneName::Demo => Box::new(BasicDemo::default()),
            SceneName::Triangle => Box::new(TriangleDemo),
        })
    }
}

fn open_scene(path: &Path) -> Result<Box<dyn App>, CliError> {
    let document = Document::open(path)?;
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let title = format!("Quilha - {file}");
    Ok(Box::new(SceneApp::from_document(title, &document)))
}

#[derive(Clone, Copy, ValueEnum)]
enum SceneName {
    /// Basic environment with a free camera
    Demo,
    /// A single triangle, to check the GPU
    Triangle,
    /// A glTF model with a free camera
    Model,
    /// The same model, without perspective
    ModelOrtho,
}

#[derive(Clone)]
enum SceneSource {
    Named(SceneName),
    File(PathBuf),
}

fn parse_scene(text: &str) -> Result<SceneSource, String> {
    let path = Path::new(text);
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ron"))
    {
        return Ok(SceneSource::File(path.to_owned()));
    }
    SceneName::from_str(text, false)
        .map(SceneSource::Named)
        .map_err(|_| {
            let names: Vec<_> = SceneName::value_variants()
                .iter()
                .filter_map(ValueEnum::to_possible_value)
                .map(|value| value.get_name().to_owned())
                .collect();
            format!(
                "unknown scene. Use {} or a scene file ending in .ron",
                names.join(", ")
            )
        })
}

/// Built from the variants, so a new named scene shows up by itself.
fn scene_help() -> String {
    let names: Vec<_> = SceneName::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
        .map(|value| match value.get_help() {
            Some(help) => format!("{} ({help})", value.get_name()),
            None => value.get_name().to_owned(),
        })
        .collect();
    format!("Scene: {}, or a file.ron", names.join(", "))
}

fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let parse = |side: &str| side.parse().ok().filter(|&side| side > 0);
    text.split_once('x')
        .and_then(|(width, height)| Some((parse(width)?, parse(height)?)))
        .ok_or_else(|| "expected WIDTHxHEIGHT, for example 1280x720".to_owned())
}

/// Checked before drawing, so a bad name never costs a render or a file.
fn parse_png(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    match path.extension() {
        Some(extension) if extension.eq_ignore_ascii_case("png") => Ok(path),
        _ => Err("only PNG images are supported, use a name ending in .png".to_owned()),
    }
}

#[derive(Debug, thiserror::Error)]
enum CliError {
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Asset(#[from] AssetError),
    #[error("--file only works with a model scene, for example: run model --file boat.glb")]
    FileWithoutModel,
    #[error("could not save {path}: {reason}. Check the folder and its permissions")]
    Save { path: PathBuf, reason: String },
    #[error(transparent)]
    Scene(#[from] SceneErrors),
    #[error("{}: {source}", path.display())]
    Light {
        path: PathBuf,
        source: LightFileError,
    },
    #[error("{}:{line}: {error}", file.display())]
    Batch {
        file: PathBuf,
        line: usize,
        error: BatchError,
    },
    #[error("could not read {path}: {source}. Check that the file exists and is UTF-8 text")]
    Read { path: PathBuf, source: io::Error },
    #[error("could not write the output: {0}. Check where stdout is redirected to")]
    Output(#[from] io::Error),
    #[error("could not write JSON: {0}. Use file paths that are valid UTF-8")]
    Json(#[from] serde_json::Error),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    quilha_core::init_logging();
    match execute(cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn execute(command: Option<Command>) -> Result<(), CliError> {
    match command {
        None => quilha_engine::run(&mut BasicDemo::default(), RunOptions::default())?,
        Some(Command::Run { view, frames }) => {
            let options = RunOptions {
                size: view.size,
                frames,
            };
            quilha_engine::run(view.open()?.as_mut(), options)?;
        }
        Some(Command::Shot { view, frames, out }) => {
            let options = CaptureOptions {
                size: view.size,
                frames,
            };
            let image = quilha_engine::capture(view.open()?.as_mut(), options)?;
            save(&image, &out)?;
            print(&out.display().to_string())?;
        }
        Some(Command::Profile { view, frames, json }) => {
            let options = ProfileOptions {
                size: view.size,
                frames,
                ..Default::default()
            };
            let measured = quilha_engine::profile(view.open()?.as_mut(), options)?;
            profile::report(&measured, json)?;
        }
        Some(Command::Check { file }) => scene::check(&file)?,
        Some(Command::Bake { file }) => scene::bake(&file)?,
        Some(Command::Inspect { file, json }) => scene::inspect(&file, json)?,
        Some(Command::Schema) => scene::schema()?,
        Some(Command::Apply { file }) => scene::apply(&file)?,
        Some(Command::Info) => {
            let gpu = render::Gpu::headless().map_err(EngineError::from)?;
            print(&gpu.info().to_string())?;
        }
    }
    Ok(())
}

/// Writes data to stdout. A reader that stops early, as `head` does, is not
/// an error.
fn print(text: &str) -> Result<(), CliError> {
    let mut out = io::stdout().lock();
    match writeln!(out, "{text}").and_then(|()| out.flush()) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(()),
    }
}

fn save(image: &render::RgbaImage, path: &Path) -> Result<(), CliError> {
    let failed = |reason: String| CliError::Save {
        path: path.to_owned(),
        reason,
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| failed(e.to_string()))?;
    }
    image.save(path).map_err(|e| failed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_parsed_and_validated() {
        assert_eq!(parse_size("1920x1080"), Ok((1920, 1080)));
        for invalid in ["1920", "0x10", "10x", "-1x5", "axb"] {
            assert!(parse_size(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn profile_has_its_own_default_size_and_needs_frames() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        let Ok(Some(Command::Profile { view, frames, json })) = parse(&["quilha", "profile"])
        else {
            panic!("profile takes no arguments");
        };
        let defaults = ProfileOptions::default();
        assert_eq!(
            (view.size, frames, json),
            (defaults.size, defaults.frames, false)
        );
        let Ok(Some(Command::Shot { view, .. })) = parse(&["quilha", "shot"]) else {
            panic!("shot takes no arguments");
        };
        assert_eq!(view.size, (1280, 720));
        assert!(parse(&["quilha", "profile", "--frames", "0"]).is_err());
        assert!(parse(&["quilha", "profile", "--frames", "1"]).is_ok());
    }

    #[test]
    fn model_files_only_open_in_model_scenes() {
        let open = |scene, file: &str| {
            let view = ViewArgs {
                scene: SceneSource::Named(scene),
                size: (1, 1),
                file: Some(file.into()),
            };
            view.open().err().map(|error| error.to_string())
        };
        let error = open(SceneName::Triangle, "boat.glb").unwrap();
        assert!(error.contains("--file"), "{error}");
        let scene = ViewArgs {
            scene: SceneSource::File("scene.ron".into()),
            size: (1, 1),
            file: Some("boat.glb".into()),
        };
        let error = scene.open().err().unwrap().to_string();
        assert!(error.contains("--file"), "{error}");
        let error = open(SceneName::Model, "missing.glb").unwrap();
        assert!(error.contains("missing.glb"), "{error}");
    }

    #[test]
    fn scenes_are_names_or_ron_files() {
        for (text, name) in [("demo", "demo"), ("triangle", "triangle")] {
            let Ok(SceneSource::Named(scene)) = parse_scene(text) else {
                panic!("{text} is not a named scene");
            };
            let value = scene.to_possible_value();
            assert_eq!(value.unwrap().get_name(), name);
        }
        for text in ["a.RON", "scenes/demo.ron"] {
            assert!(
                matches!(parse_scene(text), Ok(SceneSource::File(path)) if path == Path::new(text)),
                "{text}"
            );
        }
        let error = parse_scene("nope").err().unwrap();
        assert!(
            error.contains("demo, triangle") && error.contains(".ron"),
            "{error}"
        );
        assert!(scene_help().contains("triangle (") && scene_help().ends_with("file.ron"));
    }

    #[test]
    fn only_png_names_are_accepted() {
        assert!(parse_png("out/a.PNG").is_ok());
        for invalid in ["photo.jpg", "png", "out/", "a.png.txt"] {
            assert!(parse_png(invalid).is_err(), "{invalid}");
        }
    }
}
