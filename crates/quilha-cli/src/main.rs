//! `quilha`: runs and inspects the engine from the terminal.

mod import;
mod package;
mod profile;
mod scene;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use demo_basic::{BasicDemo, TriangleDemo};
use demo_model::{AssetError, ModelDemo};
use quilha_engine::render::{Lighting, Resolution, Upscaler};
use quilha_engine::scene::{BatchError, Document, LightFileError, SceneApp, SceneErrors};
use quilha_engine::{
    App, CaptureLight, CaptureOptions, EngineError, Game, GameApp, Input, InputScript,
    ProfileOptions, RunOptions, render,
};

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
        /// Who finds the pixels that are not drawn: own, or dlss, which is of NVIDIA
        /// (a program built without it, or a GPU that does not have it, stays own
        /// and says why)
        #[arg(long, value_name = "NAME", default_value_t)]
        upscaler: Upscaler,
        /// Close after this many frames
        #[arg(long)]
        frames: Option<u64>,
        /// Play a scene file with rules: walk with its Walker and simulate its
        /// physics, or the rules of the workshop or grove for their scenes. Esc pauses, and
        /// the window closes it
        #[arg(long)]
        game: bool,
        /// Save what the player does as a script for `play`, when it closes.
        /// Only for a game: workshop, grove, or a file.ron with --game
        #[arg(long, value_name = "SCRIPT", value_parser = parse_ron)]
        record: Option<PathBuf>,
    },
    /// Play a game from a script, without a window, and print where it ended
    ///
    /// The report is JSON: the player, everything that moves, the texts on the
    /// screen and the sounds played. The same script always gives the same
    /// report. Without --out it needs no GPU.
    Play {
        #[arg(value_parser = parse_game, help = game_help())]
        game: GameSource,
        /// Script of inputs, as saved by `run --record`
        #[arg(long, value_name = "SCRIPT")]
        input: PathBuf,
        /// Stop after this many steps, of 1/60 s
        #[arg(long)]
        steps: Option<usize>,
        /// Also draw the last step and save it as PNG
        #[arg(long, short, value_parser = parse_png)]
        out: Option<PathBuf>,
        /// Size of the image in pixels, as WIDTHxHEIGHT
        #[arg(long, default_value = "1280x720", value_parser = parse_size)]
        size: (u32, u32),
        /// Light of the picture of --out: baked or traced [default: baked]
        #[arg(long, value_name = "MODE")]
        lighting: Option<Lighting>,
        /// Pixels drawn of the picture of --out: native, quality, balanced or
        /// performance [default: native]
        #[arg(long, value_name = "MODE")]
        resolution: Option<Resolution>,
        /// Draw the picture of --out as the reference: the mean of N unfiltered
        /// pictures. Slow, and only on a GPU that traces rays
        #[arg(long, value_name = "N", requires = "out", conflicts_with_all = ["lighting", "resolution"])]
        #[arg(value_parser = clap::value_parser!(u32).range(1..))]
        reference: Option<u32>,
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
        /// Draw the reference: the mean of N unfiltered pictures. Slow, and only
        /// on a GPU that traces rays
        #[arg(long, value_name = "N", conflicts_with_all = ["lighting", "resolution"])]
        #[arg(value_parser = clap::value_parser!(u32).range(1..))]
        reference: Option<u32>,
    },
    /// Measure how long a scene takes to draw, without a window
    ///
    /// Prints the median, the 95th percentile and the longest, in milliseconds,
    /// of each pass and of the whole frame, after 30 frames of warm-up. The
    /// longest GPU times are only in the JSON. The CPU time of a
    /// pass only covers recording its commands, so the passes add up to less
    /// than the total. GPU times are missing if this GPU cannot measure them. The
    /// update is what comes before the frame and is not in the total: rules,
    /// physics and animation.
    #[command(mut_arg("size", |arg| arg.default_value("2560x1440")))]
    Profile {
        #[command(flatten)]
        view: ViewArgs,
        /// Who finds the pixels that are not drawn: own, or dlss, which is of NVIDIA
        /// (a program built without it, or a GPU that does not have it, stays own
        /// and says why)
        #[arg(long, value_name = "NAME", default_value_t)]
        upscaler: Upscaler,
        /// Frames to measure [default: 120, or up to the end of --input]
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
        frames: Option<u32>,
        /// Script of inputs to play while measuring, one step per frame, warm-up
        /// included
        #[arg(long, value_name = "SCRIPT")]
        input: Option<PathBuf>,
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
    ///
    /// Save writes to `path`, or to the file that Load read. It refuses to
    /// replace a file that the list did not load, or that changed on disk since
    /// it was loaded or saved: add overwrite: true to that Save to replace it,
    /// as in Save(path: "out/lamp.ron", overwrite: true). The list is all or
    /// nothing, so Save can only be its last command.
    Apply {
        /// RON list of commands; it does its own Load and Save
        file: PathBuf,
    },
    /// Turn a character or its animations into files that a scene uses
    ///
    /// Reads FBX, as Mixamo gives it, GLB and glTF. A mesh becomes hero.glb, for a
    /// Model, and each animation becomes a .clip, for the `file` of an Animation:
    /// it plays on any character whose bones are known. Without --out nothing is
    /// saved: it only lists the animations and the bones that it knows, and which
    /// ones are missing. To correct them, write what is wrong in a file beside
    /// this one, as hero.fbx.bones:
    /// (version: 1, bones: {"LeftUpperArm": "name in the file", "LeftToes": ""})
    #[command(verbatim_doc_comment)]
    Import {
        /// File ending in .fbx, .glb or .gltf
        file: PathBuf,
        /// Folder to save in
        #[arg(long, short)]
        out: Option<PathBuf>,
        /// Only these animations, as in Walk,Run
        #[arg(long, value_name = "NAMES", value_delimiter = ',')]
        only: Vec<String>,
        /// Save the animations in a single file with this name
        #[arg(long, value_name = "NAME", requires = "out")]
        together: Option<String>,
        /// Replace the files that are already there
        #[arg(long)]
        overwrite: bool,
    },
    /// Make the folder that is given to a player
    ///
    /// Copies the player, the scene with everything it refers to and the
    /// licenses. It then makes sure that no path of this machine went along, and
    /// runs the result from another folder. An installed Quilha brings the player:
    /// run it from the folder of the project. In the repository, run it from the
    /// root; it compiles the player, which takes some minutes the first time.
    Package {
        /// Scene file ending in .ron, inside the folder where this is run
        #[arg(value_parser = parse_ron)]
        scene: PathBuf,
        /// Of the game: the title of its window and the name of its program
        #[arg(long)]
        name: String,
        /// Folder to make
        #[arg(long, short)]
        out: PathBuf,
        /// Replace the package that is already in --out
        #[arg(long)]
        overwrite: bool,
        /// Do not try the package, which needs a GPU
        #[arg(long)]
        skip_run: bool,
    },
    /// Make the folder that the installers of Quilha give to people
    #[command(hide = true)]
    Installable {
        /// Folder to make
        #[arg(long, short)]
        out: PathBuf,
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
    /// Where the light that bounces comes from: baked or traced (rays in every
    /// frame; a GPU without them stays baked and says why)
    #[arg(long, value_name = "MODE", default_value_t)]
    lighting: Lighting,
    /// Pixels drawn before the picture gets to its size, only of a 3D scene:
    /// native, quality (67% of each side), balanced (58%) or performance (50%).
    /// The fewer, the faster
    #[arg(long, value_name = "MODE", default_value_t)]
    resolution: Resolution,
}

impl ViewArgs {
    /// The scene with rules, for `run --game` and `run --record`. `flag` is
    /// whether --game was given: the workshop and the grove need none.
    fn game(&self, flag: bool) -> Result<AnyGame, CliError> {
        let source = match &self.scene {
            SceneSource::Named(SceneName::Workshop) => GameSource::Named(GameName::Workshop),
            SceneSource::Named(SceneName::Grove) => GameSource::Named(GameName::Grove),
            SceneSource::File(path) if flag => GameSource::File(path.clone()),
            _ if flag => return Err(CliError::GameWithoutFile),
            _ => return Err(CliError::RecordWithoutGame),
        };
        if self.file.is_some() {
            return Err(CliError::FileWithoutModel);
        }
        source.open()
    }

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
            SceneName::Workshop => Box::new(open_workshop(Path::new(demo_workshop::SCENE))?),
            SceneName::Grove => Box::new(open_grove()?),
        })
    }
}

