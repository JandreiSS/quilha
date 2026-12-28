//! Everything the editor says, in Portuguese.
//!
//! Components, fields and variants keep the names they have in the file, which
//! are also the ones that commands and the MCP server use. Only their
//! descriptions are translated. What is not here, such as a component made after
//! this table, is shown in English.

use std::fmt::Write;
use std::io;
use std::path::{Path, PathBuf};

use quilha_engine::assets::AssetError;
use quilha_engine::render::RenderError;
use quilha_engine::scene::{
    ComponentKind, ComponentSchema, FieldSchema, LightStatus, Problem, SceneError, SceneErrors,
    VariantSchema,
};
use quilha_engine::{AssetKind, EngineError, ProjectError};

use crate::gizmo::{Axes, Handle};
use crate::state::{Colliders, Question, Template};
use crate::ui::Act;

/// Labels of buttons and panels.
pub mod label {
    pub const OPEN: &str = "Abrir";
    pub const NEW: &str = "Nova";
    pub const SAVE: &str = "Salvar";
    pub const SAVE_AS: &str = "Salvar como";
    pub const UNDO: &str = "Desfazer";
    pub const REDO: &str = "Refazer";
    pub const SNAP: &str = "Encaixe";
    pub const COLLIDERS: &str = "Colisores";
    pub const PLAY: &str = "Testar";
    pub const STOP: &str = "Parar";
    pub const BAKE: &str = "Refazer luz";
    pub const SAVE_AND_BAKE: &str = "Salvar e refazer luz";
    pub const BAKING: &str = "Refazendo a luz...";

    pub const HIERARCHY: &str = "Hierarquia";
    pub const INSPECTOR: &str = "Inspetor";
    pub const ASSETS: &str = "Arquivos";
    pub const NOTICES: &str = "Avisos";

    pub const CREATE: &str = "Criar";
    pub const DUPLICATE: &str = "Duplicar";
    pub const DELETE: &str = "Apagar";
    pub const RENAME: &str = "Renomear";
    pub const FRAME: &str = "Enquadrar";
    pub const NAME: &str = "Nome";
    pub const ID: &str = "Id";
    pub const PARENT: &str = "Pai";
    pub const NO_PARENT: &str = "Nenhum";
    pub const KEEP_PLACE: &str = "Manter no lugar";
    pub const ADD_COMPONENT: &str = "Acrescentar componente";
    pub const REMOVE_COMPONENT: &str = "Remover componente";
    pub const PLACE: &str = "Colocar na cena";
    pub const PATH: &str = "Caminho";
    pub const TRY_AGAIN: &str = "Tentar de novo";
    pub const FIRST_CLIP: &str = "(o primeiro)";
    pub const NO_SELECTION: &str = "Nada selecionado";
    pub const UNSAVED: &str = "não salva";
    pub const NO_FILE: &str = "cena sem arquivo";

    pub const CANCEL: &str = "Cancelar";
    pub const CLOSE: &str = "Fechar";
    pub const DISCARD: &str = "Descartar mudanças";
    pub const REPLACE: &str = "Substituir";
    pub const SAVE_ANYWAY: &str = "Salvar assim mesmo";
    pub const RELOAD: &str = "Recarregar";
    pub const RELOAD_AND_LOSE: &str = "Recarregar (perde as minhas)";
    pub const KEEP_MINE: &str = "Manter as minhas";

    pub const SHORTCUTS: &str = "Atalhos";
    pub const GRID: &str = "Grade";
    pub const SELECT: &str = "Selecionar";
    pub const FLY: &str = "Voar";
    pub const SEARCH: &str = "Buscar";
    pub const NEW_SCENE: &str = "Nova cena";
    pub const OPEN_SCENE: &str = "Abrir cena";
    pub const CREATE_ENTITY: &str = "Criar entidade";
    pub const CREATE_BELOW: &str = "Criar abaixo desta";
    pub const TO_ROOT: &str = "Mover para a raiz";
    pub const OPEN_ALL: &str = "Expandir tudo";
    pub const CLOSE_ALL: &str = "Recolher tudo";
    pub const KIND: &str = "Tipo";
    pub const START_FROM: &str = "Começar de";
    pub const IN_THE_VIEW: &str = "Na vista";
    pub const CHOOSE: &str = "Escolher";
    pub const CHOOSE_MODEL: &str = "Escolha o modelo";
    pub const BACK: &str = "Voltar";
    pub const STRENGTH: &str = "Intensidade";
    pub const ALL: &str = "Tudo";
    pub const SCENES: &str = "Cenas";
    pub const MODELS: &str = "Modelos";
    pub const REFRESH: &str = "Atualizar";
    pub const CLEAR: &str = "Limpar";
    pub const EMPTY_SCENE: &str = "A cena está vazia";
    pub const UNSAVED_TITLE: &str = "Mudanças não salvas";
    pub const REPLACE_TITLE: &str = "Substituir o arquivo?";
    pub const COMMENTS_TITLE: &str = "Comentários no arquivo";

    pub const FIXED: &str = "Fixo";
    pub const DYNAMIC: &str = "Dinâmico";
    pub const KINEMATIC: &str = "Cinemático";
    pub const SENSOR: &str = "Sensor";
    pub const WALKER: &str = "Personagem";
}

/// What the editor tells about itself.
pub mod text {
    pub const CONFLICT: &str = "O arquivo mudou no disco e você tem mudanças que não foram \
        salvas. Escolha entre recarregar, manter as suas ou salvar com outro nome";
    pub const CONFLICT_REDO: &str = "O arquivo mudou no disco. Recarregar apaga o que você ainda \
        pode refazer";
    pub const MISSING: &str = "O arquivo da cena não está mais no disco. Salve para gravá-lo de \
        novo";
    pub const RELOADED: &str = "A cena foi recarregada do disco";
    pub const NOTHING_TO_RELOAD: &str = "Esta cena ainda não está em um arquivo, então não há o \
        que recarregar";
    pub const NOTHING_TO_SAVE: &str = "A cena já está salva";
    pub const NO_PATH: &str = "Esta cena ainda não tem arquivo. Use Salvar como e dê um caminho, \
        como cenas/sala.ron";
    pub const MODEL_NEEDS_FILE: &str = "Esta cena ainda não tem arquivo, e o caminho de um modelo \
        parte da pasta da cena. Use Salvar como antes, ou comece com Nova, que já pede o caminho";
    pub const NOT_A_COMMAND: &str = "Para abrir e salvar, use os botões Abrir e Salvar, que \
        protegem o que não foi salvo";
    pub const BAKED: &str = "A luz foi refeita";
    pub const ALREADY_BAKING: &str = "A luz já está sendo refeita. Espere terminar";
    pub const NOTHING_TO_BAKE: &str = "Esta cena não usa luz pré-calculada. Acrescente um \
        LightVolume a uma entidade, com Transform.scale do tamanho da sala";
    pub const NO_WALKER: &str = "Esta cena não tem um Walker, então o teste abre com a câmera \
        livre e sem física. Voe com o botão direito e W A S D, e saia com Esc. Acrescente um \
        Walker para andar por ela";

