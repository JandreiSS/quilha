//! `quilha`: runs and inspects the engine from the terminal.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use demo_basic::{BasicDemo, TriangleDemo};
use demo_model::{AssetError, ModelDemo};
use quilha_engine::{App, CaptureOptions, EngineError, RunOptions, render};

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
    /// Show the GPU in use
    Info,
}

#[derive(Args)]
struct ViewArgs {
    #[arg(value_enum, default_value_t = SceneName::Demo)]
    scene: SceneName,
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
        Ok(match self.scene {
            SceneName::Model => Box::new(model()?),
            SceneName::ModelOrtho => Box::new(model()?.orthographic()),
            _ if self.file.is_some() => return Err(CliError::FileWithoutModel),
            SceneName::Demo => Box::new(BasicDemo::default()),
            SceneName::Triangle => Box::new(TriangleDemo),
        })
    }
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
            println!("{}", out.display());
        }
        Some(Command::Info) => {
            let gpu = render::Gpu::headless().map_err(EngineError::from)?;
            println!("{}", gpu.info());
        }
    }
    Ok(())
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
    fn model_files_only_open_in_model_scenes() {
        let open = |scene, file: &str| {
            let view = ViewArgs {
                scene,
                size: (1, 1),
                file: Some(file.into()),
            };
            view.open().err().map(|error| error.to_string())
        };
        let error = open(SceneName::Triangle, "boat.glb").unwrap();
        assert!(error.contains("--file"), "{error}");
        let error = open(SceneName::Model, "missing.glb").unwrap();
        assert!(error.contains("missing.glb"), "{error}");
    }

    #[test]
    fn only_png_names_are_accepted() {
        assert!(parse_png("out/a.PNG").is_ok());
        for invalid in ["photo.jpg", "png", "out/", "a.png.txt"] {
            assert!(parse_png(invalid).is_err(), "{invalid}");
        }
    }
}
