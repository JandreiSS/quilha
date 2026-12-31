//! Playing the game of a package, in a window or without one.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::Parser;
use clap::error::ErrorKind;
use quilha_engine::render::RenderError;
use quilha_engine::scene::{Document, SceneErrors, check_materials, check_sprites};
use quilha_engine::{
    CaptureOptions, EngineError, Input, InputScript, RunOptions, ScriptError, capture_after, run,
    simulate,
};

use crate::fatal::{ERROR_FILE, report_fatal, writable_place};
use crate::manifest::Manifest;

pub const LOG_FILE: &str = "log.txt";

/// Steps of a game played without a script.
const IDLE_STEPS: usize = 60;

#[derive(Parser, Debug)]
#[command(
    name = "quilha-player",
    version,
    about = "Plays the game beside this program"
)]
struct Args {
    /// Play without a window, from a script of inputs if given, and print where
    /// the game ended as JSON
    #[arg(long, num_args = 0..=1, value_name = "SCRIPT")]
    play: Option<Option<PathBuf>>,
    /// Stop after this many steps of 1/60 s [default: the whole script, or 60]
    #[arg(long, requires = "play")]
    steps: Option<usize>,
    /// Also draw the last step and save it as PNG
    #[arg(long, requires = "play", value_name = "PNG")]
    out: Option<PathBuf>,
    /// Size of that image, as WIDTHxHEIGHT
    #[arg(long, requires = "out", default_value = "1280x720", value_parser = parse_size)]
    size: (u32, u32),
}

/// Whether the arguments ask for a game without a window, however `--play` is
/// written. Nothing is then shown to anyone.
pub fn is_headless(args: &[OsString]) -> bool {
    args.iter()
        .filter_map(|arg| OsStr::to_str(arg))
        .any(|arg| arg == "--play" || arg.starts_with("--play="))
}

/// What to do about arguments that cannot be read, such as a file dropped on the
/// program. Without a console, `clap` would say it to nobody.
fn refuse(
    error: &clap::Error,
    folder: &Path,
    headless: bool,
    console: bool,
    open: &mut dyn FnMut(&Path),
) -> u8 {
    let asked = matches!(
        error.kind(),
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
    );
    let code = u8::try_from(error.exit_code()).unwrap_or(2);
    if asked || headless || console {
        let _ = error.print();
        return code;
    }
    if let Some((_, log)) = writable_place(folder, LOG_FILE) {
        quilha_core::init_logging_to(log);
    }
    let said = error.to_string();
    let first = said.lines().next().unwrap_or_default();
    let cause = format!(
        "o programa recebeu um argumento que não entende ({})",
        first.trim_start_matches("error: ")
    );
    let advice = "Abra o jogo com dois cliques no programa, sem arrastar arquivos para cima dele.";
    report_fatal(folder, &cause, advice, headless, console, open);
    code
}

fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let side = |side: &str| side.parse().ok().filter(|&side| side > 0);
    text.split_once('x')
        .and_then(|(width, height)| Some((side(width)?, side(height)?)))
        .ok_or_else(|| "expected WIDTHxHEIGHT, for example 1280x720".to_owned())
}

/// Why the game cannot be played. Read by the player, so in Portuguese; what the
/// engine says stays in English.
#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error("não foi possível ler {}: {source}", path.display())]
    NoManifest { path: PathBuf, source: io::Error },
    #[error("{} está com defeito: {reason}", path.display())]
    BadManifest { path: PathBuf, reason: String },
    #[error("a cena {scene:?} do game.ron não está dentro da pasta data")]
    BadScene { scene: String },
    #[error(transparent)]
    Scene(#[from] SceneErrors),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error("não foi possível ler o roteiro {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Script(#[from] ScriptError),
    #[error("não foi possível salvar {}: {reason}", path.display())]
    Save { path: PathBuf, reason: String },
    #[error("não foi possível escrever o relatório: {0}")]
    Report(String),
}