    pub const PLAYING: &str = "Jogo em andamento";
    pub const PLAYING_MORE: &str = "A cena fica parada aqui até o teste terminar";
    pub const FLY_HINT: &str = "Botão direito + W A S D para voar";
    pub const FLYING_HINT: &str = "W A S D voa, Q desce, E sobe, Shift acelera";
    pub const LOADING: &str = "Carregando modelos...";
    pub const LIGHT_OLD: &str = "Luz desatualizada";
    pub const LIGHT_MISSING: &str = "Luz não calculada";
    pub const EMPTY_VIEW: &str = "Use Criar para acrescentar a primeira entidade, ou arraste um \
        modelo da lista de arquivos até aqui";
    pub const NOTHING_FOUND: &str = "Nada encontrado";
    pub const NO_ASSETS: &str = "Não há cenas nem modelos na pasta do projeto";
    pub const NO_NOTICES: &str = "Nenhum aviso";
    pub const PICK_SOMETHING: &str = "Clique em algo na vista ou na hierarquia para ver e mudar \
        seus componentes";
    pub const COLOR: &str = "Escolher a cor";
    pub const ID_FIXED: &str = "O id nasce do nome e não muda ao renomear";
    pub const REFUSED_HELP: &str = "Corrija o texto, ou tecle Esc para desistir dele";
    pub const PATH_HELP: &str = "A partir da pasta do projeto, como cenas/sala.ron. Pode ficar \
        sem o .ron, e a pasta é criada se faltar";
    pub const PLACE_HELP: &str = "Põe o modelo na cena, no chão, no meio da vista. Também dá para \
        arrastar a linha até a vista";
    pub const KEEP_PLACE_HELP: &str = "Ao mudar de pai, ajusta o Transform para a entidade não \
        sair do lugar. Desligado, os números ficam e ela se move com o novo pai";
    pub const NOTHING_TO_CHOOSE: &str = "Não há modelos na pasta do projeto. Copie um .glb ou \
        .gltf para ela";
    pub const COLLIDERS_HELP: &str = "Mostra as formas que a física usa";
    pub const SEARCH_OR_TYPE: &str = "Busque pelo nome, ou digite o caminho";
    pub const OR: &str = " ou ";
    pub const GRID_HELP: &str = "Mostra o chão em quadrados de 1 metro";

    // Handles and keyboard, with the English next to each.
    // "Move"
    pub const MOVE: &str = "Mover";
    // "Move X", "Move Y", "Move Z"
    pub const MOVES: [&str; 3] = ["Mover X", "Mover Y", "Mover Z"];
    // "Move Y and Z", "Move X and Z", "Move X and Y"
    pub const PLANES: [&str; 3] = ["Mover Y e Z", "Mover X e Z", "Mover X e Y"];
    // "Width", "Height", "Depth"
    pub const SIZES: [&str; 3] = ["Largura", "Altura", "Profundidade"];
    // "Turn X", "Turn Y", "Turn Z"
    pub const TURNS: [&str; 3] = ["Girar X", "Girar Y", "Girar Z"];
    // "Whole size"
    pub const WHOLE: &str = "Tamanho todo";
    // "Axes: object"
    pub const OBJECT_AXES: &str = "Eixos: objeto";
    // "Axes: world"
    pub const WORLD_AXES: &str = "Eixos: mundo";
    // "Use the axes of the object or of the world to move and turn"
    pub const AXES_HELP: &str = "Usar os eixos do objeto ou do mundo para mover e girar";
    // "Moves, sizes and turns in these steps. Ctrl turns it on or off during a drag"
    pub const SNAP_HELP: &str = "Move, redimensiona e gira nestes passos. Ctrl liga ou desliga \
        durante o arrasto";
    // "Click to type the exact value"
    pub const EXACT_VALUE_HELP: &str = "Clique para digitar o valor exato";
    // "Type the exact value, Ctrl inverts the snap, Esc cancels"
    pub const PULL_HINT: &str = "Digite o valor exato, Ctrl inverte o encaixe, Esc cancela";
    // "Type the exact value, Shift keeps the proportions, Alt sizes from the center, Ctrl
    // inverts the snap, Esc cancels"
    pub const SIZE_HINT: &str = "Digite o valor exato, Shift mantém a proporção, Alt usa o \
        centro, Ctrl inverte o encaixe, Esc cancela";
    // "Shift: larger step, Ctrl: smaller step, Esc cancels"
    pub const NUDGE_HINT: &str = "Shift: passo maior, Ctrl: passo menor, Esc cancela";
}

/// What the mouse and the keys do over the picture.
pub(crate) const VIEW_KEYS: [(&str, &str); 16] = [
    ("Clique", "Selecionar"),
    ("Botão direito + mouse", "Olhar em volta"),
    ("Botão direito + W A S D", "Voar"),
    ("Botão direito + Q ou E", "Descer ou subir"),
    ("Shift ao voar", "Ir mais rápido"),
    ("Roda do mouse", "Aproximar ou afastar"),
    ("Ctrl ao arrastar", "Inverter o encaixe"),
    // "Shift while sizing", "Keep the proportions"
    ("Shift ao redimensionar", "Manter a proporção"),
    // "Alt while sizing", "Size from the center"
    ("Alt ao redimensionar", "Redimensionar pelo centro"),
    // "Numbers while dragging", "Type the exact value"
    ("Números ao arrastar", "Digitar o valor exato"),
    // "Arrows", "Move by 1 cm"
    ("Setas", "Mover 1 cm"),
    // "Page Up or Page Down", "Raise or lower by 1 cm"
    ("Page Up ou Page Down", "Subir ou descer 1 cm"),
    // "Shift or Ctrl + arrows", "Move by 10 cm or 1 mm"
    ("Shift ou Ctrl + setas", "Mover 10 cm ou 1 mm"),
    // "Alt + arrows", "Turn by 5 degrees"
    ("Alt + setas", "Girar 5 graus"),
    // "Alt + Page Up or Page Down", "Turn by 5 degrees around Z"
    ("Alt + Page Up ou Page Down", "Girar 5 graus em Z"),
    // "Alt + Shift or Ctrl + arrows", "Turn by 45 degrees or 1 degree"
    ("Alt + Shift ou Ctrl + setas", "Girar 45 graus ou 1 grau"),
];

pub(crate) fn template_help(template: Template) -> &'static str {
    match template {
        Template::Empty => "Só um lugar: serve para juntar outras entidades abaixo dela",
        Template::Cube => "Um cubo de 1 metro",
        Template::Sphere => "Uma esfera de 1 metro",
        Template::Plane => "Um quadrado de 1 metro no chão",
        Template::PointLight => "Uma lâmpada que ilumina em todas as direções",
        Template::SpotLight => "Uma lâmpada que ilumina em cone",
        Template::Camera => "O ponto de vista da cena. Só pode haver uma",
        Template::Sun => "A luz do sol. Só pode haver um",
        Template::Sky => "As cores do céu. Só pode haver um",
    }
}

pub(crate) fn act(act: Act) -> &'static str {
    match act {
        Act::New => "Começar uma cena nova",
        Act::Open => "Abrir uma cena do projeto",
        Act::Save => "Salvar a cena no arquivo dela",
        Act::SaveAs => "Salvar a cena em outro arquivo",
        Act::Undo => "Desfazer a última mudança",
        Act::Redo => "Refazer o que foi desfeito",
        Act::Create => "Criar uma entidade",
        Act::Duplicate => "Duplicar a seleção, com o que está abaixo dela",
        Act::Delete => "Apagar a seleção, com o que está abaixo dela",
        Act::Rename => "Renomear a seleção",
        Act::Frame => "Enquadrar a seleção, ou a cena toda",
        Act::Axes => text::AXES_HELP,
        Act::Play => "Testar o jogo com a cena como está agora",
        Act::Escape => "Cancelar o arrasto, ou tirar a seleção",
        Act::Shortcuts => "Mostrar os atalhos",
    }
}

/// What the entity will be called in the file, while its name is typed.
pub fn future_id(id: &str) -> String {
    format!("Id: {id}")
}

/// What a handle does, in a word or two.
pub fn handle(handle: Handle) -> &'static str {
    match handle {
        Handle::Move(axis) => text::MOVES[axis],
        Handle::Plane(axis) => text::PLANES[axis],
        Handle::Size(axis) => text::SIZES[axis],
        Handle::Turn(axis) => text::TURNS[axis],
        Handle::All => text::WHOLE,
    }
}

/// Meters, in the unit that needs no zeros.
pub fn distance(meters: f64) -> String {
    match meters {
        ..0.01 => format!("{} mm", (meters * 1000.0).round()),
        ..1.0 => format!("{} cm", (meters * 100.0).round()),
        _ => format!("{meters} m"),
    }
}

pub fn angle(degrees: f64) -> String {
    format!("{degrees}°")
}

pub fn remove_component(name: &str) -> String {
    format!("Remover {name}")
}

pub fn limits(min: &str, max: &str) -> String {
    format!("De {min} a {max}")
}

