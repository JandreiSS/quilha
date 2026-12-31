//! Everything the editor says, in every language.
//!
//! A fixed text is a [`Text`], and one with values in it is a function with
//! [`say!`]. Both take the languages side by side, so one that lacks a language
//! does not compile. What is told now and read later, when the language may be
//! another, is a [`Message`].
//!
//! The file of the scene, the commands and the MCP server only know the
//! technical names, which the tips of the interface show too.

mod problem;
mod schema;

use std::fmt::Write;
use std::io;
use std::path::{Path, PathBuf};

use quilha_engine::AssetKind;
use quilha_engine::render::Resolution;
use quilha_engine::scene::{LightStatus, RecipeKind, Texture};
use serde::{Deserialize, Serialize};

use crate::gizmo::{Axes, Handle, Snap};
use crate::packs::Pack;
use crate::state::{Colliders, Question, Template};
use crate::ui::{Act, Icon};

pub use problem::{engine_error, error, errors, field_of, problem, project_error, render_error};
pub use schema::{
    about_component, about_field, about_variant, component, field, finds_component, finds_field,
    group, unit, variant,
};

/// A formatted text: `say!(language, "in English {x}", "em português {x}")`.
macro_rules! say {
    ($language:expr, $english:literal, $portuguese:literal $(,)?) => {
        match $language {
            $crate::texts::Language::English => format!($english),
            $crate::texts::Language::Portuguese => format!($portuguese),
        }
    };
}
pub(crate) use say;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
pub enum Language {
    #[serde(rename = "en")]
    #[value(name = "en")]
    English,
    #[serde(rename = "pt")]
    #[value(name = "pt")]
    Portuguese,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::Portuguese];

    /// As in the options of the program and in the names of controls.
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Portuguese => "pt",
        }
    }

    /// In itself, for who can read no other.
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Portuguese => "Português",
        }
    }

    /// The one of the system.
    pub fn system() -> Self {
        Self::of_locale(&sys_locale::get_locale().unwrap_or_default())
    }

    /// Of a name such as `pt-BR` or `pt_PT.UTF-8`.
    fn of_locale(name: &str) -> Self {
        let first = name.split(['-', '_', '.']).next().unwrap_or_default();
        if first.eq_ignore_ascii_case("pt") {
            Self::Portuguese
        } else {
            Self::English
        }
    }
}

/// A text that never changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    english: &'static str,
    portuguese: &'static str,
}

const fn text(english: &'static str, portuguese: &'static str) -> Text {
    Text {
        english,
        portuguese,
    }
}

impl Text {
    pub const fn get(self, language: Language) -> &'static str {
        match language {
            Language::English => self.english,
            Language::Portuguese => self.portuguese,
        }
    }
}

/// A text with values, kept in every language to follow the one of the interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    english: String,
    portuguese: String,
}

impl Message {
    pub fn new(english: String, portuguese: String) -> Self {
        Self {
            english,
            portuguese,
        }
    }

    pub fn of(text: impl Fn(Language) -> String) -> Self {
        Self {
            english: text(Language::English),
            portuguese: text(Language::Portuguese),
        }
    }

    pub fn get(&self, language: Language) -> &str {
        match language {
            Language::English => &self.english,
            Language::Portuguese => &self.portuguese,
        }
    }
}

impl From<Text> for Message {
    fn from(text: Text) -> Self {
        Self::of(|language| text.get(language).to_owned())
    }
}