type AnyGame = GameApp<Box<dyn Game>>;

fn open_workshop(scene: &Path) -> Result<AnyGame, CliError> {
    if !scene.is_file() {
        return Err(CliError::NoWorkshop {
            path: scene.to_owned(),
        });
    }
    open_game(scene)
}

fn open_grove() -> Result<AnyGame, CliError> {
    let scene = Path::new(demo_catalog::GROVE);
    if !scene.is_file() {
        return Err(CliError::NoGrove {
            path: scene.to_owned(),
        });
    }
    open_game(scene)
}

fn open_game(scene: &Path) -> Result<AnyGame, CliError> {
    Ok(demo_catalog::open_game(&Document::open(scene)?)?)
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
    /// A game: a workshop with a door and things to push and carry
    Workshop,
    /// A 2D game: crossing a grove at dusk and lighting its lanterns
    Grove,
}

/// The scenes with rules of their own.
#[derive(Clone, Copy, ValueEnum)]
enum GameName {
    /// A workshop with a door and things to push and carry
    Workshop,
    /// A 2D game: crossing a grove at dusk and lighting its lanterns
    Grove,
}

#[derive(Clone)]
enum GameSource {
    Named(GameName),
    File(PathBuf),
}

impl GameSource {
    fn open(&self) -> Result<AnyGame, CliError> {
        match self {
            Self::Named(GameName::Workshop) => open_workshop(Path::new(demo_workshop::SCENE)),
            Self::Named(GameName::Grove) => open_grove(),
            Self::File(path) => open_game(path),
        }
    }
}