/// How large a file is.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} KB", bytes / 1_000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6).replace('.', ","),
    }
}

pub fn axes(axes: Axes) -> &'static str {
    match axes {
        Axes::Object => text::OBJECT_AXES,
        Axes::World => text::WORLD_AXES,
    }
}

pub fn colliders(colliders: Colliders) -> &'static str {
    match colliders {
        Colliders::None => "Nenhum",
        Colliders::Selection => "Da seleção",
        Colliders::All => "Todos",
    }
}

/// Also the name suggested for what is created.
pub fn template(template: Template) -> &'static str {
    match template {
        Template::Empty => "Vazio",
        Template::Cube => "Cubo",
        Template::Sphere => "Esfera",
        Template::Plane => "Plano",
        Template::PointLight => "Luz pontual",
        Template::SpotLight => "Refletor",
        Template::Camera => "Câmera",
        Template::Sun => "Sol",
        Template::Sky => "Céu",
    }
}

pub fn asset(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Scene => "Cena",
        AssetKind::Model => "Modelo",
        AssetKind::Script => "Roteiro",
    }
}

pub fn light(status: LightStatus) -> &'static str {
    match status {
        LightStatus::NotUsed => "Sem luz pré-calculada",
        LightStatus::Missing => "A luz ainda não foi calculada: o céu ilumina a cena",
        LightStatus::Outdated => "A luz é de antes das últimas mudanças",
        LightStatus::Current => "A luz está atual",
        LightStatus::Unknown => "Esperando os modelos para conferir a luz",
    }
}

pub fn question(question: &Question) -> String {
    match question {
        Question::Unsaved { .. } => {
            "Há mudanças que não estão no arquivo da cena. O que fazer com elas?".to_owned()
        }
        Question::Replace { path, .. } => format!(
            "O arquivo {} já existe. Se você o substituir, o que há nele se perde",
            path.display()
        ),
        Question::Comments { .. } => "O arquivo tem comentários, e eles se perdem ao salvar pelo \
             editor. Para ficar com eles, cancele e use Salvar como"
            .to_owned(),
    }
}

pub(crate) fn saved(path: &Path) -> String {
    format!("Cena salva em {}", path.display())
}

pub(crate) fn already_there(path: &str) -> String {
    format!("{path} já existe. Use Abrir, ou dê outro nome à cena nova")
}

pub(crate) fn unreadable(path: &Path, error: &io::Error) -> String {
    format!(
        "Não foi possível ler {} para conferir se ele mudou ({error}), então nada foi salvo. Veja \
         se outro programa está usando o arquivo, ou use Salvar como",
        path.display()
    )
}

pub(crate) fn cannot_create_folder(folder: &Path, error: &io::Error) -> String {
    format!(
        "Não foi possível criar a pasta {} ({error}). Confira as permissões ou salve em outra",
        folder.display()
    )
}

pub(crate) fn model_left_behind(path: &str, users: usize) -> String {
    let users = match users {
        1 => "1 entidade".to_owned(),
        _ => format!("{users} entidades"),
    };
    format!(
        "Model.path parte da pasta da cena, e agora não há modelo em {path:?}, usado por {users}. \
         Corrija o caminho no inspetor, ou salve a cena na pasta de antes"
    )
}

/// Of [`Preview::model_errors`](quilha_engine::scene::Preview::model_errors).
pub fn model_error(path: &str, error: &str) -> String {
    format!("O modelo {path:?} não abriu. Corrija o arquivo e use Tentar de novo. Detalhe: {error}")
}

/// Of a model that has no file.
pub fn model_missing(path: &str) -> String {
    format!(
        "O arquivo {path} não existe. Copie-o para lá e use Tentar de novo, ou escolha outro \
         modelo no inspetor"
    )
}

/// What stops the editor, the game or the bake. What only a programmer could
/// cause is shown in English.
pub fn engine_error(error: &EngineError) -> String {
    match error {
        EngineError::Render(error) => render_error(error),
        EngineError::Asset(AssetError::Read { file, path, cause })
            if cause.kind() == io::ErrorKind::NotFound =>
        {
            // A model may be of more than one file.
            let of = if path == file {
                String::new()
            } else {
                format!(", usado pelo modelo {file},")
            };
            format!(
                "Um modelo da cena não abriu: o arquivo {path}{of} não existe. Copie-o para lá, ou \
                 escolha outro modelo"
            )
        }
        EngineError::Asset(error) => {
            format!("Um modelo da cena não abriu. Corrija o arquivo ou o caminho. Detalhe: {error}")
        }
        EngineError::Model { path, source } => format!(
            "A placa de vídeo não aceitou o modelo {}. Use um modelo mais simples. Detalhe: {}",
            path.display(),
            render_error(source)
        ),
        EngineError::EventLoop(error) => format!(
            "O sistema de janelas falhou. É preciso uma sessão com tela para abrir uma janela. \
             Detalhe: {error}"
        ),
        EngineError::Window(error) => format!(
            "Não foi possível criar a janela. Feche outros programas e tente de novo. Detalhe: \
             {error}"
        ),
        EngineError::NoSceneFile => text::NO_PATH.to_owned(),
        EngineError::NothingToBake { .. } => text::NOTHING_TO_BAKE.to_owned(),
        EngineError::NoEntity { id } => format!(
            "A cena não tem uma entidade com o id {id:?}, de que o jogo precisa. Acrescente uma \
             com esse id"
        ),
        EngineError::SaveLight { path, source } => format!(
            "Não foi possível gravar a luz em {} ({source}). Confira a pasta e as permissões",
            path.display()
        ),
        EngineError::NotOurLight { path } => format!(
            "O arquivo {} não é uma luz da Quilha, então não foi substituído. Mova-o para outra \
             pasta, ou salve a cena com outro nome",
            path.display()
        ),
        _ => error.to_string(),
    }
}

pub fn render_error(error: &RenderError) -> String {
    match error {
        RenderError::NoAdapter { tried } => format!(
            "Nenhuma placa de vídeo compatível foi encontrada (tentativas: {tried}). Atualize o \
             driver, ou escolha outra API com a variável WGPU_BACKEND (vulkan, dx12, metal ou gl)"
        ),
        RenderError::Device(error) => {
            format!("A placa de vídeo recusou a conexão. Atualize o driver dela. Detalhe: {error}")
        }
        RenderError::Surface(_) | RenderError::SurfaceUnsupported => format!(
            "A placa de vídeo não consegue desenhar nesta janela. Atualize o driver, ou escolha \
             outra API com a variável WGPU_BACKEND. Detalhe: {error}"
        ),
        RenderError::ViewFormatsUnsupported(_) => format!(
            "A placa de vídeo não consegue mostrar a cena dentro da janela. Use WGPU_BACKEND com \
             vulkan, dx12 ou metal, ou atualize o driver. Detalhe: {error}"
        ),
        RenderError::UnknownBackend(name) => format!(
            "WGPU_BACKEND={name} não é uma API conhecida. Use vulkan, dx12, metal ou gl, ou \
             remova a variável"
        ),
        RenderError::DeviceLost(reason) => format!(
            "A placa de vídeo parou de responder, ou o driver dela foi reiniciado. Abra o \
             programa de novo e, se repetir, atualize o driver. Detalhe: {reason}"
        ),
        RenderError::OutOfMemory => "A memória da placa de vídeo acabou. Feche outros programas \
             ou diminua a janela"
            .to_owned(),
        RenderError::InvalidBake(reason) => {
            format!("Esta cena não pode ter a luz calculada como está. Detalhe: {reason}")
        }
        RenderError::Validation(reason) => format!(
            "A placa de vídeo recusou o trabalho. Abra o programa de novo e, se repetir, atualize o \
             driver ou relate com este detalhe: {reason}"
        ),
        _ => error.to_string(),
    }
}

pub(crate) fn bake_failed(error: &EngineError) -> String {
    format!("A luz não foi refeita. {}", engine_error(error))
}

/// Of a panic.
pub(crate) fn broken(detail: &str) -> String {
    format!("Algo quebrou por um defeito da Quilha. Relate com este detalhe: {detail}")
}