impl PlayerError {
    /// What the player can try.
    pub fn advice(&self) -> &'static str {
        match self {
            Self::NoManifest { .. } | Self::BadManifest { .. } | Self::BadScene { .. } => {
                "Copie ou extraia de novo a pasta inteira do jogo. O programa precisa do \
                 game.ron e da pasta data ao lado dele."
            }
            Self::Scene(_) | Self::Engine(EngineError::Asset(_)) => {
                "Um arquivo do jogo falta ou está com defeito. Copie ou extraia de novo a \
                 pasta inteira do jogo."
            }
            Self::Engine(EngineError::Render(
                RenderError::NoAdapter { .. }
                | RenderError::Device(_)
                | RenderError::SurfaceUnsupported
                | RenderError::Surface(_)
                | RenderError::DeviceLost(_),
            )) => {
                "Atualize o driver de vídeo pelo site da NVIDIA, da AMD ou da Intel e abra o \
                 jogo de novo. O jogo precisa de Vulkan ou DirectX 12."
            }
            Self::Engine(EngineError::Render(RenderError::OutOfMemory)) => {
                "Feche outros programas e abra o jogo de novo."
            }
            _ => {
                "Abra o jogo de novo. Se repetir, envie este arquivo e o log.txt a quem \
                 entregou o jogo."
            }
        }
    }
}

/// Shows a text file to the player. Elsewhere than on Windows, stderr has it.
pub fn open_with_notepad(path: &Path) {
    if cfg!(windows)
        && let Err(error) = std::process::Command::new("notepad.exe").arg(path).spawn()
    {
        tracing::error!("could not open {}: {error}", path.display());
    }
}

/// Plays the game of `folder` as `args` ask, the first of them being the name of
/// the program, and returns the exit code. `open` is how an error is shown when
/// there is no `console`.
pub fn execute(
    args: impl IntoIterator<Item = OsString>,
    folder: &Path,
    console: bool,
    open: &mut dyn FnMut(&Path),
) -> u8 {
    let args: Vec<OsString> = args.into_iter().collect();
    let headless = is_headless(&args);
    let args = match Args::try_parse_from(args) {
        Ok(args) => args,
        Err(error) => return refuse(&error, folder, headless, console, open),
    };
    if let Some((_, log)) = writable_place(folder, LOG_FILE) {
        quilha_core::init_logging_to(log);
    }
    // One of an earlier run would look like the news of this one.
    let _ = fs::remove_file(folder.join(ERROR_FILE));
    match play(&args, folder) {
        Ok(()) => 0,
        Err(error) => {
            let headless = args.play.is_some();
            let cause = error.to_string();
            report_fatal(folder, &cause, error.advice(), headless, console, open);
            1
        }
    }
}

fn play(args: &Args, folder: &Path) -> Result<(), PlayerError> {
    let manifest = Manifest::read(folder)?;
    let document = Document::open(manifest.scene_path(folder)?)?;
    // The engine only warns about an image or a material it cannot read, and the
    // game would open with holes in it.
    let mut broken = check_sprites(&document);
    broken.extend(check_materials(&document));
    if !broken.is_empty() {
        return Err(SceneErrors(broken).into());
    }
    let mut app = demo_catalog::open_game(&document)?;
    let Some(script) = &args.play else {
        let options = RunOptions {
            // Kept for as long as the program runs, which this is all of.
            title: Some(Box::leak(manifest.name.into_boxed_str())),
            ..RunOptions::default()
        };
        return Ok(run(&mut app, options)?);
    };

    let script = script.as_deref().map(read_script).transpose()?;
    let inputs: Box<dyn Iterator<Item = Input> + '_> = match &script {
        Some(script) => Box::new(script.inputs().take(args.steps.unwrap_or(usize::MAX))),
        None => Box::new(std::iter::repeat_n(
            Input::default(),
            args.steps.unwrap_or(IDLE_STEPS),
        )),
    };
    match &args.out {
        Some(out) => {
            let options = CaptureOptions {
                size: args.size,
                ..Default::default()
            };
            let image = capture_after(&mut app, inputs, options)?;
            let saved = |reason: String| PlayerError::Save {
                path: out.clone(),
                reason,
            };
            image.save(out).map_err(|error| saved(error.to_string()))?;
        }
        None => simulate(&mut app, inputs),
    }
    let report = serde_json::to_string_pretty(&app.report())
        .map_err(|error| PlayerError::Report(error.to_string()))?;
    let mut out = io::stdout().lock();
    writeln!(out, "{report}")
        .and_then(|()| out.flush())
        .map_err(|error| PlayerError::Report(error.to_string()))
}

fn read_script(path: &Path) -> Result<InputScript, PlayerError> {
    let text = fs::read_to_string(path).map_err(|source| PlayerError::Read {
        path: path.to_owned(),
        source,
    })?;
    Ok(InputScript::from_ron(&text, path)?)
}