fn is_scene_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ron"))
}

/// The names of `T`, each with what it is.
fn names<T: ValueEnum>() -> Vec<(String, String)> {
    T::value_variants()
        .iter()
        .filter_map(ValueEnum::to_possible_value)
        .map(|value| {
            let name = value.get_name().to_owned();
            let help = match value.get_help() {
                Some(help) => format!("{name} ({help})"),
                None => name.clone(),
            };
            (name, help)
        })
        .collect()
}

fn parse_game(text: &str) -> Result<GameSource, String> {
    let path = Path::new(text);
    if is_scene_file(path) {
        return Ok(GameSource::File(path.to_owned()));
    }
    GameName::from_str(text, false)
        .map(GameSource::Named)
        .map_err(|_| {
            let names: Vec<_> = names::<GameName>().into_iter().map(|(n, _)| n).collect();
            format!(
                "unknown game. Use {} or a scene file ending in .ron",
                names.join(", ")
            )
        })
}

fn game_help() -> String {
    let names: Vec<_> = names::<GameName>().into_iter().map(|(_, h)| h).collect();
    format!("Game: {}, or a file.ron", names.join(", "))
}

#[derive(Clone)]
enum SceneSource {
    Named(SceneName),
    File(PathBuf),
}

fn parse_scene(text: &str) -> Result<SceneSource, String> {
    let path = Path::new(text);
    if is_scene_file(path) {
        return Ok(SceneSource::File(path.to_owned()));
    }
    SceneName::from_str(text, false)
        .map(SceneSource::Named)
        .map_err(|_| {
            let names: Vec<_> = names::<SceneName>().into_iter().map(|(n, _)| n).collect();
            format!(
                "unknown scene. Use {} or a scene file ending in .ron",
                names.join(", ")
            )
        })
}