/// Lowercase and without accents, to search: many people type without them.
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|letter| match letter {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

/// Why the traced light cannot be chosen. `reason` comes from the engine, in
/// English.
pub fn no_ray_light(language: Language, reason: &str) -> String {
    say!(
        language,
        "This computer cannot trace rays ({reason}), so the baked light is used",
        "Este computador não traça raios ({reason}), então vale a luz pré-calculada",
    )
}

pub fn no_dlss(language: Language, reason: &str) -> String {
    say!(
        language,
        "This computer has no DLSS ({reason}), so Quilha enlarges the picture",
        "Este computador não tem DLSS ({reason}), então a Quilha amplia a imagem",
    )
}

/// Labels of buttons and panels.
pub mod label {
    use super::{Text, text};

    pub const OPEN: Text = text("Open", "Abrir");
    pub const NEW: Text = text("New", "Nova");
    pub const SAVE: Text = text("Save", "Salvar");
    pub const SAVE_AS: Text = text("Save as", "Salvar como");
    pub const UNDO: Text = text("Undo", "Desfazer");
    pub const REDO: Text = text("Redo", "Refazer");
    pub const SNAP: Text = text("Snap", "Encaixe");
    pub const COLLIDERS: Text = text("Colliders", "Colisores");
    pub const PLAY: Text = text("Play", "Testar");
    pub const STOP: Text = text("Stop", "Parar");
    pub const BAKE: Text = text("Bake light", "Refazer luz");
    pub const SAVE_AND_BAKE: Text = text("Save and bake light", "Salvar e refazer luz");
    pub const BAKING: Text = text("Baking the light...", "Refazendo a luz...");

    pub const HIERARCHY: Text = text("Hierarchy", "Hierarquia");
    pub const INSPECTOR: Text = text("Inspector", "Inspetor");
    pub const ASSETS: Text = text("Files", "Arquivos");
    pub const NOTICES: Text = text("Messages", "Avisos");
    pub const LIBRARY: Text = text("Animations", "Animações");
    pub const PACKS: Text = text("Free packs", "Pacotes livres");
    pub const PACK_FETCH: Text = text("Download", "Baixar");
    pub const PACK_FETCHING: Text = text("Downloading", "Baixando");
    pub const PACK_READY: Text = text("In project", "No projeto");
    pub const CLIPS_IN_PROJECT: Text = text("In the project", "No projeto");
    pub const IMPORT: Text = text("Import", "Importar");
    pub const IMPORT_PATH: Text = text("Path of an FBX or GLB", "Caminho de um FBX ou GLB");

    pub const CREATE: Text = text("Create", "Criar");
    pub const DUPLICATE: Text = text("Duplicate", "Duplicar");
    pub const DELETE: Text = text("Delete", "Apagar");
    pub const RENAME: Text = text("Rename", "Renomear");
    pub const FRAME: Text = text("Frame", "Enquadrar");
    pub const NAME: Text = text("Name", "Nome");
    pub const ID: Text = text("Id", "Id");
    pub const PARENT: Text = text("Parent", "Pai");
    pub const NO_PARENT: Text = text("None", "Nenhum");
    pub const KEEP_PLACE: Text = text("Keep in place", "Manter no lugar");
    pub const ADD_COMPONENT: Text = text("Add component", "Acrescentar componente");
    pub const MATERIALS: Text = text("Materials", "Materiais");
    pub const NEW_MATERIAL: Text = text("New material", "Novo material");
    pub const CHOOSE_MATERIAL: Text = text("Choose the material", "Escolha o material");
    pub const OPEN_MATERIAL: Text = text("Edit material", "Editar material");
    pub const NO_MATERIAL: Text = text("(none)", "(nenhum)");
    pub const OF_THE_MODEL: Text = text("(of the model)", "(do modelo)");
    pub const TO_SELECTION: Text = text("Use on selection", "Aplicar na seleção");
    pub const TEXTURE: Text = text("Texture", "Textura");
    pub const SURFACE: Text = text("Surface", "Superfície");
    pub const ANOTHER_SEED: Text = text("Another seed", "Outra semente");
    pub const NO_IMAGE: Text = text("(none)", "(nenhuma)");
    pub const SPHERE: Text = text("Sphere", "Esfera");
    pub const CUBE: Text = text("Cube", "Cubo");
    pub const PLANE: Text = text("Plane", "Plano");
    pub const PLACE: Text = text("Place in scene", "Colocar na cena");
    pub const PATH: Text = text("Path", "Caminho");
    pub const TRY_AGAIN: Text = text("Try again", "Tentar de novo");
    pub const CLIPS_OF_MODEL: Text = text("(those of the model)", "(os do modelo)");
    pub const NO_CLIP: Text = text("(none)", "(nenhum)");
    pub const FIRST_CLIP: Text = text("(the first one)", "(o primeiro)");
    pub const NO_SELECTION: Text = text("Nothing selected", "Nada selecionado");
    pub const UNSAVED: Text = text("not saved", "não salva");
    pub const NO_FILE: Text = text("scene without a file", "cena sem arquivo");

    pub const CANCEL: Text = text("Cancel", "Cancelar");
    pub const CLOSE: Text = text("Close", "Fechar");
    pub const DISCARD: Text = text("Discard changes", "Descartar mudanças");
    pub const REPLACE: Text = text("Replace", "Substituir");
    pub const SAVE_ANYWAY: Text = text("Save anyway", "Salvar assim mesmo");
    pub const RELOAD_AND_LOSE: Text = text("Reload (loses mine)", "Recarregar (perde as minhas)");
    pub const KEEP_MINE: Text = text("Keep mine", "Manter as minhas");

    pub const SHORTCUTS: Text = text("Shortcuts", "Atalhos");
    pub const GRID: Text = text("Grid", "Grade");
    pub const SELECT: Text = text("Select", "Selecionar");
    pub const SEARCH: Text = text("Search", "Buscar");
    pub const SEARCH_FIELD: Text = text("Search properties", "Buscar propriedades");
    pub const SEARCH_COMPONENT: Text = text("Search components", "Buscar componentes");
    pub const NEW_SCENE: Text = text("New scene", "Nova cena");
    pub const OPEN_SCENE: Text = text("Open scene", "Abrir cena");
    pub const CREATE_ENTITY: Text = text("Create entity", "Criar entidade");
    pub const CREATE_BELOW: Text = text("Create below this one", "Criar abaixo desta");
    pub const TO_ROOT: Text = text("Move to the root", "Mover para a raiz");
    pub const OPEN_ALL: Text = text("Expand all", "Expandir tudo");
    pub const CLOSE_ALL: Text = text("Collapse all", "Recolher tudo");
    pub const KIND: Text = text("Type", "Tipo");
    pub const START_FROM: Text = text("Start from", "Começar de");
    pub const IN_THE_VIEW: Text = text("In the view", "Na vista");
    pub const CHOOSE: Text = text("Choose", "Escolher");
    pub const CHOOSE_MODEL: Text = text("Choose the model", "Escolha o modelo");
    pub const CHOOSE_IMAGE: Text = text("Choose the image", "Escolha a imagem");
    pub const SPRITE: Text = text("Sprite", "Sprite");
    pub const IMAGES: Text = text("Images", "Imagens");
    pub const SPRITES: Text = text("Sprites", "Sprites");
    pub const NEW_FLAT: Text = text("New 2D scene", "Nova cena 2D");
    pub const NEW_FLAT_ITEM: Text = text("New 2D scene...", "Nova cena 2D...");
    pub const BACK: Text = text("Back", "Voltar");
    pub const STRENGTH: Text = text("Strength", "Intensidade");
    pub const ALL: Text = text("All", "Tudo");
    pub const SCENES: Text = text("Scenes", "Cenas");
    pub const MODELS: Text = text("Models", "Modelos");
    pub const CLEAR: Text = text("Clear", "Limpar");
    pub const EMPTY_SCENE: Text = text("The scene is empty", "A cena está vazia");
    pub const UNSAVED_TITLE: Text = text("Unsaved changes", "Mudanças não salvas");
    pub const REPLACE_TITLE: Text = text("Replace the file?", "Substituir o arquivo?");
    pub const COMMENTS_TITLE: Text = text("Comments in the file", "Comentários no arquivo");

    pub const LOOK_FOR_UPDATE: Text = text("Look for updates", "Procurar atualizações");
    pub const UPDATE_LOOKING: Text = text("Looking for updates", "Procurando atualizações");
    pub const UPDATE_CURRENT: Text =
        text("This is the latest version", "Esta é a versão mais recente");
    pub const UPDATE_FOUND: Text = text(
        "There is a new version of Quilha",
        "Há uma versão nova da Quilha",
    );
    pub const UPDATE_FETCHING: Text = text("Updating Quilha", "Atualizando a Quilha");
    pub const UPDATE_FAILED: Text = text("It was not updated", "Não foi possível atualizar");
    pub const UPDATE_NOW: Text = text("Update now", "Atualizar agora");
    pub const UPDATE_LATER: Text = text("Later", "Depois");
    pub const UPDATE_SKIP: Text = text("Skip this version", "Pular esta versão");

    // The menus.
    pub const FILE: Text = text("File", "Arquivo");
    pub const EDIT: Text = text("Edit", "Editar");
    pub const VIEW: Text = text("View", "Exibir");
    pub const HELP: Text = text("Help", "Ajuda");
    pub const NEW_ITEM: Text = text("New scene...", "Nova cena...");
    pub const OPEN_ITEM: Text = text("Open scene...", "Abrir cena...");
    pub const SAVE_AS_ITEM: Text = text("Save as...", "Salvar como...");
    pub const RECENT: Text = text("Recent scenes", "Cenas recentes");
    pub const MODEL: Text = text("Model", "Modelo");
    pub const CREATE_MORE: Text = text("More options...", "Mais opções...");
    pub const FREE: Text = text("no snapping", "sem encaixe");
    pub const MORE: Text = text("More options", "Mais opções");
    pub const RESET: Text = text("Restore the defaults", "Restaurar o padrão");
    pub const AS_TILES: Text = text("As tiles", "Em grade");
    pub const AS_LINES: Text = text("As a list", "Em lista");

    // The first screen, and the scene as a whole.
    pub const EMPTY_START: Text = text("Empty scene", "Cena vazia");
    pub const PROJECT_SCENES: Text = text("Scenes of the project", "Cenas do projeto");
    pub const TIPS: Text = text("To start with", "Para começar");
    pub const SCENE: Text = text("Scene", "Cena");
    pub const ENTITIES: Text = text("Entities", "Entidades");
    pub const SHAPES: Text = text("Shapes", "Formas");
    pub const LIGHTS: Text = text("Lights", "Luzes");
    pub const BODIES: Text = text("Physics bodies", "Corpos físicos");
    pub const AMBIENCE: Text = text("Ambience and character", "Ambiente e personagem");
    pub const ABSENT: Text = text("default", "padrão");
    pub const NOT_THERE: Text = text("none", "não há");
    pub const NOT_FOR_THIS: Text = text("Not possible here", "Não é possível aqui");
    pub const INTERFACE_SIZE: Text = text("Size of the interface", "Tamanho da interface");
    pub const RAY_LIGHT: Text = text("Ray-traced light", "Luz por raios");
    pub const RESOLUTION: Text = text("Resolution", "Resolução");
    pub const DLSS: Text = text("NVIDIA DLSS", "NVIDIA DLSS");
    pub const LIGHT_AND_NOTICES: Text = text("Light and messages", "Luz e avisos");
    pub const OBJECT: Text = text("Object", "Objeto");
    pub const WORLD: Text = text("World", "Mundo");

    pub const FIXED: Text = text("Fixed", "Fixo");
    pub const DYNAMIC: Text = text("Dynamic", "Dinâmico");
    pub const KINEMATIC: Text = text("Kinematic", "Cinemático");
    pub const SENSOR: Text = text("Sensor", "Sensor");
    pub const WALKER: Text = text("Character", "Personagem");

    // What the handles and the keys do.
    pub const MOVE: Text = text("Move", "Mover");
    pub const MOVES: [Text; 3] = [
        text("Move X", "Mover X"),
        text("Move Y", "Mover Y"),
        text("Move Z", "Mover Z"),
    ];
    /// By the axis that stays.
    pub const PLANES: [Text; 3] = [
        text("Move Y and Z", "Mover Y e Z"),
        text("Move X and Z", "Mover X e Z"),
        text("Move X and Y", "Mover X e Y"),
    ];
    pub const SIZES: [Text; 3] = [
        text("Width", "Largura"),
        text("Height", "Altura"),
        text("Depth", "Profundidade"),
    ];
    pub const TURNS: [Text; 3] = [
        text("Turn X", "Girar X"),
        text("Turn Y", "Girar Y"),
        text("Turn Z", "Girar Z"),
    ];
    pub const WHOLE: Text = text("Whole size", "Tamanho todo");
}

/// What the editor tells about itself.
pub mod note {
    use super::{Text, text};

    pub const CONFLICT: Text = text(
        "The file changed on disk, and you have changes that were not saved",
        "O arquivo mudou no disco, e você tem mudanças que não foram salvas",
    );
    pub const CONFLICT_REDO: Text = text(
        "The file changed on disk. Reloading drops what you can still redo",
        "O arquivo mudou no disco. Recarregar apaga o que você ainda pode refazer",
    );
    pub const RAY_LIGHT_HELP: Text = text(
        "Traces the light that bounces in every frame, so that it follows what changes",
        "Traça a cada quadro a luz que rebate, que assim acompanha o que muda",
    );
    pub const RESOLUTION_HELP: Text = text(
        "Part of each side of the picture that is drawn in every frame. The rest comes from the \
         frames before: faster, and less sharp in what moves",
        "Parte de cada lado da imagem que é desenhada a cada quadro. O resto vem dos quadros \
         anteriores: mais rápido, e menos nítido no que se move",
    );
    pub const DLSS_HELP: Text = text(
        "NVIDIA DLSS finds the pixels that are not drawn and smooths the edges, instead of Quilha",
        "O NVIDIA DLSS acha os pixels que não são desenhados e suaviza as bordas, no lugar da \
         Quilha",
    );
    pub const SCALE_HELP: Text = text(
        "Ctrl+= makes it larger, Ctrl+- smaller and Ctrl+0 goes back to 100%. Sizes for which \
         the window is too small are off",
        "Ctrl+= aumenta, Ctrl+- diminui e Ctrl+0 volta a 100%. Os tamanhos para os quais a \
         janela é pequena demais ficam desligados",
    );
    pub const MISSING: Text = text(
        "The file of the scene is not on the disk anymore. Save to write it again",
        "O arquivo da cena não está mais no disco. Salve para gravá-lo de novo",
    );
    pub const RELOADED: Text = text(
        "The scene was reloaded from the disk",
        "A cena foi recarregada do disco",
    );
    pub const NOTHING_TO_RELOAD: Text = text(
        "This scene is not in a file yet, so there is nothing to reload",
        "Esta cena ainda não está em um arquivo, então não há o que recarregar",
    );
    pub const NOTHING_TO_SAVE: Text = text("The scene is already saved", "A cena já está salva");
    pub const NO_PATH: Text = text(
        "This scene has no file yet. Use Save as and give a path, such as scenes/room.ron",
        "Esta cena ainda não tem arquivo. Use Salvar como e dê um caminho, como cenas/sala.ron",
    );
    pub const MODEL_NEEDS_FILE: Text = text(
        "This scene has no file yet, and the path of a model starts at the folder of the scene. \
         Use Save as first, or start with New, which asks for the path",
        "Esta cena ainda não tem arquivo, e o caminho de um modelo parte da pasta da cena. Use \
         Salvar como antes, ou comece com Nova, que já pede o caminho",
    );
    pub const IMAGE_NEEDS_FILE: Text = text(
        "This scene has no file yet, and the path of an image starts at the folder of the scene. \
         Use Save as first, or start with New, which asks for the path",
        "Esta cena ainda não tem arquivo, e o caminho de uma imagem parte da pasta da cena. Use \
         Salvar como antes, ou comece com Nova, que já pede o caminho",
    );
    pub const MATERIAL_NEEDS_FILE: Text = text(
        "This scene has no file yet, and the path of a material starts at the folder of the \
         scene. Use Save as first, or start with New, which asks for the path",
        "Esta cena ainda não tem arquivo, e o caminho de um material parte da pasta da cena. Use \
         Salvar como antes, ou comece com Nova, que já pede o caminho",
    );
    pub const NO_MATERIALS: Text = text(
        "There are no materials in the project. Use New material, in the list of files",
        "Não há materiais no projeto. Use Novo material, na lista de arquivos",
    );
    pub const NEW_MATERIAL_HELP: Text = text(
        "Makes a material from a recipe, from images or from a plain color",
        "Cria um material a partir de uma receita, de imagens ou de uma cor lisa",
    );
    pub const MATERIAL_HELP: Text = text(
        "Opens the material to edit it. To use it, drag it to an object in the view",
        "Abre o material para editar. Para usar, arraste-o até um objeto na vista",
    );
    pub const MATERIAL_PATH_HELP: Text = text(
        "From the folder of the project, with /. It ends in .material.ron, which may be left out",
        "A partir da pasta do projeto, com /. Termina em .material.ron, que pode ser omitido",
    );
    pub const SAVED_AT_ONCE: Text = text(
        "Each change is saved in the file of the material, and shows in every scene that uses it",
        "Cada mudança é salva no arquivo do material e aparece em toda cena que o usa",
    );
    pub const NORMAL_HELP: Text = text(
        "Quilha takes normal maps with green pointing up (OpenGL). If the bumps look upside down, \
         the image is of the other kind (DirectX): turn on Flip bumps",
        "A Quilha usa mapas de normais com o verde para cima (OpenGL). Se o relevo parecer \
         invertido, a imagem é do outro tipo (DirectX): ligue Inverter relevo",
    );
    pub const MATERIAL_UNUSED: Text = text(
        "The Material component of this entity is not used while there is a Surface",
        "O componente Material desta entidade fica sem uso enquanto houver Superfície",
    );
    pub const PARTS_OF_MODELS: Text = text("Only models have parts", "Só modelos têm partes");
    pub const SELECT_TO_APPLY: Text = text(
        "Select a shape or a model first",
        "Selecione uma forma ou um modelo antes",
    );
    pub const SWAP_HELP: Text = text(
        "Puts another material wherever this one is in the scene",
        "Põe outro material em todo lugar da cena onde este está",
    );
    pub const NOT_A_COMMAND: Text = text(
        "To open and save, use the Open and Save buttons, which protect what was not saved",
        "Para abrir e salvar, use os botões Abrir e Salvar, que protegem o que não foi salvo",
    );
    pub const UPDATE_HOW: Text = text(
        "The editor closes and opens again in the new version. Your projects stay as they are.",
        "O editor fecha e abre de novo na versão nova. Seus projetos ficam como estão.",
    );
    pub const UPDATE_FETCHING: Text = text(
        "Downloading and checking the new version. The editor opens again by itself.",
        "Baixando e conferindo a versão nova. O editor abre de novo sozinho.",
    );
    pub const UPDATE_NO_NETWORK: Text = text(
        "The new version could not be downloaded. Check the internet connection and try again.",
        "Não deu para baixar a versão nova. Confira a conexão com a internet e tente de novo.",
    );
    pub const UPDATE_NO_CURL: Text = text(
        "The program curl, which downloads the updates, was not found. Install it, or download \
         the new version from github.com/JandreiSS/quilha/releases",
        "O programa curl, que baixa as atualizações, não foi encontrado. Instale-o, ou baixe a \
         versão nova em github.com/JandreiSS/quilha/releases",
    );
    pub const UPDATE_NOT_OURS: Text = text(
        "What was downloaded does not have the signature of Quilha, so it was not installed. Try \
         again later.",
        "O que foi baixado não tem a assinatura da Quilha, então não foi instalado. Tente de \
         novo mais tarde.",
    );
    pub const UPDATE_STRANGE: Text = text(
        "What tells the latest version could not be understood. Download it from \
         github.com/JandreiSS/quilha/releases",
        "Não deu para entender qual é a última versão. Baixe-a em \
         github.com/JandreiSS/quilha/releases",
    );
    pub const UPDATE_COMPILED: Text = text(
        "This copy was compiled from the source code. Update it with git pull and compile it \
         again, or use the installer from github.com/JandreiSS/quilha/releases",
        "Esta cópia foi compilada do código-fonte. Atualize com git pull e compile de novo, ou \
         use o instalador de github.com/JandreiSS/quilha/releases",
    );
    pub const BAKED: Text = text("The light was baked", "A luz foi refeita");
    pub const ALREADY_BAKING: Text = text(
        "The light is already being baked. Wait for it to end",
        "A luz já está sendo refeita. Espere terminar",
    );
    pub const NOTHING_TO_BAKE: Text = text(
        "This scene does not use baked light. Add a Light volume to an entity, with the Scale of \
         its Transform as large as the room",
        "Esta cena não usa luz pré-calculada. Acrescente um Volume de luz a uma entidade, com a \
         Escala da Transformação do tamanho da sala",
    );
    pub const NOTHING_TO_BAKE_FLAT: Text = text(
        "A 2D scene has no light to bake: sprites show the colors of their images",
        "Uma cena 2D não tem luz para calcular: os sprites mostram as cores das imagens",
    );
    pub const NO_WALKER: Text = text(
        "This scene has no Character, so it is played with a free camera and without physics. \
         Fly with the right button and W A S D, and leave with Esc. Add a Character to walk in it",
        "Esta cena não tem um Personagem, então o teste abre com a câmera livre e sem física. Voe \
         com o botão direito e W A S D, e saia com Esc. Acrescente um Personagem para andar por \
         ela",
    );

    pub const PLAYING: Text = text("The game is running", "Jogo em andamento");
    pub const PLAYING_MORE: Text = text(
        "The scene stands still here until it ends",
        "A cena fica parada aqui até o teste terminar",
    );
    pub const FLY_HINT: Text = text(
        "Right button + W A S D to fly",
        "Botão direito + W A S D para voar",
    );
    pub const FLYING_HINT: Text = text(
        "W A S D flies, Q goes down, E goes up, Shift is faster",
        "W A S D voa, Q desce, E sobe, Shift acelera",
    );
    pub const SNAP_HELP: Text = text(
        "Moves, sizes and turns in these steps. Ctrl turns it on or off during a drag",
        "Move, redimensiona e gira nestes passos. Ctrl liga ou desliga durante o arrasto",
    );
    pub const EXACT_VALUE_HELP: Text = text(
        "Click to type the exact value",
        "Clique para digitar o valor exato",
    );
    pub const PULL_HINT: Text = text(
        "Type the exact value, Ctrl inverts the snap, Esc cancels",
        "Digite o valor exato, Ctrl inverte o encaixe, Esc cancela",
    );
    pub const SIZE_HINT: Text = text(
        "Type the exact value, Shift keeps the proportions, Alt sizes from the center, Ctrl \
         inverts the snap, Esc cancels",
        "Digite o valor exato, Shift mantém a proporção, Alt usa o centro, Ctrl inverte o \
         encaixe, Esc cancela",
    );
    pub const NUDGE_HINT: Text = text(
        "Shift: larger step, Ctrl: smaller step, Esc cancels",
        "Shift: passo maior, Ctrl: passo menor, Esc cancela",
    );
    pub const LOADING: Text = text("Loading models...", "Carregando modelos...");
    pub const LOADING_IMAGES: Text = text("Loading images...", "Carregando imagens...");
    pub const PANNING_HINT: Text = text("Dragging the view", "Arrastando a vista");
    pub const PLACE_IMAGE_HELP: Text = text(
        "Puts a sprite of the image in the scene, in the middle of the view. The line can also be \
         dragged to the view",
        "Põe na cena um sprite da imagem, no meio da vista. Também dá para arrastar a linha até a \
         vista",
    );
    pub const CLIPS_NEED_FILE: Text = text(
        "This scene has no file yet, and the path of an animation starts at the folder of the \
         scene. Use Save as first",
        "Esta cena ainda não tem arquivo, e o caminho de uma animação parte da pasta da cena. Use \
         Salvar como antes",
    );
    pub const NO_CLIPS: Text = text(
        "There are no animations in the folder of the project. In Animations, download a pack or \
         import an FBX or GLB",
        "Não há animações na pasta do projeto. Em Animações, baixe um pacote ou importe um FBX ou \
         GLB",
    );
    pub const NO_MOVES: Text = text("No animations to show", "Nenhuma animação para mostrar");
    pub const LIBRARY_HELP: Text = text(
        "Download a pack, or drop an FBX or GLB file on this window. The files of Mixamo work too",
        "Baixe um pacote, ou solte um arquivo FBX ou GLB nesta janela. Os arquivos do Mixamo também \
         servem",
    );
    pub const CLIP_HELP: Text = text(
        "Drag it to a character, or double-click to give it to the selected one",
        "Arraste até um personagem, ou dê dois cliques para dar ao que está selecionado",
    );
    pub const CLIP_NEEDS_MODEL: Text = text(
        "An animation needs a character. Drag it to a model with a skeleton, in the view or in the \
         hierarchy, or select one first",
        "Uma animação precisa de um personagem. Arraste até um modelo com esqueleto, na vista ou na \
         hierarquia, ou selecione um antes",
    );
    pub const CLIP_OF_NO_MOVE: Text = text(
        "The name of this animation does not tell if it is for standing, walking, running, \
         jumping, falling, striking or guarding. Choose it in one of the fields of Movement clips or \
         of Mouse gestures, in the inspector",
        "O nome desta animação não diz se é de parado, andar, correr, pular, cair, golpear ou \
         guardar. Escolha-a em um dos campos de Movimento ou de Gestos do mouse, no inspetor",
    );
    pub const IMPORT_HELP: Text = text(
        "Copies the character and its animations into the folder characters of the project. A file \
         can also be dropped on the window",
        "Copia o personagem e as animações dele para a pasta characters do projeto. Também dá para \
         soltar o arquivo na janela",
    );
    pub const NOT_IMPORTED: Text = text(
        "Only FBX, GLB and glTF files are imported. Copy the others into the folder of the project",
        "Só arquivos FBX, GLB e glTF são importados. Copie os outros para a pasta do projeto",
    );
    pub const IMPORT_EXISTS: Text = text(
        "The folder characters already has another file with this name. Rename the one to import, or \
         delete the old one",
        "A pasta characters já tem outro arquivo com esse nome. Renomeie o que vai importar, ou \
         apague o antigo",
    );
    pub const NO_IMPORTER: Text = text(
        "The program that imports was not found beside the editor. Install Quilha again; in a copy \
         compiled from the source code, compile the whole project",
        "O programa que importa não foi encontrado ao lado do editor. Instale a Quilha de novo; em \
         uma cópia compilada do código-fonte, compile o projeto inteiro",
    );
    pub const PACK_FETCHED: Text = text(
        "The pack is in the folder characters of the project",
        "O pacote está na pasta characters do projeto",
    );
    pub const PACKS_NOT_YET: Text = text(
        "The packs cannot be downloaded yet. Import an FBX or GLB file instead",
        "Ainda não dá para baixar os pacotes. Por enquanto, importe um arquivo FBX ou GLB",
    );
    pub const PACK_NO_NETWORK: Text = text(
        "The pack could not be downloaded. Check the internet connection and try again",
        "Não deu para baixar o pacote. Confira a conexão com a internet e tente de novo",
    );
    pub const PACK_NOT_OURS: Text = text(
        "What was downloaded does not have the signature of Quilha, so it was dropped. Try again \
         later",
        "O que foi baixado não tem a assinatura da Quilha, então foi descartado. Tente de novo mais \
         tarde",
    );
    pub const NO_BONES: Text = text(
        "The model of the parent has no skeleton, or is still loading",
        "O modelo do pai não tem esqueleto, ou ainda está carregando",
    );
    pub const NO_IMAGES: Text = text(
        "There are no images in the folder of the project. Copy a .png into it",
        "Não há imagens na pasta do projeto. Copie um .png para ela",
    );
    pub const NEW_FLAT_HELP: Text = text(
        "Starts with a 2D camera. Asks for the path of the file",
        "Começa com uma câmera 2D. Pede o caminho do arquivo",
    );
    pub const LIGHT_CURRENT: Text = text("Light up to date", "Luz em dia");
    pub const LIGHT_OLD: Text = text("The light is out of date", "Luz desatualizada");
    pub const LIGHT_MISSING: Text = text("The light is not baked", "Luz não calculada");
    pub const GRID_HELP_FLAT: Text = text(
        "Shows the XY plane in squares, of 1 meter when close",
        "Mostra o plano XY em quadrados, de 1 metro quando perto",
    );
    pub const EMPTY_VIEW: Text = text(
        "Use Create to add the first entity, or drag a model here from the list of files",
        "Use Criar para acrescentar a primeira entidade, ou arraste um modelo da lista de \
         arquivos até aqui",
    );
    pub const NOTHING_FOUND: Text = text("Nothing found", "Nada encontrado");
    pub const NO_ASSETS: Text = text(
        "There are no scenes or models in the folder of the project",
        "Não há cenas nem modelos na pasta do projeto",
    );
    pub const NO_ASSETS_HELP: Text = text(
        "Scenes (.ron) and models (.glb or .gltf) that you put there appear here by themselves",
        "Cenas (.ron) e modelos (.glb ou .gltf) que você puser lá aparecem aqui sozinhos",
    );
    pub const NO_NOTICES: Text = text("No messages", "Nenhum aviso");
    pub const NO_NOTICES_HELP: Text = text(
        "What needs attention in the scene appears here",
        "O que precisar de atenção na cena aparece aqui",
    );
    pub const NO_SCENES: Text = text(
        "There are no scenes in the project yet. Start with New scene",
        "O projeto ainda não tem cenas. Comece com Nova cena",
    );
    pub const EMPTY_HIERARCHY: Text = text(
        "Use Create to add an entity, or drag a model from Files to the view",
        "Use Criar para acrescentar uma entidade, ou arraste um modelo de Arquivos até a vista",
    );
    pub const WELCOME: Text = text(
        "Open a scene of the project or start a new one",
        "Abra uma cena do projeto ou comece uma nova",
    );
    pub const EMPTY_START_HELP: Text = text(
        "Starts without a file. Save asks for the path",
        "Começa sem arquivo. Salvar pede o caminho",
    );
    pub const PICK_SOMETHING: Text = text(
        "Click something in the view or in the hierarchy to see and change its components",
        "Clique em algo na vista ou na hierarquia para ver e mudar seus componentes",
    );
    pub const COLOR: Text = text("Choose the color", "Escolher a cor");
    pub const ID_FIXED: Text = text(
        "The id comes from the first name and stays when the entity is renamed",
        "O id nasce do nome e não muda ao renomear",
    );
    pub const REFUSED_HELP: Text = text(
        "Correct the text, or press Esc to give it up",
        "Corrija o texto, ou tecle Esc para desistir dele",
    );
    pub const PATH_HELP: Text = text(
        "From the folder of the project, such as scenes/room.ron. The .ron may be left out, and \
         the folder is made if it is missing",
        "A partir da pasta do projeto, como cenas/sala.ron. Pode ficar sem o .ron, e a pasta é \
         criada se faltar",
    );
    pub const PLACE_HELP: Text = text(
        "Puts the model in the scene, on the floor, in the middle of the view. The line can also \
         be dragged to the view",
        "Põe o modelo na cena, no chão, no meio da vista. Também dá para arrastar a linha até a \
         vista",
    );
    pub const KEEP_PLACE_HELP: Text = text(
        "When the parent changes, adjusts the Transform so that the entity does not move. When \
         off, the numbers stay and it moves with the new parent",
        "Ao mudar de pai, ajusta a Transformação para a entidade não sair do lugar. Desligado, os \
         números ficam e ela se move com o novo pai",
    );
    pub const NOTHING_TO_CHOOSE: Text = text(
        "There are no models in the folder of the project. Copy a .glb or .gltf into it",
        "Não há modelos na pasta do projeto. Copie um .glb ou .gltf para ela",
    );
    pub const COLLIDERS_HELP: Text = text(
        "Shows the shapes that the physics uses",
        "Mostra as formas que a física usa",
    );
    pub const SEARCH_OR_TYPE: Text = text(
        "Search by name, or type the path",
        "Busque pelo nome, ou digite o caminho",
    );
    pub const OR: Text = text(" or ", " ou ");
    pub const GRID_HELP: Text = text(
        "Shows the floor in squares of 1 meter",
        "Mostra o chão em quadrados de 1 metro",
    );
    /// In both, for who chose the wrong one.
    pub const LANGUAGE_HELP: Text = text("Language / Idioma", "Idioma / Language");

    pub(crate) const NO_SIZE: Text = text(
        "the size did not come in the first line",
        "o tamanho não veio na primeira linha",
    );
    pub(crate) const HALF_SCENE: Text =
        text("the text stopped in the middle", "o texto parou no meio");
}

/// The options of the program.
pub mod cli {
    use std::io;
    use std::path::Path;

    use super::{Language, Text, text};

    pub const ABOUT: Text = text(
        "Visual editor of scenes of Quilha",
        "Editor visual de cenas da Quilha",
    );
    pub const SCENE: Text = text(
        "Scene to open, from the folder of the project",
        "Cena a abrir, a partir da pasta do projeto",
    );
    pub const PROJECT: Text = text(
        "Folder with the scenes and the models",
        "Pasta com as cenas e os modelos",
    );
    pub const NOT_OPENED: Text = text(
        "The Quilha editor could not open.",
        "O editor da Quilha não conseguiu abrir.",
    );
    pub const SHOT: Text = text(
        "Saves a picture of the editor, without opening a window",
        "Salva uma imagem do editor, sem abrir janela",
    );
    pub const SIZE: Text = text(
        "Size of the picture in pixels, as WIDTHxHEIGHT",
        "Tamanho da imagem em pixels, como LARGURAxALTURA",
    );
    pub const SELECT: Text = text(
        "Selects this entity before the picture",
        "Seleciona esta entidade antes da imagem",
    );
    pub const LANGUAGE: Text = text(
        "Language of the interface, only for this time. Without it, the one chosen in the editor \
         or the one of the system; with --shot, always the one of the system",
        "Idioma da interface, só desta vez. Sem ela, vale o escolhido no editor ou o do sistema; \
         com --shot, sempre o do sistema",
    );
    pub const SCENE_VALUE: Text = text("SCENE", "CENA");
    pub const FOLDER_VALUE: Text = text("FOLDER", "PASTA");
    pub const SHOT_VALUE: Text = text("FILE.png", "ARQUIVO.png");
    pub const LANGUAGE_VALUE: Text = text("LANGUAGE", "IDIOMA");
    pub const LIGHTING: Text = text(
        "Light that bounces: baked or traced (rays in every frame). Only for this time. Without \
         it, the one chosen in the editor; with --shot, baked",
        "Luz que rebate: baked (pré-calculada) ou traced (raios a cada quadro). Só desta vez. \
         Sem ela, vale a escolhida no editor; com --shot, baked",
    );
    pub const LIGHTING_VALUE: Text = text("MODE", "MODO");
    pub const RESOLUTION: Text = text(
        "Pixels drawn: native, quality (67% of each side), balanced (58%) or performance (50%). \
         Only for this time. Without it, the one chosen in the editor; with --shot, native",
        "Pixels desenhados: native (todos), quality (67% de cada lado), balanced (58%) ou \
         performance (50%). Só desta vez. Sem ela, vale a escolhida no editor; com --shot, native",
    );
    pub const BAD_RESOLUTION: Text = text(
        "use native, quality, balanced or performance",
        "use native, quality, balanced ou performance",
    );
    pub const UPSCALER: Text = text(
        "Who finds the pixels that are not drawn: own (Quilha) or dlss (NVIDIA). Only for this \
         time. Without it, the one chosen in the editor",
        "Quem acha os pixels que não são desenhados: own (a Quilha) ou dlss (NVIDIA). Só desta \
         vez. Sem ela, vale o escolhido no editor",
    );
    pub const BAD_UPSCALER: Text = text("use own or dlss", "use own ou dlss");
    pub const BAD_LIGHTING: Text = text("use baked or traced", "use baked ou traced");
    pub const BAD_PNG: Text = text(
        "use a name that ends in .png, such as out/editor.png",
        "use um nome que termine em .png, como out/editor.png",
    );
    pub const BAD_SIZE: Text = text(
        "use WIDTHxHEIGHT in pixels, such as 2560x1440",
        "use LARGURAxALTURA em pixels, como 2560x1440",
    );

    pub fn too_small(language: Language, (width, height): (u32, u32)) -> String {
        say!(
            language,
            "the editor needs at least {width}x{height}",
            "o editor precisa de pelo menos {width}x{height}",
        )
    }

    pub fn bad_folder(language: Language, path: &Path, error: &io::Error) -> String {
        let path = path.display();
        say!(
            language,
            "could not use the folder {path}: {error}. Check the path of --project",
            "não foi possível usar a pasta {path}: {error}. Confira o caminho de --project",
        )
    }

    pub fn no_entity(language: Language, id: &str, known: &str) -> String {
        say!(
            language,
            "there is no entity {id:?} in the scene. There are: {known}",
            "não há uma entidade {id:?} na cena. Há: {known}",
        )
    }

    pub fn cannot_save(language: Language, path: &Path, error: &str) -> String {
        let path = path.display();
        say!(
            language,
            "could not save {path}: {error}. Check the folder and the permissions",
            "não foi possível salvar {path}: {error}. Confira a pasta e as permissões",
        )
    }
}

/// Files that the editor names by itself.
pub(crate) const NEW_FILE: Text = text("scene.ron", "cena.ron");
pub(crate) const RECOVERED: Text = text("recovered", "recuperada");

/// Starts what the program tells last, if it fails.
pub const ERROR_MARK: Text = text("error: ", "erro: ");

/// What the mouse and the keys do over the picture.
pub(crate) const VIEW_KEYS: [(Text, Text); 16] = [
    (text("Click", "Clique"), text("Select", "Selecionar")),
    (
        text("Right button + mouse", "Botão direito + mouse"),
        text("Look around", "Olhar em volta"),
    ),
    (
        text("Right button + W A S D", "Botão direito + W A S D"),
        text("Fly", "Voar"),
    ),
    (
        text("Right button + Q or E", "Botão direito + Q ou E"),
        text("Go down or up", "Descer ou subir"),
    ),
    (
        text("Shift while flying", "Shift ao voar"),
        text("Go faster", "Ir mais rápido"),
    ),
    (
        text("Mouse wheel", "Roda do mouse"),
        text("Go closer or farther", "Aproximar ou afastar"),
    ),
    (
        text("Ctrl while dragging", "Ctrl ao arrastar"),
        text("Invert the snap", "Inverter o encaixe"),
    ),
    (
        text("Shift while sizing", "Shift ao redimensionar"),
        text("Keep the proportions", "Manter a proporção"),
    ),
    (
        text("Alt while sizing", "Alt ao redimensionar"),
        text("Size from the center", "Redimensionar pelo centro"),
    ),
    (
        text("Numbers while dragging", "Números ao arrastar"),
        text("Type the exact value", "Digitar o valor exato"),
    ),
    (text("Arrows", "Setas"), text("Move by 1 cm", "Mover 1 cm")),
    (
        text("Page Up or Page Down", "Page Up ou Page Down"),
        text("Raise or lower by 1 cm", "Subir ou descer 1 cm"),
    ),
    (
        text("Shift or Ctrl + arrows", "Shift ou Ctrl + setas"),
        text("Move by 10 cm or 1 mm", "Mover 10 cm ou 1 mm"),
    ),
    (
        text("Alt + arrows", "Alt + setas"),
        text("Turn by 5 degrees", "Girar 5 graus"),
    ),
    (
        text("Alt + Page Up or Page Down", "Alt + Page Up ou Page Down"),
        text("Turn by 5 degrees around Z", "Girar 5 graus em Z"),
    ),
    (
        text(
            "Alt + Shift or Ctrl + arrows",
            "Alt + Shift ou Ctrl + setas",
        ),
        text("Turn by 45 degrees or 1 degree", "Girar 45 graus ou 1 grau"),
    ),
];

/// As [`VIEW_KEYS`], in a 2D scene.
pub(crate) const VIEW_KEYS_FLAT: [(Text, Text); 11] = [
    (text("Click", "Clique"), text("Select", "Selecionar")),
    (
        text("Right button + mouse", "Botão direito + mouse"),
        text("Drag the view", "Arrastar a vista"),
    ),
    (
        text("Mouse wheel", "Roda do mouse"),
        text("Go closer or farther", "Aproximar ou afastar"),
    ),
    (
        text("Ctrl while dragging", "Ctrl ao arrastar"),
        text("Invert the snap", "Inverter o encaixe"),
    ),
    (
        text("Shift while sizing", "Shift ao redimensionar"),
        text("Keep the proportions", "Manter a proporção"),
    ),
    (
        text("Alt while sizing", "Alt ao redimensionar"),
        text("Size from the center", "Redimensionar pelo centro"),
    ),
    (
        text("Numbers while dragging", "Números ao arrastar"),
        text("Type the exact value", "Digitar o valor exato"),
    ),
    (text("Arrows", "Setas"), text("Move by 1 cm", "Mover 1 cm")),
    (
        text("Shift or Ctrl + arrows", "Shift ou Ctrl + setas"),
        text("Move by 10 cm or 1 mm", "Mover 10 cm ou 1 mm"),
    ),
    (
        text("Alt + Left or Right", "Alt + Esquerda ou Direita"),
        text("Turn by 5 degrees", "Girar 5 graus"),
    ),
    (
        text(
            "Alt + Shift or Ctrl + arrows",
            "Alt + Shift ou Ctrl + setas",
        ),
        text("Turn by 45 degrees or 1 degree", "Girar 45 graus ou 1 grau"),
    ),
];

pub(crate) fn template_help(template: Template) -> Text {
    match template {
        Template::Empty => text(
            "Only a place: it holds other entities below it",
            "Só um lugar: serve para juntar outras entidades abaixo dela",
        ),
        Template::Cube => text("A cube of 1 meter", "Um cubo de 1 metro"),
        Template::Sphere => text("A sphere of 1 meter", "Uma esfera de 1 metro"),
        Template::Plane => text(
            "A square of 1 meter on the floor",
            "Um quadrado de 1 metro no chão",
        ),
        Template::PointLight => text(
            "A lamp that shines in every direction",
            "Uma lâmpada que ilumina em todas as direções",
        ),
        Template::SpotLight => text(
            "A lamp that shines in a cone",
            "Uma lâmpada que ilumina em cone",
        ),
        Template::Camera => text(
            "The point of view of the scene. There can only be one",
            "O ponto de vista da cena. Só pode haver uma",
        ),
        Template::Sun => text(
            "The light of the sun. There can only be one",
            "A luz do sol. Só pode haver um",
        ),
        Template::Sky => text(
            "The colors of the sky. There can only be one",
            "As cores do céu. Só pode haver um",
        ),
        Template::Box2d => text(
            "A solid rectangle of 1 meter for 2D physics",
            "Um retângulo sólido de 1 metro para a física 2D",
        ),
        Template::Ball2d => text(
            "A solid disc of 1 meter for 2D physics",
            "Um disco sólido de 1 metro para a física 2D",
        ),
        Template::Walker2d => text(
            "Who is played in a 2D scene. There can only be one",
            "Quem se joga em uma cena 2D. Só pode haver um",
        ),
        Template::Camera2d => text(
            "What a 2D scene shows. It makes the scene 2D. There can only be one",
            "O que uma cena 2D mostra. Torna a cena 2D. Só pode haver uma",
        ),
    }
}

pub(crate) fn act(act: Act) -> Text {
    match act {
        Act::New => text("Start a new scene", "Começar uma cena nova"),
        Act::NewFlat => note::NEW_FLAT_HELP,
        Act::Open => text("Open a scene of the project", "Abrir uma cena do projeto"),
        Act::Save => text(
            "Save the scene in its file",
            "Salvar a cena no arquivo dela",
        ),
        Act::SaveAs => text(
            "Save the scene in another file",
            "Salvar a cena em outro arquivo",
        ),
        Act::Undo => text("Undo the last change", "Desfazer a última mudança"),
        Act::Redo => text("Redo what was undone", "Refazer o que foi desfeito"),
        Act::Create => text("Create an entity", "Criar uma entidade"),
        Act::Duplicate => text(
            "Duplicate the selection, with what is below it",
            "Duplicar a seleção, com o que está abaixo dela",
        ),
        Act::Delete => text(
            "Delete the selection, with what is below it",
            "Apagar a seleção, com o que está abaixo dela",
        ),
        Act::Rename => text("Rename the selection", "Renomear a seleção"),
        Act::Frame => text(
            "Frame the selection, or the whole scene",
            "Enquadrar a seleção, ou a cena toda",
        ),
        Act::Axes => text(
            "Use the axes of the object or of the world to move and turn",
            "Usar os eixos do objeto ou do mundo para mover e girar",
        ),
        Act::Larger => text("Make the interface larger", "Aumentar a interface"),
        Act::Smaller => text("Make the interface smaller", "Diminuir a interface"),
        Act::NormalSize => text(
            "Give the interface its normal size",
            "Voltar a interface ao tamanho normal",
        ),
        Act::Play => text(
            "Play the game with the scene as it is now",
            "Testar o jogo com a cena como está agora",
        ),
        Act::Escape => text(
            "Cancel the drag, or clear the selection",
            "Cancelar o arrasto, ou tirar a seleção",
        ),
        Act::Shortcuts => text("Show the shortcuts", "Mostrar os atalhos"),
        Act::Update => text(
            "See if there is a new version of Quilha",
            "Ver se há uma versão nova da Quilha",
        ),
    }
}

/// What the entity will be called in the file, while its name is typed.
pub(crate) fn act_name(act: Act) -> Text {
    match act {
        Act::New => label::NEW_SCENE,
        Act::NewFlat => label::NEW_FLAT,
        Act::Larger => text("Larger interface", "Interface maior"),
        Act::Smaller => text("Smaller interface", "Interface menor"),
        Act::NormalSize => text("Interface at 100%", "Interface em 100%"),
        Act::Open => label::OPEN_SCENE,
        Act::Save => label::SAVE,
        Act::SaveAs => label::SAVE_AS,
        Act::Undo => label::UNDO,
        Act::Redo => label::REDO,
        Act::Create => label::CREATE_ENTITY,
        Act::Duplicate => label::DUPLICATE,
        Act::Delete => label::DELETE,
        Act::Rename => label::RENAME,
        Act::Frame => label::FRAME,
        Act::Axes => text("Object or world axes", "Eixos do objeto ou do mundo"),
        Act::Play => label::PLAY,
        Act::Escape => text(
            "Cancel or select nothing",
            "Cancelar ou não selecionar nada",
        ),
        Act::Shortcuts => label::SHORTCUTS,
        Act::Update => label::LOOK_FOR_UPDATE,
    }
}

/// What the buttons of the mouse do in the view now.
pub(crate) const HINT_VIEW: [(Icon, Text); 3] = [
    (Icon::MouseLeft, text("Select", "Selecionar")),
    (
        Icon::MouseRight,
        text("Hold + W A S D to fly", "Segure + W A S D para voar"),
    ),
    (Icon::MouseWheel, text("Closer or farther", "Aproximar")),
];
pub(crate) const HINT_FLYING: [(Icon, Text); 2] = [
    (Icon::MouseRight, note::FLYING_HINT),
    (Icon::MouseWheel, text("Closer or farther", "Aproximar")),
];
pub(crate) const HINT_VIEW_FLAT: [(Icon, Text); 3] = [
    (Icon::MouseLeft, text("Select", "Selecionar")),
    (
        Icon::MouseRight,
        text("Drag to move the view", "Arraste para mover a vista"),
    ),
    (Icon::MouseWheel, text("Closer or farther", "Aproximar")),
];
pub(crate) const HINT_PANNING: [(Icon, Text); 2] = [
    (Icon::MouseRight, note::PANNING_HINT),
    (Icon::MouseWheel, text("Closer or farther", "Aproximar")),
];
pub(crate) const HINT_PULLING: [(Icon, Text); 1] = [(Icon::MouseLeft, note::PULL_HINT)];
pub(crate) const HINT_SIZING: [(Icon, Text); 1] = [(Icon::MouseLeft, note::SIZE_HINT)];
pub(crate) const HINT_NUDGING: [(Icon, Text); 1] = [(Icon::Keyboard, note::NUDGE_HINT)];

pub(crate) const TIPS: [(Icon, Text); 4] = [
    (
        Icon::MouseRight,
        text(
            "Hold the right button and use W A S D to fly around the scene",
            "Segure o botão direito e use W A S D para voar pela cena",
        ),
    ),
    (
        Icon::Model,
        text(
            "Drag a model from Files to the view to place it",
            "Arraste um modelo de Arquivos até a vista para colocá-lo",
        ),
    ),
    (
        Icon::Play,
        text(
            "F5 plays the scene as it is, without saving",
            "F5 testa a cena como ela está, sem salvar",
        ),
    ),
    (
        Icon::Keyboard,
        text("F1 shows every shortcut", "F1 mostra todos os atalhos"),
    ),
];

pub fn version(language: Language, version: &str) -> String {
    say!(language, "Version {version}", "Versão {version}")
}

pub fn versions(language: Language, this: &str, new: &str) -> String {
    say!(
        language,
        "Yours is {this}. The new one is {new}.",
        "A sua é a {this}. A nova é a {new}."
    )
}

pub fn update_not_written(language: Language, path: &Path, error: &io::Error) -> String {
    let path = path.display();
    say!(
        language,
        "What was downloaded could not be written in {path}: {error}. Check the space on the disk \
         and the permissions of the folder.",
        "Não deu para gravar o que foi baixado em {path}: {error}. Confira o espaço em disco e as \
         permissões da pasta."
    )
}

pub fn update_not_installed(language: Language, error: &io::Error) -> String {
    say!(
        language,
        "The new version was downloaded but did not start: {error}. Download it from \
         github.com/JandreiSS/quilha/releases",
        "A versão nova foi baixada, mas não abriu: {error}. Baixe-a em \
         github.com/JandreiSS/quilha/releases"
    )
}

pub fn show_panel(language: Language, panel: &str, on: bool) -> String {
    let panel = panel.to_lowercase();
    if on {
        say!(language, "Hide {panel}", "Ocultar {panel}")
    } else {
        say!(language, "Show {panel}", "Mostrar {panel}")
    }
}

pub fn select(language: Language, name: &str) -> String {
    say!(language, "Select {name}", "Selecionar {name}")
}

pub fn entities(language: Language, count: usize) -> String {
    match count {
        1 => say!(language, "1 entity", "1 entidade"),
        _ => say!(language, "{count} entities", "{count} entidades"),
    }
}

pub fn notices(language: Language, count: usize) -> String {
    match count {
        0 => note::NO_NOTICES.get(language).to_owned(),
        1 => say!(language, "1 message", "1 aviso"),
        _ => say!(language, "{count} messages", "{count} avisos"),
    }
}

/// How far apart what is snapped to is.
pub fn steps(language: Language, snap: Snap) -> String {
    let (meters, degrees) = (
        distance(language, snap.meters),
        angle(language, snap.degrees),
    );
    format!("{meters} · {degrees}")
}

pub fn future_id(language: Language, id: &str) -> String {
    say!(language, "Id: {id}", "Id: {id}")
}

/// What a handle does, in a word or two.
pub fn handle(handle: Handle) -> Text {
    match handle {
        Handle::Move(axis) => label::MOVES[axis],
        Handle::Plane(axis) => label::PLANES[axis],
        Handle::Size(axis) => label::SIZES[axis],
        Handle::Turn(axis) => label::TURNS[axis],
        Handle::All => label::WHOLE,
    }
}

/// Meters, in the unit that needs no zeros.
pub fn distance(language: Language, meters: f64) -> String {
    match meters {
        ..0.01 => format!("{} mm", (meters * 1000.0).round()),
        ..1.0 => format!("{} cm", (meters * 100.0).round()),
        _ => decimal(language, format!("{meters} m")),
    }
}

pub fn angle(language: Language, degrees: f64) -> String {
    decimal(language, format!("{degrees}°"))
}

/// A number in a sentence or in a label. Those of the scene, which can be typed,
/// have a point in every language, as in the file.
fn decimal(language: Language, number: String) -> String {
    match language {
        Language::English => number,
        Language::Portuguese => number.replace('.', ","),
    }
}

pub fn remove_component(language: Language, name: &str) -> String {
    say!(language, "Remove {name}", "Remover {name}")
}

pub fn limits(language: Language, min: &str, max: &str) -> String {
    say!(language, "From {min} to {max}", "De {min} a {max}")
}

/// The name of something in the file and in the commands.
pub fn technical(language: Language, name: &str) -> String {
    say!(language, "In the file: {name}", "No arquivo: {name}")
}

/// How large a file is.
pub fn size(language: Language, bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} KB", bytes / 1_000),
        _ => decimal(language, format!("{:.1} MB", bytes as f64 / 1e6)),
    }
}