pub(crate) fn cannot_play(error: &io::Error) -> String {
    format!(
        "O teste não abriu ({error}). Confira se o programa quilha-editor ainda está onde foi \
         aberto e tente de novo"
    )
}

pub(crate) fn play_failed(text: &str) -> String {
    format!("O teste parou: {text}")
}

pub(crate) fn play_crashed(code: Option<i32>, text: &str) -> String {
    let code = code.map_or_else(|| "nenhum".to_owned(), |code| format!("{code:#x}"));
    let mut said = format!(
        "O teste fechou por um defeito (código {code}). A cena do editor não mudou. Relate como \
         repetir"
    );
    if !text.is_empty() {
        let _ = write!(said, ". Detalhe: {text}");
    }
    said
}

/// Of a game without rules. The frame rate comes after it.
pub(crate) fn free_camera_title(file: Option<&str>) -> String {
    let file = file.unwrap_or("cena nova");
    format!("Quilha - {file} | Botão direito + W A S D voa, Esc fecha")
}

pub(crate) fn window_title(path: Option<&Path>, unsaved: bool) -> String {
    // As in the list of files, on any system.
    let scene = path.map(|path| path.display().to_string().replace('\\', "/"));
    let scene = scene.unwrap_or_else(|| "cena nova".to_owned());
    let mark = if unsaved { " (não salva)" } else { "" };
    format!("{scene}{mark} - Editor da Quilha")
}

/// How [`recover`](crate::recover::recover) went.
pub(crate) fn recovered(kept: Option<Result<PathBuf, String>>) -> String {
    match kept {
        None => "Não havia mudanças por salvar.".to_owned(),
        Some(Ok(path)) => format!(
            "As mudanças que não estavam salvas ficaram em {}. Abra esse arquivo no editor e use \
             Salvar como para continuar.",
            std::path::absolute(&path).unwrap_or(path).display()
        ),
        Some(Err(error)) => format!("As mudanças que não estavam salvas se perderam: {error}."),
    }
}

pub(crate) fn bad_light(error: &EngineError) -> String {
    format!(
        "Não foi possível usar a luz pré-calculada, então o céu ilumina a cena. Use Refazer luz. \
         Detalhe: {error}"
    )
}

pub fn component(schema: &ComponentSchema) -> &str {
    known_component(schema.name).unwrap_or(&schema.description)
}

/// `component` is the name of the one that has the field.
pub fn field<'a>(component: &str, schema: &'a FieldSchema) -> &'a str {
    known_field(component, schema.name).unwrap_or(&schema.description)
}

/// `component` is the name of the one that is this choice.
pub fn variant<'a>(component: &str, schema: &'a VariantSchema) -> &'a str {
    known_variant(component, schema.name).unwrap_or(&schema.description)
}

fn known_component(name: &str) -> Option<&'static str> {
    Some(match name {
        "Transform" => "Onde a entidade está, em relação ao pai.",
        "Camera" => "O ponto de vista da cena. Olha para o -Z local.",
        "Sun" => "Uma luz distante, com a mesma força em toda parte.",
        "Sky" => "As cores do céu, usadas também como luz ambiente e como névoa ao longe.",
        "Fog" => {
            "Ar que brilha onde a luz passa e esconde o que está longe. Substitui a névoa do céu."
        }
        "PointLight" => {
            "Uma lâmpada que ilumina em todas as direções e enfraquece com o quadrado da \
             distância."
        }
        "SpotLight" => {
            "Uma lâmpada que ilumina em cone, na direção do -Z local, e enfraquece com o quadrado \
             da distância."
        }
        "LightVolume" => {
            "Uma caixa cujo interior é iluminado por uma grade de sondas, e não pelo céu. A caixa \
             é o cubo unitário do Transform, e a escala é o tamanho dela em metros. Só tem efeito \
             depois de Refazer luz."
        }
        "ReflectionProbe" => {
            "Uma caixa cujo interior reflete uma imagem tirada de um ponto. A caixa é o cubo \
             unitário do Transform, e a escala é o tamanho dela em metros: ajuste-a às paredes. \
             Só tem efeito depois de Refazer luz."
        }
        "Shape" => "Uma forma pronta, com um metro de largura e o centro na entidade.",
        "Material" => "A aparência da superfície de uma forma.",
        "Model" => {
            "Um modelo 3D de um arquivo, com materiais próprios. O componente Material não o \
             afeta."
        }
        "Body" => {
            "Como a física move a entidade. Os colisores dela são os seus e os de quem está \
             abaixo."
        }
        "BoxCollider" => {
            "Uma caixa sólida para a física. Com os valores padrão, cobre um Shape(Cube)."
        }
        "BallCollider" => {
            "Uma bola sólida para a física. Com os valores padrão, cobre um Shape(Sphere)."
        }
        "CylinderCollider" => {
            "Um cilindro sólido para a física, como uma lata ou uma roda. Fica em pé no Y da \
             entidade e rola deitado."
        }
        "MeshCollider" => {
            "Os triângulos do Model da mesma entidade, como um sólido. Para o que não se move."
        }
        "Walker" => {
            "Um personagem que anda sobre o que é sólido. A entidade fica nos pés dele, e uma \
             Camera filha fica na altura dos olhos."
        }
        "Animation" => "Toca um clipe do Model da mesma entidade.",
        _ => return None,
    })
}