/// Built from the variants, so a new named scene shows up by itself.
fn scene_help() -> String {
    let names: Vec<_> = names::<SceneName>().into_iter().map(|(_, h)| h).collect();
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

/// Checked before playing, so a bad name never costs the recording.
fn parse_ron(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    match path.extension() {
        Some(extension) if extension.eq_ignore_ascii_case("ron") => Ok(path),
        _ => Err("a script is a RON file, use a name ending in .ron".to_owned()),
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
    #[error(
        "the workshop is not in {}. Its scene and models are read from the repository: run this \
         from its root folder",
        path.display()
    )]
    NoWorkshop { path: PathBuf },
    #[error(
        "the grove is not in {}. Its scene and images are read from the repository: run this \
         from its root folder",
        path.display()
    )]
    NoGrove { path: PathBuf },
    #[error(
        "--record only works with a game, for example: run workshop --record out/tour.ron, or \
         run scene.ron --game --record out/tour.ron"
    )]
    RecordWithoutGame,
    #[error("--game plays a scene file, for example: run scene.ron --game. Leave it out here")]
    GameWithoutFile,
    #[error("{0}")]
    Package(String),
    #[error("{0}")]
    Import(String),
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
        Some(Command::Run {
            view,
            upscaler,
            frames,
            game,
            record,
        }) => {
            let options = RunOptions {
                size: view.size,
                frames,
                lighting: view.lighting,
                resolution: view.resolution,
                upscaler,
                ..RunOptions::default()
            };
            match record {
                Some(path) => run_recording(&view, game, options, &path)?,
                None if game => quilha_engine::run(&mut view.game(true)?, options)?,
                None => quilha_engine::run(view.open()?.as_mut(), options)?,
            }
        }
        Some(Command::Play {
            game,
            input,
            steps,
            out,
            size,
            lighting,
            resolution,
            reference,
        }) => {
            let script = read_script(&input)?;
            let inputs = script.inputs().take(steps.unwrap_or(usize::MAX));
            let mut app = game.open()?;
            if let Some(out) = out {
                let options = CaptureOptions {
                    size,
                    light: capture_light(lighting.unwrap_or_default(), reference),
                    resolution: resolution.unwrap_or_default(),
                    ..CaptureOptions::default()
                };
                let image = quilha_engine::capture_after(&mut app, inputs, options)?;
                save(&image, &out)?;
            } else {
                if lighting.is_some() {
                    tracing::warn!("--lighting only changes a picture: add --out to draw one");
                }
                if resolution.is_some() {
                    tracing::warn!("--resolution only changes a picture: add --out to draw one");
                }
                quilha_engine::simulate(&mut app, inputs);
            }
            print(&serde_json::to_string_pretty(&app.report())?)?;
        }
        Some(Command::Shot {
            view,
            frames,
            out,
            reference,
        }) => {
            let options = CaptureOptions {
                size: view.size,
                frames,
                light: capture_light(view.lighting, reference),
                resolution: view.resolution,
            };
            let image = quilha_engine::capture(view.open()?.as_mut(), options)?;
            save(&image, &out)?;
            print(&out.display().to_string())?;
        }
        Some(Command::Profile {
            view,
            upscaler,
            frames,
            input,
            json,
        }) => {
            let script = input.map(|path| read_script(&path)).transpose()?;
            let inputs: Vec<Input> = script.iter().flat_map(InputScript::inputs).collect();
            let defaults = ProfileOptions::default();
            let options = ProfileOptions {
                size: view.size,
                lighting: view.lighting,
                resolution: view.resolution,
                upscaler,
                frames: frames.unwrap_or(if script.is_some() {
                    (inputs.len() as u32).saturating_sub(defaults.warmup).max(1)
                } else {
                    defaults.frames
                }),
                ..defaults
            };
            let measured = quilha_engine::profile_with(view.open()?.as_mut(), inputs, options)?;
            profile::report(&measured, json)?;
        }
        Some(Command::Check { file }) => scene::check(&file)?,
        Some(Command::Bake { file }) => scene::bake(&file)?,
        Some(Command::Inspect { file, json }) => scene::inspect(&file, json)?,
        Some(Command::Schema) => scene::schema()?,
        Some(Command::Apply { file }) => scene::apply(&file)?,
        Some(Command::Import {
            file,
            out,
            only,
            together,
            overwrite,
        }) => {
            let report = import::import(&import::ImportOptions {
                file,
                out,
                only,
                together,
                overwrite,
            })?;
            print(report.trim_end())?;
        }
        Some(Command::Package {
            scene,
            name,
            out,
            overwrite,
            skip_run,
        }) => {
            let summary = package::package(&package::PackageOptions {
                scene,
                name,
                out,
                overwrite,
                skip_run,
            })?;
            let megabytes = summary.bytes as f64 / 1e6;
            tracing::info!("{} files, {megabytes:.1} MB", summary.files);
            print(&summary.out.display().to_string())?;
        }
        Some(Command::Installable { out }) => {
            package::installable(&out)?;
            print(&out.display().to_string())?;
        }
        Some(Command::Info) => {
            let gpu = render::Gpu::headless().map_err(EngineError::from)?;
            print(&gpu.info().to_string())?;
        }
    }
    Ok(())
}