pub fn axes(axes: Axes) -> Text {
    match axes {
        Axes::Object => text("Axes: object", "Eixos: objeto"),
        Axes::World => text("Axes: world", "Eixos: mundo"),
    }
}

pub fn colliders(colliders: Colliders) -> Text {
    match colliders {
        Colliders::None => text("None", "Nenhum"),
        Colliders::Selection => text("Of the selection", "Da seleção"),
        Colliders::All => text("All", "Todos"),
    }
}

pub fn resolution(resolution: Resolution) -> Text {
    match resolution {
        Resolution::Native => text("Native", "Nativa"),
        Resolution::Quality => text("Quality", "Qualidade"),
        Resolution::Balanced => text("Balanced", "Equilíbrio"),
        Resolution::Performance => text("Performance", "Desempenho"),
    }
}

/// Also the name suggested for what is created.
pub fn template(template: Template) -> Text {
    match template {
        Template::Empty => text("Empty", "Vazio"),
        Template::Cube => text("Cube", "Cubo"),
        Template::Sphere => text("Sphere", "Esfera"),
        Template::Plane => text("Plane", "Plano"),
        Template::PointLight => text("Point light", "Luz pontual"),
        Template::SpotLight => text("Spot light", "Refletor"),
        Template::Camera => text("Camera", "Câmera"),
        Template::Sun => text("Sun", "Sol"),
        Template::Sky => text("Sky", "Céu"),
        Template::Box2d => text("Box 2D", "Caixa 2D"),
        Template::Ball2d => text("Ball 2D", "Bola 2D"),
        Template::Walker2d => text("Character 2D", "Personagem 2D"),
        Template::Camera2d => text("Camera 2D", "Câmera 2D"),
    }
}