fn known_field(component: &str, field: &str) -> Option<&'static str> {
    Some(match (component, field) {
        ("Transform", "position") => "Posição em metros, com +Y para cima.",
        ("Transform", "rotation") => {
            "Graus: X inclina, Y gira e Z rola. A ordem é rolar, inclinar e girar."
        }
        ("Transform", "scale") => "Fator de tamanho em cada eixo local.",

        ("Camera", "fov_y") => "Campo de visão vertical, em graus.",
        ("Camera", "near") => "Distância em metros a partir da qual se desenha.",
        ("Camera", "exposure") => "Claridade da imagem, em EV: cada unidade a mais dobra a luz.",
        ("Camera", "bloom") => "Parte da imagem que se espalha em volta do que brilha; 0 desliga.",

        ("Sun", "direction") => {
            "Direção em que a luz viaja. O comprimento não importa, mas não pode ser zero, nem \
             muito pequeno ou muito grande."
        }
        ("Sun", "color") => "Intensidade da luz, em RGB linear.",
        ("Sun", "shadow_distance") => "Metros a partir da câmera em que há sombra; 0 desliga.",

        ("Sky", "zenith") => "Cor bem no alto, em RGB linear.",
        ("Sky", "horizon") => "Cor no horizonte, em RGB linear.",
        ("Sky", "ground") => "Cor bem embaixo, em RGB linear.",

        ("Fog", "color") => "Cor do ar, em RGB linear.",
        ("Fog", "density") => "Parte da luz que se perde a cada metro.",
        ("Fog", "anisotropy") => {
            "Acima de 0, a luz segue mais para a frente, e a névoa fica mais clara em volta das \
             lâmpadas; em 0, ela se espalha por igual."
        }

        ("PointLight" | "SpotLight", "color") => {
            "Irradiância a um metro, em RGB linear, na mesma unidade de Sun.color."
        }
        ("PointLight" | "SpotLight", "range") => {
            "Distância em metros na qual a luz some. Transform.scale não a altera."
        }
        ("PointLight" | "SpotLight", "shadows") => {
            "Se os objetos bloqueiam esta luz. Só um número limitado de luzes pode ter sombra."
        }
        ("SpotLight", "inner_angle") => {
            "Graus a partir do eixo dentro dos quais a luz tem força total. No máximo outer_angle."
        }
        ("SpotLight", "outer_angle") => "Graus a partir do eixo fora dos quais não há luz.",

        ("LightVolume", "spacing") => "Distância máxima entre as sondas, em metros.",
        ("ReflectionProbe", "offset") => {
            "Metros do centro da caixa até o ponto de onde a imagem é tirada, ao longo dos lados \
             da caixa, que giram com ela. Serve para sair de dentro de um móvel, e precisa ficar \
             dentro da caixa."
        }

        ("Material", "color") => "Cor base, em RGB linear.",
        ("Material", "roughness") => "0 brilha como um espelho e 1 é totalmente fosco.",
        ("Material", "metallic") => "0 é plástico, madeira ou pedra; 1 é metal puro.",
        ("Material", "emissive") => {
            "Luz que a superfície emite, em RGB linear. Só ilumina o que está em volta pela luz \
             pré-calculada, dentro de um LightVolume: fora dele, acrescente uma PointLight para \
             isso."
        }
        ("Material", "grid") => {
            "Desenha uma grade de um metro, alinhada ao mundo. Serve de régua em pisos."
        }

        ("Model", "path") => {
            "Obrigatório. Um arquivo .gltf ou .glb, a partir da pasta do arquivo da cena e \
             escrito com /, como \"models/boat.glb\"."
        }

        ("BoxCollider", "size") => "Metros, antes de Transform.scale.",
        ("BoxCollider", "offset") => "Da entidade ao centro da caixa, em metros locais.",
        ("BallCollider", "radius") => "Metros, multiplicados pelo maior eixo de Transform.scale.",
        ("BallCollider", "offset") => "Da entidade ao centro da bola, em metros locais.",
        ("CylinderCollider", "radius") => {
            "Metros, multiplicados pelo maior entre o X e o Z de Transform.scale."
        }
        ("CylinderCollider", "height") => "Metros, multiplicados pelo Y de Transform.scale.",
        ("CylinderCollider", "offset") => "Da entidade ao centro do cilindro, em metros locais.",
        ("BoxCollider" | "BallCollider" | "CylinderCollider" | "MeshCollider", "friction") => {
            "Atrito: 0 é gelo, e valores maiores escorregam menos."
        }
        ("BoxCollider" | "BallCollider" | "CylinderCollider" | "MeshCollider", "bounce") => {
            "Parte da velocidade que sobra depois de bater: 0 fica no chão e 1 volta à mesma \
             altura. Entre dois que se tocam, vale o que quica mais."
        }
        ("BallCollider" | "CylinderCollider", "rolling") => {
            "O quanto freia ao rolar: com 0, nunca para."
        }
        ("BoxCollider" | "BallCollider" | "CylinderCollider", "mass") => {
            "Quilogramas. Só conta em um corpo que se move."
        }
        ("BoxCollider" | "BallCollider" | "CylinderCollider", "sensor") => {
            "Não bloqueia nada, e só informa o que está dentro dele."
        }

        ("Walker", "height") => "Metros dos pés ao topo da cabeça.",
        ("Walker", "radius") => "Metros em volta do eixo do corpo.",
        ("Walker", "speed") => "Velocidade ao andar, em metros por segundo.",
        ("Walker", "run") => "Quantas vezes mais rápido ele corre.",
        ("Walker", "jump") => "Altura do pulo, em metros; com 0, não pula.",
        ("Walker", "step") => "Altura em metros do maior degrau que ele sobe sem pular.",
        ("Walker", "slope") => "Inclinação em graus da rampa mais íngreme que ele sobe.",

        ("Animation", "clip") => "Nome do clipe no modelo; vazio toca o primeiro.",
        ("Animation", "speed") => "Vezes a velocidade do clipe; 0 o deixa parado.",
        ("Animation", "fade") => "Segundos para passar de um clipe ao seguinte.",
        ("Animation", "repeat") => "Recomeça ao chegar ao fim, em vez de ficar na última pose.",
        _ => return None,
    })
}

fn known_variant(component: &str, variant: &str) -> Option<&'static str> {
    Some(match (component, variant) {
        ("Shape", "Cube") => "Um cubo.",
        ("Shape", "Sphere") => "Uma esfera.",
        ("Shape", "Plane") => "Um quadrado horizontal voltado para +Y.",
        ("Body", "Fixed") => "Fica onde está: pisos e paredes. É o mesmo que não ter Body.",
        ("Body", "Dynamic") => "Cai, é empurrado e bate nas coisas.",
        ("Body", "Kinematic") => {
            "Movido pelo jogo, como uma porta: empurra os outros e nada o empurra."
        }
        _ => return None,
    })
}

/// The component a problem is about, and the field, to show it next to it.
pub fn field_of(problem: &Problem) -> Option<(ComponentKind, Option<&'static str>)> {
    use ComponentKind as Kind;
    Some(match problem {
        Problem::NotFinite { kind, field, .. }
        | Problem::OutOfRange { kind, field, .. }
        | Problem::LongField { kind, field, .. } => (*kind, Some(field)),
        Problem::DuplicateComponent { kind }
        | Problem::SecondOfKind { kind, .. }
        | Problem::TooMany { kind, .. }
        | Problem::MissingComponent { kind }
        | Problem::NoFields { kind }
        | Problem::NoVariants { kind }
        | Problem::WrongType { kind, .. } => (*kind, None),
        Problem::BadDirection => (Kind::Sun, Some("direction")),
        Problem::BadModelPath { .. } => (Kind::Model, Some("path")),
        Problem::SpotAngles { .. } => (Kind::SpotLight, Some("inner_angle")),
        Problem::MissingClip { .. } => (Kind::Animation, Some("clip")),
        Problem::MeshColliderWithoutModel | Problem::MovingMeshCollider { .. } => {
            (Kind::MeshCollider, None)
        }
        Problem::TwoMovers { .. } | Problem::BodyWithoutCollider | Problem::OnlySensors => {
            (Kind::Body, None)
        }
        Problem::WalkerWithBody => (Kind::Walker, None),
        Problem::ShortWalker { .. } => (Kind::Walker, Some("height")),
        Problem::TiltedWalker | Problem::CameraRoll | Problem::CameraPitch { .. } => {
            (Kind::Transform, Some("rotation"))
        }
        _ => return None,
    })
}

/// One per line.
pub fn errors(errors: &SceneErrors) -> String {
    let lines: Vec<String> = errors.0.iter().map(error).collect();
    lines.join("\n")
}

/// The problem and where it is.
pub fn error(error: &SceneError) -> String {
    let mut text = String::new();
    // Writing to a `String` does not fail.
    if let Some(file) = &error.file {
        let _ = write!(text, "{}", file.display());
    }
    if let Some(line) = error.line {
        let comma = if text.is_empty() { "" } else { ", " };
        let _ = write!(text, "{comma}linha {line}");
        if let Some(column) = error.column {
            let _ = write!(text, ", coluna {column}");
        }
    }
    if !text.is_empty() {
        text.push_str(": ");
    }
    if let Some(entity) = &error.entity {
        let _ = write!(text, "entidade \"{entity}\": ");
    }
    text + &problem(&error.problem)
}