/// `--reference` wins: the command line refuses it next to `--lighting`, and next
/// to `--resolution`, for a reference has every pixel.
fn capture_light(lighting: Lighting, reference: Option<u32>) -> CaptureLight {
    match reference {
        Some(samples) => CaptureLight::Reference { samples },
        None => CaptureLight::Mode(lighting),
    }
}

fn run_recording(
    view: &ViewArgs,
    game: bool,
    options: RunOptions,
    path: &Path,
) -> Result<(), CliError> {
    let mut app = view.game(game)?;
    check_can_write(path)?;
    app.record();
    let ended = quilha_engine::run(&mut app, options);
    // Also after an error: it may be what shows how to repeat it.
    if let Some(script) = app.recording()
        && save_recording(script, path)?
    {
        print(&path.display().to_string())?;
    }
    Ok(ended?)
}

/// Finds out before playing, and leaves what is there as it is.
fn check_can_write(path: &Path) -> Result<(), CliError> {
    let failed = |error| could_not_save(path, error);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    let is_new = !path.try_exists().map_err(failed)?;
    let mut file = std::fs::OpenOptions::new();
    file.append(true).create(true).open(path).map_err(failed)?;
    if is_new {
        std::fs::remove_file(path).map_err(failed)?;
    }
    Ok(())
}

/// Returns whether there was anything to save.
fn save_recording(script: &InputScript, path: &Path) -> Result<bool, CliError> {
    if script.inputs().next().is_none() {
        tracing::warn!(
            "nothing was played, so {} was not saved. Play for a moment before closing",
            path.display()
        );
        return Ok(false);
    }
    std::fs::write(path, script.to_ron()).map_err(|error| could_not_save(path, error))?;
    Ok(true)
}

fn could_not_save(path: &Path, error: io::Error) -> CliError {
    CliError::Save {
        path: path.to_owned(),
        reason: error.to_string(),
    }
}