pub fn asset(kind: AssetKind) -> Text {
    match kind {
        AssetKind::Scene => text("Scene", "Cena"),
        AssetKind::Model => text("Model", "Modelo"),
        AssetKind::Script => text("Script", "Roteiro"),
        AssetKind::Image => text("Image", "Imagem"),
        AssetKind::Clips => text("Animation", "Animação"),
        AssetKind::Material => text("Material", "Material"),
    }
}

pub fn recipe(kind: RecipeKind) -> Text {
    match kind {
        RecipeKind::Bark => text("Bark", "Casca"),
        RecipeKind::Leaf => text("Leaf", "Folha"),
        RecipeKind::Soil => text("Soil", "Terra"),
        RecipeKind::Stone => text("Stone", "Pedra"),
        RecipeKind::Wood => text("Wood", "Madeira"),
        RecipeKind::Metal => text("Metal", "Metal"),
    }
}

/// What the accent of a recipe is, for the name of its color.
pub fn accent(kind: RecipeKind) -> Text {
    match kind {
        RecipeKind::Bark => text("Lichen", "Líquen"),
        RecipeKind::Leaf => text("Autumn", "Outono"),
        RecipeKind::Soil => text("Pebbles", "Pedrinhas"),
        RecipeKind::Stone => text("Moss", "Musgo"),
        RecipeKind::Wood => text("Knots", "Nós"),
        RecipeKind::Metal => text("Rust", "Ferrugem"),
    }
}