/// The cause and how to fix it.
pub fn problem(problem: &Problem) -> String {
    match problem {
        Problem::Syntax(detail) => format!(
            "o texto não está escrito como RON. Corrija a sintaxe nesta posição. Detalhe: {detail}"
        ),
        Problem::UnsupportedVersion { found, supported } => {
            let fix = if found > supported {
                "Atualize a Quilha".to_owned()
            } else {
                format!("Escreva version: {supported}")
            };
            format!("a cena é da versão {found}, e esta Quilha lê a versão {supported}. {fix}")
        }
        Problem::UnknownComponent { name, known } => format!(
            "o componente \"{name}\" não existe. Use um destes: {}",
            known.join(", ")
        ),
        Problem::UnknownField {
            owner,
            field,
            known,
        } => format!(
            "{owner} não tem o campo \"{field}\". Use um destes: {}",
            known.join(", ")
        ),
        Problem::UnknownValue { owner, name, known } => format!(
            "\"{name}\" não é um valor de {owner}. Use um destes: {}",
            known.join(", ")
        ),
        Problem::InvalidId { id } => format!(
            "\"{id}\" não serve como id. Use letras minúsculas sem acento, números e hifens \
             simples, como \"red-lamp\""
        ),
        Problem::DuplicateId { id, first_line } => {
            let place = first_line.map_or_else(String::new, |line| format!(", na linha {line}"));
            format!("o id \"{id}\" já é usado{place}. Dê outro id a uma das entidades")
        }
        Problem::TooLong { what, length, max } => {
            let what = match *what {
                "name" => "nome",
                "parent" => "id do pai",
                other => other,
            };
            format!("o {what} tem {length} caracteres. Use no máximo {max}")
        }
        Problem::LongField {
            kind,
            field,
            length,
            max,
        } => format!("{kind}.{field} tem {length} caracteres. Use no máximo {max}"),
        Problem::InvalidName => {
            "o nome está em branco ou tem caracteres de controle. Dê um nome com texto visível"
                .to_owned()
        }
        Problem::MissingParent { parent, suggestion } => format!(
            "o pai \"{parent}\" não existe.{}",
            or_else(
                suggestion,
                "Escolha uma entidade que exista, ou deixe-a sem pai"
            )
        ),
        Problem::Cycle { chain } => format!(
            "uma entidade ficaria abaixo dela mesma: {}. Escolha outro pai para uma delas",
            chain.join(" -> ")
        ),
        Problem::DuplicateComponent { kind } => {
            format!("{kind} aparece mais de uma vez. Deixe só um")
        }
        Problem::SecondOfKind { kind, first } => {
            format!("uma cena tem no máximo um {kind}, e \"{first}\" já o tem. Remova um dos dois")
        }
        Problem::TooMany { kind, max } => {
            format!("uma cena tem no máximo {max} {kind}. Remova um deles")
        }
        Problem::NotFinite { kind, field, value } => {
            format!("{kind}.{field} é {value}. Use um número finito")
        }
        Problem::OutOfRange {
            kind,
            field,
            value,
            min,
            max,
        } => format!("{kind}.{field} é {value}. Use um valor de {min} a {max}"),
        Problem::BadDirection => "Sun.direction é zero, pequena demais ou grande demais para dar \
             uma direção. Aponte-a para onde a luz viaja, como (0, -1, 0)"
            .to_owned(),
        Problem::BadModelPath { path } => format!(
            "Model.path é {path:?}. Use um arquivo .gltf ou .glb, a partir da pasta da cena e \
             escrito com /, como \"models/boat.glb\""
        ),
        Problem::SpotAngles { inner, outer } => format!(
            "SpotLight.inner_angle é de {inner} graus, maior que outer_angle ({outer}). Deixe \
             inner_angle no máximo igual a outer_angle"
        ),
        Problem::BadModel(detail) => format!(
            "não foi possível usar o modelo. Corrija o arquivo ou escolha outro. Detalhe: {detail}"
        ),
        Problem::MissingClip { clip, path, known } if known.is_empty() => format!(
            "Animation.clip é {clip:?}, mas {path:?} não tem clipes. Deixe Animation.clip vazio, \
             ou exporte o modelo com eles"
        ),
        Problem::MissingClip { clip, path, known } => format!(
            "Animation.clip é {clip:?}, que não existe em {path:?}. Use um destes: {}",
            known.join(", ")
        ),
        Problem::OutsideProject(detail) => outside(detail),
        Problem::BadBox(detail) => bad_box(detail),
        Problem::MeshColliderWithoutModel => {
            "MeshCollider usa os triângulos do Model da mesma entidade, e não há um. Acrescente \
             um Model, ou use BoxCollider, BallCollider ou CylinderCollider"
                .to_owned()
        }
        Problem::MovingMeshCollider { body } => format!(
            "MeshCollider é para o que não se move, e \"{body}\" é um Body(Dynamic). Use \
             BoxCollider, BallCollider ou CylinderCollider, ou mude esse corpo"
        ),
        Problem::TwoMovers { mover } => format!(
            "o Body(Dynamic) está abaixo de \"{mover}\", que se move sozinho, e os dois \
             disputariam a posição. Tire-o de \"{mover}\", ou remova um dos dois"
        ),
        Problem::BodyWithoutCollider => {
            "um Body que se move precisa de um colisor, nele ou abaixo dele. Acrescente um \
             BoxCollider, um BallCollider ou um CylinderCollider antes do Body"
                .to_owned()
        }
        Problem::OnlySensors => {
            "o Body(Dynamic) só tem sensores, e cairia através de tudo. Desligue sensor em um dos \
             colisores, ou acrescente outro"
                .to_owned()
        }
        Problem::WalkerWithBody => {
            "o Walker já move a entidade. Remova o Body ou o Walker".to_owned()
        }
        Problem::TiltedWalker => {
            "um Walker fica em pé. Deixe em 0 o X e o Z de Transform.rotation".to_owned()
        }
        Problem::ShortWalker { height, radius } => format!(
            "Walker.height é {height}, menos que o dobro do raio de {radius}. Use uma altura de \
             pelo menos {}, ou um raio menor",
            2.0 * radius
        ),
        Problem::CameraRoll => {
            "uma câmera não rola. Deixe em 0 o Z de Transform.rotation".to_owned()
        }
        Problem::CameraPitch { pitch } => format!(
            "a câmera está inclinada em {pitch} graus. Deixe o X de Transform.rotation entre -90 \
             e 90"
        ),
        Problem::WrongForm { form } => {
            format!("o comando está na forma errada. Escreva {form}")
        }
        Problem::TooDeep => {
            "o texto tem parênteses ou colchetes demais, uns dentro dos outros. Remova os que \
             sobram"
                .to_owned()
        }
        Problem::UnknownEntity { id, suggestion } => format!(
            "nenhuma entidade tem o id \"{id}\".{}",
            or_else(suggestion, "Escolha uma na hierarquia")
        ),
        Problem::MissingComponent { kind } => {
            format!("não há {kind} para remover. Confira a entidade e o componente")
        }
        Problem::NothingToUndo => "não há o que desfazer. Só dá para desfazer o que mudou desde \
             que a cena foi aberta ou recarregada"
            .to_owned(),
        Problem::NothingToRedo => {
            "não há o que refazer. Refazer só vale logo depois de Desfazer".to_owned()
        }
        Problem::UnsavedChanges => {
            "há mudanças que não foram salvas. Salve ou descarte as mudanças antes de abrir"
                .to_owned()
        }
        Problem::NoPath => "a cena não tem arquivo. Use Salvar como e dê um caminho".to_owned(),
        Problem::NotRon => {
            "o arquivo não termina em .ron. Use um nome que termine assim".to_owned()
        }
        Problem::ColonInName => {
            "o nome de um arquivo não pode ter ':'. Escolha um nome sem ele".to_owned()
        }
        Problem::FileExists => {
            "já existe um arquivo com esse nome, e ele não foi alterado. Salve de novo para \
             decidir se quer substituí-lo, ou use outro nome"
                .to_owned()
        }
        Problem::ChangedOnDisk => {
            "o arquivo mudou no disco depois de aberto ou salvo, e não foi alterado. Salve de \
             novo para decidir o que fazer"
                .to_owned()
        }
        Problem::TooLarge { max } => format!(
            "o arquivo tem mais de {max} MiB, o máximo para uma cena. Confira se é mesmo uma cena"
        ),
        Problem::TooLargeToSave { max } => format!(
            "a cena passa de {max} MiB em texto, e um arquivo assim não abriria de novo. Nada foi \
             gravado. Apague o que não for preciso ou divida em mais cenas"
        ),
        Problem::CannotKeepPlace => {
            "a entidade não pode ficar no mesmo lugar abaixo desse pai: uma escala desigual acima \
             de um giro a entortaria, e Transform não faz isso. Deixe uniforme a escala dos pais, \
             ou troque de pai sem manter no lugar"
                .to_owned()
        }
        Problem::CannotKeepScale { value, min, max } => format!(
            "para ficar no mesmo lugar abaixo desse pai, desfazendo a escala dele, a entidade \
             precisaria de Transform.scale {value}, e os limites são {min} e {max}. Deixe a \
             escala dos pais mais perto de 1, ou troque de pai sem manter no lugar"
        ),
        Problem::NoFields { kind } => {
            format!("{kind} é uma escolha e não tem campos. Escolha uma das opções")
        }
        Problem::NoVariants { kind } => {
            format!("{kind} tem campos, e não opções. Mude um dos campos")
        }
        Problem::WrongType {
            kind,
            field,
            expected,
        } => {
            let expected = match *expected {
                "number" => "um número",
                "boolean" => "sim ou não",
                "vec3" => "um grupo de três números",
                "string" => "um texto",
                other => other,
            };
            format!("{kind}.{field} é {expected}. Dê um valor desse tipo")
        }
        Problem::SaveNotLast => {
            "Save não é o último comando da lista. Passe-o para o fim".to_owned()
        }
        Problem::Io { action, message } => {
            let action = match *action {
                "read" => "ler",
                "write" => "gravar",
                "serialize" => "montar o texto para",
                other => other,
            };
            format!(
                "não foi possível {action} o arquivo: {message}. Confira se o arquivo e a pasta \
                 existem e se você tem acesso a eles"
            )
        }
        // One that is newer than this table.
        #[allow(unreachable_patterns)]
        other => other.to_string(),
    }
}

