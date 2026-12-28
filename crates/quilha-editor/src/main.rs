//! `quilha-editor`: opens a project in the visual editor.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use quilha_editor::{
    ERROR_MARK, Edit, Editor, EditorError, Harness, Level, SMALLEST, open_window, play,
};
use quilha_engine::Project;

/// Editor visual de cenas da Quilha
#[derive(Parser)]
#[command(name = "quilha-editor", version)]
struct Cli {
    /// Cena a abrir, a partir da pasta do projeto
    #[arg(value_name = "CENA")]
    scene: Option<String>,
    /// Pasta com as cenas e os modelos
    #[arg(long, value_name = "PASTA", default_value = ".")]
    project: PathBuf,
    /// Salva uma imagem do editor, sem abrir janela
    #[arg(long, value_name = "ARQUIVO.png", value_parser = parse_png)]
    shot: Option<PathBuf>,
    /// Tamanho da imagem em pixels, como LARGURAxALTURA
    #[arg(long, default_value = "2560x1440", value_parser = parse_size, requires = "shot")]
    size: (u32, u32),
    /// Seleciona esta entidade antes da imagem
    #[arg(long, value_name = "ID", requires = "shot")]
    select: Option<String>,
    /// Abre a janela sem tomar o foco, para quem só vai olhar
    #[arg(long, hide = true, conflicts_with_all = ["shot", "play"])]
    inactive: bool,
    /// Joga a cena que vem pela entrada padrão. O editor usa em Testar
    #[arg(long, hide = true, conflicts_with = "shot")]
    play: bool,
    /// Em vez de abrir a janela do jogo, dá esta quantidade de passos
    #[arg(long, hide = true, value_name = "PASSOS", requires = "play")]
    steps: Option<u64>,
}

#[derive(Debug, thiserror::Error)]
enum CliError {
    #[error(transparent)]
    Editor(#[from] EditorError),
    #[error("não foi possível usar a pasta {path}: {error}. Confira o caminho de --project")]
    Folder {
        path: PathBuf,
        error: std::io::Error,
    },
    #[error("{0}")]
    Scene(String),
    #[error("não há uma entidade {id:?} na cena. Há: {known}")]
    NoEntity { id: String, known: String },
    #[error("não foi possível salvar {path}: {error}. Confira a pasta e as permissões")]
    Save { path: PathBuf, error: String },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    quilha_core::init_logging();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{ERROR_MARK}{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), CliError> {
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
    std::env::set_current_dir(&cli.project).map_err(folder(&cli.project))?;

    if cli.play {
        return Ok(play(cli.scene.as_deref().map(Path::new), cli.steps)?);
    }
    match shot {
        Some(shot) => save_shot(&cli, &shot),
        None => edit(&cli),
    }
}

/// A scene that does not open is told in the window, where another can be chosen.
fn edit(cli: &Cli) -> Result<(), CliError> {
    let project = Project::open(Path::new(".")).map_err(EditorError::from)?;
    let mut editor = Editor::new(project);
    if let Some(path) = &cli.scene {
        editor.perform(Edit::Open {
            path: path.clone(),
            discard: false,
        });
    }
    Ok(open_window(editor, !cli.inactive)?)
}

fn save_shot(cli: &Cli, shot: &Path) -> Result<(), CliError> {
    let mut editor = Harness::open(Path::new("."), cli.scene.as_deref(), cli.size)?;
    let notices = editor.editor().notices().iter();
    let errors = notices.filter(|notice| notice.level == Level::Error);
    let errors: Vec<&str> = errors.map(|notice| notice.text.as_str()).collect();
    if !errors.is_empty() {
        return Err(CliError::Scene(errors.join("\n")));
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

fn parse_png(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    match path.extension() {
        Some(extension) if extension.eq_ignore_ascii_case("png") => Ok(path),
        _ => Err("use um nome que termine em .png, como out/editor.png".to_owned()),
    }
}

fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let help = || "use LARGURAxALTURA em pixels, como 2560x1440".to_owned();
    let (width, height) = text.split_once('x').ok_or_else(help)?;
    match (width.parse(), height.parse()) {
        (Ok(width), Ok(height)) if width >= SMALLEST.0 && height >= SMALLEST.1 => {
            Ok((width, height))
        }
        (Ok(_), Ok(_)) => Err(format!(
            "o editor precisa de pelo menos {}x{}",
            SMALLEST.0, SMALLEST.1
        )),
        _ => Err(help()),
    }
}