/// What the texture of a material is, in the list of kinds.
pub fn texture(texture: &Texture) -> Text {
    match texture {
        Texture::None => text("Plain", "Liso"),
        Texture::Images(_) => text("Images", "Imagens"),
        Texture::Recipe(made) => recipe(made.kind),
    }
}

/// How many entities of the scene have a material.
pub fn material_users(language: Language, users: usize) -> String {
    match users {
        0 => say!(language, "Not used in this scene", "Sem uso nesta cena"),
        1 => say!(
            language,
            "Used by 1 object of the scene",
            "Usado por 1 objeto da cena"
        ),
        _ => say!(
            language,
            "Used by {users} objects of the scene",
            "Usado por {users} objetos da cena"
        ),
    }
}

pub fn light(status: LightStatus) -> Text {
    match status {
        LightStatus::NotUsed => text("Without baked light", "Sem luz pré-calculada"),
        LightStatus::Missing => text(
            "The light was not baked yet: the sky lights the scene",
            "A luz ainda não foi calculada: o céu ilumina a cena",
        ),
        LightStatus::Outdated => text(
            "The light is from before the last changes",
            "A luz é de antes das últimas mudanças",
        ),
        LightStatus::Current => text("The light is up to date", "A luz está atual"),
        LightStatus::Unknown => text(
            "Waiting for the models to check the light",
            "Esperando os modelos para conferir a luz",
        ),
    }
}

