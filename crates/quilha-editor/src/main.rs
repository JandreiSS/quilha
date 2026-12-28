//! `quilha-editor`: opens a project in the visual editor.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use quilha_editor::{Edit, EditorError, Harness, Level};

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
    #[error(
        "a janela do editor ainda não existe. Use --shot editor.png para ver a cena em uma imagem"
    )]
    NoWindow,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    quilha_core::init_logging();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("erro: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), CliError> {
    let shot = cli.shot.as_deref().ok_or(CliError::NoWindow)?;
    let folder = |path: &Path| {
        let path = path.to_owned();
        move |error| CliError::Folder { path, error }
    };
    // It is given from here, and not from the project.
    let shot = std::path::absolute(shot).map_err(folder(shot))?;
    // From inside of it every path is short, in the documents and in what is told.
    std::env::set_current_dir(&cli.project).map_err(folder(&cli.project))?;

    let mut editor = Harness::open(Path::new("."), cli.scene.as_deref(), cli.size)?;
    let notices = editor.editor().notices().iter();
    let errors = notices.filter(|notice| notice.level == Level::Error);
    let errors: Vec<&str> = errors.map(|notice| notice.text.as_str()).collect();
    if !errors.is_empty() {
        return Err(CliError::Scene(errors.join("\n")));
    }
    if let Some(id) = cli.select {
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
        path: shot.clone(),
        error,
    };
    if let Some(folder) = shot.parent() {
        std::fs::create_dir_all(folder).map_err(|error| failed(error.to_string()))?;
    }
    image
        .save(&shot)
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
        (Ok(width), Ok(height)) if width >= 640 && height >= 480 => Ok((width, height)),
        (Ok(_), Ok(_)) => Err("o editor precisa de pelo menos 640x480".to_owned()),
        _ => Err(help()),
    }
}