/// Why a path was refused.
pub fn project_error(error: &ProjectError) -> String {
    match error {
        ProjectError::Open(cause) => format!(
            "Não foi possível abrir a pasta do projeto: {cause}. Dê o caminho de uma pasta que \
             exista"
        ),
        ProjectError::Refused { path, reason } => match known_reason(reason) {
            Some((_, reason)) => format!("{path:?} {reason}"),
            None => format!("{path:?} {reason}"),
        },
    }
}

/// How each reason of [`ProjectError`] starts, and all of it in Portuguese.
const REASONS: [(&str, &str); 19] = [
    (
        "leads out of the project folder",
        "leva para fora da pasta do projeto. Copie o arquivo para o projeto e use a cópia",
    ),
    (
        "goes through a link to a network share",
        "passa por um atalho para uma pasta da rede. Copie o arquivo para o projeto",
    ),
    (
        "goes through a link that leads nowhere",
        "passa por um atalho que não leva a lugar nenhum. Remova o atalho ou recupere o destino",
    ),
    (
        "is not relative",
        "não é relativo. Escreva o caminho a partir da pasta do projeto, como \"cenas/sala.ron\"",
    ),
    (
        "names a file or folder that starts with a dot",
        "tem um nome que começa com ponto, e nesses o editor não mexe. Use outro nome",
    ),
    ("is not a file", "não é um arquivo. Dê o nome de um arquivo"),
    (
        "does not exist",
        "não existe. Confira o nome na lista de arquivos do projeto",
    ),
    (
        "does not end in .ron",
        "não termina em .ron. Use um nome que termine assim",
    ),
    (
        "is not a model",
        "não é um modelo. Use um arquivo .gltf ou .glb",
    ),
    (
        "is a scene outside the project",
        "é uma cena fora do projeto. Salve-a dentro dele antes",
    ),
    (
        "has a file where a folder is needed",
        "tem um arquivo onde deveria haver uma pasta. Use outra pasta",
    ),
    (
        "cannot be checked",
        "não pôde ser conferido. Veja o nome e as permissões",
    ),
    ("is empty", "está vazio. Dê o nome de um arquivo"),
    (
        "has control characters",
        "tem caracteres de controle. Remova-os",
    ),
    (
        "has one of",
        "tem um destes caracteres: : < > \" | ? *. Escreva um caminho relativo sem eles",
    ),
    (
        "has an empty part",
        "tem uma parte vazia. Separe as pastas com uma só /",
    ),
    (
        "uses \"..\"",
        "usa \"..\". Escreva o caminho a partir da pasta do projeto",
    ),
    (
        "has a part that ends in a dot or a space",
        "tem uma parte que termina em ponto ou espaço. Remova-o",
    ),
    (
        "uses a device name",
        "usa um nome reservado pelo Windows, como CON ou NUL. Use outro nome",
    ),
];

/// Where a reason starts in a text that ends with it, and its translation.
fn known_reason(text: &str) -> Option<(usize, &'static str)> {
    REASONS
        .iter()
        .find_map(|&(start, reason)| Some((text.rfind(start)?, reason)))
}

fn outside(detail: &str) -> String {
    let translated = known_reason(detail).and_then(|(at, reason)| {
        // What it is about: `the model "a.gltf" refers to "b.bin", which`.
        let what = detail[..at].trim_end();
        let what = if let Some(name) = what.strip_prefix("the light file ") {
            format!("o arquivo de luz {name}")
        } else if what == "the scene file" {
            "o arquivo da cena".to_owned()
        } else if let Some(rest) = what.strip_prefix("the model ") {
            let (model, file) = rest.strip_suffix(", which")?.split_once(" refers to ")?;
            format!("o modelo {model} usa o arquivo {file}, que")
        } else {
            what.to_owned()
        };
        Some(format!("{what} {reason}"))
    });
    translated.unwrap_or_else(|| detail.to_owned())
}

/// The numbers of the message are taken from it.
fn bad_box(detail: &str) -> String {
    let detail = detail
        .strip_prefix("cannot bake the light: ")
        .unwrap_or(detail);
    let fix = if detail.contains("is taken at") {
        "a imagem da ReflectionProbe é tirada fora da caixa. Diminua o offset".to_owned()
    } else if detail.contains("probes, more than") {
        let spacing = detail
            .split_once("a spacing of ")
            .and_then(|(_, rest)| rest.split_once(" meters"));
        match spacing {
            Some((spacing, _)) => format!(
                "o LightVolume precisa de sondas demais. Diminua a caixa ou use spacing de \
                 {spacing} metros"
            ),
            None => "o LightVolume precisa de sondas demais. Diminua a caixa".to_owned(),
        }
    } else if detail.contains("Give each of its sides") {
        "a caixa está achatada ou não tem um tamanho válido. Dê mais de 0 metros a cada lado"
            .to_owned()
    } else {
        return format!("a luz desta caixa não pode ser calculada. Detalhe: {detail}");
    };
    format!("a luz desta caixa não pode ser calculada: {fix}")
}