pub fn question(language: Language, question: &Question) -> String {
    match question {
        Question::Unsaved { .. } => say!(
            language,
            "There are changes that are not in the file of the scene. What should be done with \
             them?",
            "Há mudanças que não estão no arquivo da cena. O que fazer com elas?",
        ),
        Question::Replace { path, .. } => {
            let path = path.display();
            say!(
                language,
                "The file {path} already exists. If you replace it, what it has is lost",
                "O arquivo {path} já existe. Se você o substituir, o que há nele se perde",
            )
        }
        Question::Comments { .. } => say!(
            language,
            "The file has comments, and they are lost when the editor saves it. To keep them, \
             cancel and use Save as",
            "O arquivo tem comentários, e eles se perdem ao salvar pelo editor. Para ficar com \
             eles, cancele e use Salvar como",
        ),
    }
}

pub(crate) fn saved(language: Language, path: &Path) -> String {
    let path = path.display();
    say!(language, "Scene saved in {path}", "Cena salva em {path}")
}

pub(crate) fn already_there(language: Language, path: &str) -> String {
    say!(
        language,
        "{path} already exists. Use Open, or give the new scene another name",
        "{path} já existe. Use Abrir, ou dê outro nome à cena nova",
    )
}

pub(crate) fn unreadable(language: Language, path: &Path, error: &io::Error) -> String {
    let path = path.display();
    say!(
        language,
        "Could not read {path} to check whether it changed ({error}), so nothing was saved. See \
         if another program is using the file, or use Save as",
        "Não foi possível ler {path} para conferir se ele mudou ({error}), então nada foi salvo. \
         Veja se outro programa está usando o arquivo, ou use Salvar como",
    )
}