fn read_script(path: &Path) -> Result<InputScript, CliError> {
    let text = std::fs::read_to_string(path).map_err(|source| CliError::Read {
        path: path.to_owned(),
        source,
    })?;
    Ok(InputScript::from_ron(&text, path).map_err(EngineError::from)?)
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

    /// As the editor calls it, with names that start with a dash.
    #[test]
    fn import_takes_any_name() {
        let args = [
            "quilha",
            "import",
            "--out=-a",
            "--together=-b",
            "--",
            "-b.fbx",
        ];
        let Ok(cli) = Cli::try_parse_from(args) else {
            panic!("the editor could not import");
        };
        let Some(Command::Import {
            file,
            out,
            together,
            overwrite,
            ..
        }) = cli.command
        else {
            panic!("another command");
        };
        assert_eq!(file, Path::new("-b.fbx"));
        assert_eq!(out.as_deref(), Some(Path::new("-a")));
        assert_eq!((together.as_deref(), overwrite), (Some("-b"), false));
    }

    #[test]
    fn profile_has_its_own_default_size_and_needs_frames() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        let Ok(Some(Command::Profile { view, json, .. })) = parse(&["quilha", "profile"]) else {
            panic!("profile takes no arguments");
        };
        assert_eq!((view.size, json), (ProfileOptions::default().size, false));
        let Ok(Some(Command::Shot { view, .. })) = parse(&["quilha", "shot"]) else {
            panic!("shot takes no arguments");
        };
        assert_eq!(view.size, (1280, 720));
        assert!(parse(&["quilha", "profile", "--frames", "0"]).is_err());
        assert!(parse(&["quilha", "profile", "--frames", "1"]).is_ok());
    }

    #[test]
    fn the_lighting_is_chosen_or_the_reference_drawn() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        for command in ["run", "shot", "profile"] {
            let args = ["quilha", command, "--lighting", "traced"];
            let Ok(Some(
                Command::Run { view, .. }
                | Command::Shot { view, .. }
                | Command::Profile { view, .. },
            )) = parse(&args)
            else {
                panic!("{command} takes --lighting");
            };
            assert_eq!(view.lighting, Lighting::Traced);
        }
        let play = ["quilha", "play", "workshop", "--input", "a.ron"];
        let with = |more: &[&'static str]| parse(&[&play[..], more].concat());
        let Ok(Some(Command::Play { lighting, .. })) = with(&["--lighting", "traced"]) else {
            panic!("play takes --lighting");
        };
        assert_eq!(lighting, Some(Lighting::Traced));
        let sharp = with(&["--resolution", "balanced"]);
        let Ok(Some(Command::Play { resolution, .. })) = sharp else {
            panic!("play takes --resolution");
        };
        assert_eq!(resolution, Some(Resolution::Balanced));
        let view = ["quilha", "profile", "--resolution", "performance"];
        let Ok(Some(Command::Profile { view, .. })) = parse(&view) else {
            panic!("profile takes --resolution");
        };
        assert_eq!(view.resolution, Resolution::Performance);

        let refused = |args: Result<Option<Command>, clap::Error>| match args {
            Ok(_) => panic!("it was accepted"),
            Err(error) => error.to_string(),
        };
        let error = refused(parse(&["quilha", "shot", "--lighting", "rays"]));
        assert!(error.contains("baked or traced"), "{error}");
        for args in [
            &["quilha", "shot", "--reference", "8", "--lighting", "baked"][..],
            &["quilha", "shot", "--reference", "0"],
            &["quilha", "run", "--reference", "8"],
        ] {
            refused(parse(args));
        }
        // A reference is a picture, which play only draws with --out.
        let error = refused(with(&["--reference", "8"]));
        assert!(error.contains("--out"), "{error}");
        refused(with(&[
            "--out",
            "a.png",
            "--reference",
            "8",
            "--lighting",
            "traced",
        ]));
        assert!(with(&["--out", "a.png", "--reference", "8"]).is_ok());
        assert!(parse(&["quilha", "shot", "--reference", "8"]).is_ok());

        assert_eq!(
            capture_light(Lighting::Baked, Some(8)),
            CaptureLight::Reference { samples: 8 }
        );
        assert_eq!(
            capture_light(Lighting::Traced, None),
            CaptureLight::Mode(Lighting::Traced)
        );
    }

    #[test]
    fn playing_needs_a_game_and_a_script() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        let play = ["quilha", "play", "workshop", "--input", "a.ron"];
        let Ok(Some(Command::Play { steps, out, .. })) = parse(&play) else {
            panic!("play needs nothing else");
        };
        assert_eq!((steps, out), (None, None));
        assert!(parse(&play[..3]).is_err());
        assert!(parse(&["quilha", "play", "demo", "--input", "a.ron"]).is_err());
        let file = ["quilha", "play", "a/scene.ron", "--input", "a.ron"];
        let Ok(Some(Command::Play { game, .. })) = parse(&file) else {
            panic!("play takes a scene file");
        };
        assert!(matches!(game, GameSource::File(path) if path == Path::new("a/scene.ron")));
        let Ok(Some(Command::Run { game, .. })) = parse(&["quilha", "run", "a.ron"]) else {
            panic!("run takes a scene file");
        };
        assert!(!game);
        assert!(parse(&["quilha", "run", "workshop", "--record", "a.png"]).is_err());

        let view = ViewArgs {
            scene: SceneSource::Named(SceneName::Demo),
            size: (1, 1),
            file: None,
            lighting: Lighting::Baked,
            resolution: Resolution::Native,
        };
        let record = |game| run_recording(&view, game, RunOptions::default(), Path::new("a.ron"));
        let error = record(false).unwrap_err().to_string();
        assert!(error.contains("run workshop --record"), "{error}");
        let error = record(true).unwrap_err().to_string();
        assert!(error.contains("run scene.ron --game"), "{error}");
        let error = read_script(Path::new("missing.ron")).unwrap_err();
        assert!(error.to_string().contains("missing.ron"), "{error}");
    }

    #[test]
    fn a_recording_is_checked_before_and_never_empty() {
        let folder = std::env::temp_dir().join(format!("quilha-record-{}", std::process::id()));
        let path = folder.join("new/tour.ron");
        check_can_write(&path).unwrap();
        assert!(!path.exists() && folder.join("new").is_dir());

        let script = |text| InputScript::from_ron(text, &path).unwrap();
        let some = script("(version: 1, steps: [(count: 3, hold: [Forward])])");
        let none = script("(version: 1, steps: [])");
        assert!(!save_recording(&none, &path).unwrap() && !path.exists());
        assert!(save_recording(&some, &path).unwrap());
        // What was there stays until there is something to save.
        let saved = std::fs::read_to_string(&path).unwrap();
        check_can_write(&path).unwrap();
        assert!(!save_recording(&none, &path).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);

        // A folder with the name of the file, and a file with that of a folder.
        for bad in [folder.join("new"), path.join("tour.ron")] {
            let error = check_can_write(&bad).unwrap_err().to_string();
            assert!(error.contains("Check the folder"), "{error}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The tests run in the folder of this crate.
    #[test]
    fn the_workshop_opens_from_the_root_of_the_repository() {
        let workshop = GameSource::Named(GameName::Workshop);
        let error = workshop.open().err().unwrap().to_string();
        assert!(error.contains(demo_workshop::SCENE), "{error}");
        assert!(error.contains("root folder"), "{error}");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let app = open_workshop(&root.join(demo_workshop::SCENE)).unwrap();
        assert_eq!(app.report().step, 0);
    }

    #[test]
    fn model_files_only_open_in_model_scenes() {
        let open = |scene, file: &str| {
            let view = ViewArgs {
                scene: SceneSource::Named(scene),
                size: (1, 1),
                file: Some(file.into()),
                lighting: Lighting::Baked,
                resolution: Resolution::Native,
            };
            view.open().err().map(|error| error.to_string())
        };
        let error = open(SceneName::Triangle, "boat.glb").unwrap();
        assert!(error.contains("--file"), "{error}");
        let scene = ViewArgs {
            scene: SceneSource::File("scene.ron".into()),
            size: (1, 1),
            file: Some("boat.glb".into()),
            lighting: Lighting::Baked,
            resolution: Resolution::Native,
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