fn or_else(suggestion: &Option<String>, otherwise: &str) -> String {
    match suggestion {
        Some(found) => format!(" Você quis dizer \"{found}\"?"),
        None => format!(" {otherwise}"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use quilha_engine::Project;
    use quilha_engine::scene::{Document, check_boxes, schemas};

    use super::*;

    #[test]
    fn everything_in_the_schema_is_translated() {
        let mut checked = 0;
        let mut check = |what: String, english: &str, shown: &str| {
            assert_ne!(shown, english, "{what} is not translated");
            assert!(shown.ends_with('.'), "{what}: {shown}");
            checked += 1;
        };
        for schema in schemas() {
            let name = schema.name;
            check(name.to_owned(), &schema.description, component(&schema));
            for f in &schema.fields {
                check(format!("{name}.{}", f.name), &f.description, field(name, f));
            }
            for v in &schema.variants {
                check(
                    format!("{name}({})", v.name),
                    &v.description,
                    variant(name, v),
                );
            }
        }
        assert!(checked > 90, "{checked}");
    }

    #[test]
    fn what_is_new_is_shown_in_english() {
        let mut schema = schemas().remove(0);
        schema.fields[0].name = "brand_new";
        assert_eq!(
            field(schema.name, &schema.fields[0]),
            schema.fields[0].description
        );
        schema.name = "BrandNew";
        assert_eq!(component(&schema), schema.description);
        assert_eq!(field("BrandNew", &schema.fields[1]), {
            &schema.fields[1].description
        });
        let new = VariantSchema {
            name: "New",
            description: "Something new.".to_owned(),
        };
        assert_eq!(variant("Shape", &new), "Something new.");
        let error = ProjectError::Refused {
            path: "a.ron".to_owned(),
            reason: "is something new. Do something".to_owned(),
        };
        assert!(project_error(&error).contains("something new"));
        let new = Problem::OutsideProject("something new".to_owned());
        assert_eq!(problem(&new), "something new");
    }

    /// One of each.
    fn problems() -> Vec<Problem> {
        let kind = ComponentKind::Walker;
        let text = || "lamp".to_owned();
        let some = || Some("lamp".to_owned());
        let known: &[&str] = &["a", "b"];
        vec![
            Problem::Syntax("Expected comma".to_owned()),
            Problem::UnsupportedVersion {
                found: 2,
                supported: 1,
            },
            Problem::UnknownComponent {
                name: text(),
                known,
            },
            Problem::UnknownField {
                owner: text(),
                field: text(),
                known,
            },
            Problem::UnknownValue {
                owner: text(),
                name: text(),
                known,
            },
            Problem::InvalidId { id: text() },
            Problem::DuplicateId {
                id: text(),
                first_line: Some(3),
            },
            Problem::TooLong {
                what: "name",
                length: 201,
                max: 200,
            },
            Problem::LongField {
                kind,
                field: "path",
                length: 1025,
                max: 1024,
            },
            Problem::InvalidName,
            Problem::MissingParent {
                parent: text(),
                suggestion: some(),
            },
            Problem::Cycle {
                chain: vec![text(), text()],
            },
            Problem::DuplicateComponent { kind },
            Problem::SecondOfKind {
                kind,
                first: text(),
            },
            Problem::TooMany { kind, max: 8 },
            Problem::NotFinite {
                kind,
                field: "height",
                value: f32::NAN,
            },
            Problem::OutOfRange {
                kind,
                field: "height",
                value: 99.0,
                min: 0.2,
                max: 10.0,
            },
            Problem::BadDirection,
            Problem::BadModelPath { path: text() },
            Problem::SpotAngles {
                inner: 30.0,
                outer: 20.0,
            },
            Problem::BadModel("boat.glb: not a valid glTF".to_owned()),
            Problem::MissingClip {
                clip: text(),
                path: text(),
                known: vec![text()],
            },
            Problem::OutsideProject("the scene file leads out of the project folder".to_owned()),
            Problem::BadBox("cannot bake the light: something".to_owned()),
            Problem::MeshColliderWithoutModel,
            Problem::MovingMeshCollider { body: text() },
            Problem::TwoMovers { mover: text() },
            Problem::BodyWithoutCollider,
            Problem::OnlySensors,
            Problem::WalkerWithBody,
            Problem::TiltedWalker,
            Problem::ShortWalker {
                height: 0.3,
                radius: 0.2,
            },
            Problem::CameraRoll,
            Problem::CameraPitch { pitch: 91.0 },
            Problem::WrongForm { form: "Undo" },
            Problem::TooDeep,
            Problem::UnknownEntity {
                id: text(),
                suggestion: None,
            },
            Problem::MissingComponent { kind },
            Problem::NothingToUndo,
            Problem::NothingToRedo,
            Problem::UnsavedChanges,
            Problem::NoPath,
            Problem::NotRon,
            Problem::ColonInName,
            Problem::FileExists,
            Problem::ChangedOnDisk,
            Problem::TooLarge { max: 16 },
            Problem::TooLargeToSave { max: 16 },
            Problem::CannotKeepPlace,
            Problem::CannotKeepScale {
                value: 5e-5,
                min: 1e-4,
                max: 1e5,
            },
            Problem::NoFields { kind },
            Problem::NoVariants { kind },
            Problem::WrongType {
                kind,
                field: text(),
                expected: "number",
            },
            Problem::SaveNotLast,
            Problem::Io {
                action: "read",
                message: "denied".to_owned(),
            },
        ]
    }

    #[test]
    fn every_problem_is_translated() {
        // The names in the source, so that a new one is not forgotten here.
        let source = include_str!("../../quilha-engine/src/scene/error.rs");
        let (_, list) = source.split_once("pub enum Problem {").unwrap();
        let (list, _) = list.split_once("\n}").unwrap();
        let name = |text: &str| -> String {
            text.chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect()
        };
        let declared: BTreeSet<String> = list
            .lines()
            .filter_map(|line| line.strip_prefix("    "))
            .filter(|line| line.starts_with(|c: char| c.is_ascii_uppercase()))
            .map(name)
            .collect();
        let tested: BTreeSet<String> = problems().iter().map(|p| name(&format!("{p:?}"))).collect();
        assert_eq!(declared, tested);

        for problem in problems() {
            let shown = super::problem(&problem);
            assert_ne!(shown, problem.to_string());
            for english in [" the ", " is ", " with ", " an ", " and ", "Use a "] {
                assert!(!shown.contains(english), "{shown}");
            }
        }
    }

    #[test]
    fn a_problem_is_shown_with_its_place() {
        let error = SceneError {
            file: Some(PathBuf::from("a.ron")),
            line: Some(3),
            column: Some(7),
            entity: Some("lamp".to_owned()),
            problem: Problem::CameraRoll,
        };
        let shown = super::error(&error);
        assert!(
            shown.starts_with("a.ron, linha 3, coluna 7: entidade \"lamp\": uma câmera"),
            "{shown}"
        );
        assert_eq!(
            field_of(&error.problem),
            Some((ComponentKind::Transform, Some("rotation")))
        );
        let bare = SceneErrors(vec![Problem::NoPath.into(), Problem::NotRon.into()]);
        assert_eq!(errors(&bare).lines().count(), 2);
    }

    /// With the texts of the engine as they are, which these tables depend on.
    #[test]
    fn refused_paths_are_translated() {
        let folder = std::env::temp_dir().join(format!("quilha-pt-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("folder.ron")).unwrap();
        std::fs::write(folder.join("file"), "").unwrap();
        let project = Project::open(&folder).unwrap();
        let mut errors: Vec<ProjectError> = [
            "",
            "a\nb.ron",
            "/a.ron",
            "a:b.ron",
            "a//b.ron",
            "../a.ron",
            ".git/a.ron",
            "a./b.ron",
            "con.ron",
            "folder.ron",
            "file/a.ron",
            "a.txt",
        ]
        .into_iter()
        .map(|path| project.writable(path, "ron").unwrap_err())
        .collect();
        errors.push(project.existing("none.ron").unwrap_err());
        errors.push(project.model_path(&folder, "file").unwrap_err());
        std::fs::write(folder.join("a.glb"), "").unwrap();
        let outside = std::env::temp_dir().join("a.ron");
        errors.push(project.model_path(&outside, "a.glb").unwrap_err());

        let text = r#"(version: 1, entities: [
            (id: "far", components: [Model(path: "../a.glb")]),
        ])"#;
        let far = Document::from_text(text, &folder.join("a.ron")).unwrap();
        let far = project.check_references(&far).unwrap_err();
        std::fs::remove_dir_all(&folder).unwrap();

        for error in errors {
            let ProjectError::Refused { reason, .. } = &error else {
                panic!("{error}");
            };
            assert!(known_reason(reason).is_some(), "{reason}");
            assert!(!project_error(&error).contains(reason.as_str()));
        }
        let far = super::errors(&far);
        assert!(
            far.contains("Model.path \"../a.glb\" leva para fora"),
            "{far}"
        );
        let refers = "the model \"a.gltf\" refers to \"b.bin\", which leads out of the project \
                      folder. Copy the file into the project and refer to the copy";
        assert!(
            outside_text(refers)
                .starts_with("o modelo \"a.gltf\" usa o arquivo \"b.bin\", que leva")
        );
    }

    fn outside_text(detail: &str) -> String {
        super::outside(detail)
    }

    #[test]
    fn boxes_that_cannot_be_baked_are_explained() {
        let shown = |components: &str| {
            let text = format!("(version: 1, entities: [(id: \"a\", components: [{components}])])");
            let document = Document::from_ron(&text, Path::new("a.ron")).unwrap();
            errors(&check_boxes(&document).unwrap_err())
        };
        for (components, expected) in [
            (
                "ReflectionProbe(offset: (9.0, 0.0, 0.0))",
                "Diminua o offset",
            ),
            (
                "Transform(scale: (30.0, 30.0, 30.0)), LightVolume(spacing: 0.25)",
                "ou use spacing de ",
            ),
        ] {
            let shown = shown(components);
            assert!(shown.contains(expected), "{shown}");
            assert!(!shown.contains("Detalhe"), "{shown}");
        }
    }
}