pub(crate) fn cannot_create_folder(language: Language, folder: &Path, error: &io::Error) -> String {
    let folder = folder.display();
    say!(
        language,
        "Could not create the folder {folder} ({error}). Check the permissions or save in another",
        "Não foi possível criar a pasta {folder} ({error}). Confira as permissões ou salve em \
         outra",
    )
}

pub(crate) fn material_already_there(language: Language, path: &str) -> String {
    say!(
        language,
        "{path} already exists. Give the new material another name",
        "{path} já existe. Dê outro nome ao material novo",
    )
}

pub(crate) fn material_reloaded(language: Language, path: &str) -> String {
    say!(
        language,
        "Someone else changed {path}, and it was read again. Undo brings back what was here",
        "Alguém mudou {path} por fora, e ele foi lido de novo. Desfazer traz de volta o que estava \
         aqui",
    )
}

pub fn material_error(language: Language, path: &str, error: &str) -> String {
    say!(
        language,
        "The material {path:?} cannot be used. Correct the file and use Try again, or choose \
         another one. Detail: {error}",
        "Não dá para usar o material {path:?}. Corrija o arquivo e use Tentar de novo, ou escolha \
         outro. Detalhe: {error}",
    )
}

pub(crate) fn material_left_behind(language: Language, path: &str, users: usize) -> String {
    let users = entities(language, users);
    say!(
        language,
        "The path of a material starts at the folder of the scene, and now there is no material \
         in {path:?}, used by {users}. Choose it again in the inspector, or save the scene in the \
         folder it was in",
        "O caminho de um material parte da pasta da cena, e agora não há material em {path:?}, \
         usado por {users}. Escolha-o de novo no inspetor, ou salve a cena na pasta de antes",
    )
}

pub(crate) fn model_left_behind(language: Language, path: &str, users: usize) -> String {
    let users = entities(language, users);
    say!(
        language,
        "The path of a model starts at the folder of the scene, and now there is no model in \
         {path:?}, used by {users}. Correct the File of the Model in the inspector, or save the \
         scene in the folder it was in",
        "O caminho de um modelo parte da pasta da cena, e agora não há modelo em {path:?}, usado \
         por {users}. Corrija o Arquivo do Modelo no inspetor, ou salve a cena na pasta de antes",
    )
}

/// Of [`Preview::model_errors`](quilha_engine::scene::Preview::model_errors).
pub fn model_error(language: Language, path: &str, error: &str) -> String {
    say!(
        language,
        "The model {path:?} did not open. Correct the file and use Try again. Detail: {error}",
        "O modelo {path:?} não abriu. Corrija o arquivo e use Tentar de novo. Detalhe: {error}",
    )
}

/// Of a model that has no file.
pub fn model_missing(language: Language, path: &str) -> String {
    say!(
        language,
        "The file {path} does not exist. Copy it there and use Try again, or choose another model \
         in the inspector",
        "O arquivo {path} não existe. Copie-o para lá e use Tentar de novo, ou escolha outro \
         modelo no inspetor",
    )
}

/// Of [`Preview::clip_errors`](quilha_engine::scene::Preview::clip_errors).
pub fn clips_error(language: Language, file: &str, error: &str) -> String {
    say!(
        language,
        "The animation {file:?} does not play. Correct the file and use Try again. Detail: {error}",
        "A animação {file:?} não toca. Corrija o arquivo e use Tentar de novo. Detalhe: {error}",
    )
}

pub fn importing(language: Language, file: &str) -> String {
    say!(language, "Importing {file}...", "Importando {file}...")
}

pub fn imported(language: Language, file: &str) -> String {
    say!(
        language,
        "{file} was imported to the folder characters of the project",
        "{file} foi importado para a pasta characters do projeto",
    )
}

/// `error` is what the program that imports tells, in English.
pub fn import_failed(language: Language, error: &str) -> String {
    say!(
        language,
        "The file was not imported. Export it again as FBX or GLB, with its skeleton. Detail: \
         {error}",
        "O arquivo não foi importado. Exporte-o de novo como FBX ou GLB, com o esqueleto. Detalhe: \
         {error}",
    )
}

pub fn pack(language: Language, pack: &Pack) -> String {
    let Pack {
        author,
        license,
        clips,
        ..
    } = pack;
    say!(
        language,
        "{author}, {license}, {clips} animations",
        "{author}, {license}, {clips} animações",
    )
}

pub fn clip_length(language: Language, clip: &str, seconds: f32) -> String {
    let seconds = decimal(language, format!("{seconds:.1} s"));
    format!("{clip}, {seconds}")
}

/// Of [`Preview::image_errors`](quilha_engine::scene::Preview::image_errors).
pub fn image_error(language: Language, path: &str, error: &str) -> String {
    say!(
        language,
        "The image {path:?} did not open. Correct the file and use Try again, or choose another \
         image in the inspector. Detail: {error}",
        "A imagem {path:?} não abriu. Corrija o arquivo e use Tentar de novo, ou escolha outra \
         imagem no inspetor. Detalhe: {error}",
    )
}

pub(crate) fn bake_failed(language: Language, error: &quilha_engine::EngineError) -> String {
    let error = engine_error(language, error);
    say!(
        language,
        "The light was not baked. {error}",
        "A luz não foi refeita. {error}",
    )
}

/// Of a panic.
pub(crate) fn broken(language: Language, detail: Option<&str>) -> String {
    let detail = detail.unwrap_or(text("no details", "sem detalhes").get(language));
    say!(
        language,
        "Something broke because of a defect of Quilha. Report it with this detail: {detail}",
        "Algo quebrou por um defeito da Quilha. Relate com este detalhe: {detail}",
    )
}

pub(crate) fn cannot_play(language: Language, error: &io::Error) -> String {
    say!(
        language,
        "The game did not open ({error}). Check that the program quilha-editor is still where it \
         was opened and try again",
        "O teste não abriu ({error}). Confira se o programa quilha-editor ainda está onde foi \
         aberto e tente de novo",
    )
}

pub(crate) fn play_failed(language: Language, detail: &str) -> String {
    say!(
        language,
        "The game stopped: {detail}",
        "O teste parou: {detail}",
    )
}

pub(crate) fn play_crashed(language: Language, code: Option<i32>, detail: &str) -> String {
    let none = text("none", "nenhum").get(language);
    let code = code.map_or_else(|| none.to_owned(), |code| format!("{code:#x}"));
    let mut said = say!(
        language,
        "The game closed because of a defect (code {code}). The scene in the editor did not \
         change. Report how to repeat it",
        "O teste fechou por um defeito (código {code}). A cena do editor não mudou. Relate como \
         repetir",
    );
    if !detail.is_empty() {
        // Writing to a `String` does not fail.
        let _ = write!(
            said,
            "{}{detail}",
            text(". Detail: ", ". Detalhe: ").get(language)
        );
    }
    said
}

const NEW_SCENE: Text = text("new scene", "cena nova");

/// Of a game without rules. The frame rate comes after it.
pub(crate) fn free_camera_title(language: Language, file: Option<&str>) -> String {
    let file = file.unwrap_or(NEW_SCENE.get(language));
    say!(
        language,
        "Quilha - {file} | Right button + W A S D flies, Esc closes",
        "Quilha - {file} | Botão direito + W A S D voa, Esc fecha",
    )
}

pub(crate) fn window_title(language: Language, path: Option<&Path>, unsaved: bool) -> String {
    // As in the list of files, on any system.
    let scene = path.map(|path| path.display().to_string().replace('\\', "/"));
    let scene = scene.unwrap_or_else(|| NEW_SCENE.get(language).to_owned());
    let mark = if unsaved {
        text(" (not saved)", " (não salva)").get(language)
    } else {
        ""
    };
    say!(
        language,
        "{scene}{mark} - Quilha Editor",
        "{scene}{mark} - Editor da Quilha",
    )
}

/// How [`recover`](crate::recover::recover) went.
pub(crate) fn recovered(language: Language, kept: Option<&Result<PathBuf, Message>>) -> String {
    match kept {
        None => say!(
            language,
            "There were no changes to save.",
            "Não havia mudanças por salvar.",
        ),
        Some(Ok(path)) => {
            let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
            let path = path.display();
            say!(
                language,
                "The changes that were not saved are in {path}. Open that file in the editor and \
                 use Save as to go on.",
                "As mudanças que não estavam salvas ficaram em {path}. Abra esse arquivo no editor \
                 e use Salvar como para continuar.",
            )
        }
        Some(Err(error)) => {
            let error = error.get(language);
            say!(
                language,
                "The changes that were not saved are lost: {error}.",
                "As mudanças que não estavam salvas se perderam: {error}.",
            )
        }
    }
}

pub(crate) fn bad_light(language: Language, error: &quilha_engine::EngineError) -> String {
    say!(
        language,
        "Could not use the baked light, so the sky lights the scene. Use Bake light. Detail: \
         {error}",
        "Não foi possível usar a luz pré-calculada, então o céu ilumina a cena. Use Refazer luz. \
         Detalhe: {error}",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_portuguese_systems_start_in_portuguese() {
        for name in ["pt-BR", "pt_PT.UTF-8", "PT", "pt"] {
            assert_eq!(Language::of_locale(name), Language::Portuguese, "{name}");
        }
        for name in ["en-US", "es-ES", "pti", "", "C", "\u{0}"] {
            assert_eq!(Language::of_locale(name), Language::English, "{name}");
        }
    }

    #[test]
    fn numbers_in_labels_are_as_each_language_writes_them() {
        let (en, pt) = (Language::English, Language::Portuguese);
        assert_eq!([angle(en, 22.5), angle(pt, 22.5)], ["22.5°", "22,5°"]);
        assert_eq!([distance(en, 1.5), distance(pt, 1.5)], ["1.5 m", "1,5 m"]);
        assert_eq!(
            [size(en, 2_500_000), size(pt, 2_500_000)],
            ["2.5 MB", "2,5 MB"]
        );
        assert_eq!(distance(pt, 0.25), "25 cm");
    }

    #[test]
    fn a_search_needs_no_accents() {
        assert_eq!(fold("Posição À Ângulo Õ"), "posicao a angulo o");
    }

    /// The code is the same in the file of preferences and in `--language`.
    #[test]
    fn a_language_has_one_code() {
        use clap::ValueEnum;
        for language in Language::ALL {
            let code = language.code();
            assert_eq!(ron::to_string(&language).unwrap(), code);
            assert_eq!(Language::from_str(code, false), Ok(language));
        }
    }
}
