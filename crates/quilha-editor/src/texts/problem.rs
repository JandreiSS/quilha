//! What went wrong, and how to fix it.
//!
//! The engine tells its errors to who uses commands. Here they are told to who
//! uses the interface: by the names and the buttons that it has.

use std::io;

use quilha_engine::assets::AssetError;
use quilha_engine::render::RenderError;
use quilha_engine::scene::{ComponentKind, Problem, SceneError, SceneErrors};
use quilha_engine::{EngineError, ProjectError};

use super::schema::{component, place};
use super::{Language, Text, note, say, text};

/// What stops the editor, the game or the bake. What only a programmer could
/// cause is shown in English.
pub fn engine_error(language: Language, error: &EngineError) -> String {
    match error {
        EngineError::Render(error) => render_error(language, error),
        EngineError::Asset(AssetError::Read { file, path, cause })
            if cause.kind() == io::ErrorKind::NotFound =>
        {
            // A model may be of more than one file.
            let of = if path == file {
                String::new()
            } else {
                say!(
                    language,
                    ", used by the model {file},",
                    ", usado pelo modelo {file},"
                )
            };
            say!(
                language,
                "A model of the scene did not open: the file {path}{of} does not exist. Copy it \
                 there, or choose another model",
                "Um modelo da cena não abriu: o arquivo {path}{of} não existe. Copie-o para lá, \
                 ou escolha outro modelo",
            )
        }
        EngineError::Asset(error) => say!(
            language,
            "A model of the scene did not open. Correct the file or the path. Detail: {error}",
            "Um modelo da cena não abriu. Corrija o arquivo ou o caminho. Detalhe: {error}",
        ),
        EngineError::Model { path, source } => {
            let (path, source) = (path.display(), render_error(language, source));
            say!(
                language,
                "The graphics card did not take the model {path}. Use a simpler model. Detail: \
                 {source}",
                "A placa de vídeo não aceitou o modelo {path}. Use um modelo mais simples. \
                 Detalhe: {source}",
            )
        }
        EngineError::EventLoop(error) => say!(
            language,
            "The window system failed. A session with a screen is needed to open a window. \
             Detail: {error}",
            "O sistema de janelas falhou. É preciso uma sessão com tela para abrir uma janela. \
             Detalhe: {error}",
        ),
        EngineError::Window(error) => say!(
            language,
            "Could not create the window. Close other programs and try again. Detail: {error}",
            "Não foi possível criar a janela. Feche outros programas e tente de novo. Detalhe: \
             {error}",
        ),
        EngineError::NoSceneFile => note::NO_PATH.get(language).to_owned(),
        EngineError::NothingToBake { .. } => note::NOTHING_TO_BAKE.get(language).to_owned(),
        EngineError::HeavyMaterial { path } => {
            let path = path.display();
            say!(
                language,
                "{path}: this material does not fit on the GPU along with the others, and the \
                 light without it would be wrong. Use fewer pixels in the recipes or smaller \
                 images",
                "{path}: este material não cabe na placa de vídeo com os outros, e a luz sem ele \
                 sairia errada. Use menos pixels nas receitas ou imagens menores",
            )
        }
        EngineError::NoEntity { id } => say!(
            language,
            "The scene has no entity with the id {id:?}, which the game needs. Add one with that \
             id",
            "A cena não tem uma entidade com o id {id:?}, de que o jogo precisa. Acrescente uma \
             com esse id",
        ),
        EngineError::SaveLight { path, source } => {
            let path = path.display();
            say!(
                language,
                "Could not write the light in {path} ({source}). Check the folder and the \
                 permissions",
                "Não foi possível gravar a luz em {path} ({source}). Confira a pasta e as \
                 permissões",
            )
        }
        EngineError::NotOurLight { path } => {
            let path = path.display();
            say!(
                language,
                "The file {path} is not a light of Quilha, so it was not replaced. Move it to \
                 another folder, or save the scene under another name",
                "O arquivo {path} não é uma luz da Quilha, então não foi substituído. Mova-o para \
                 outra pasta, ou salve a cena com outro nome",
            )
        }
        _ => error.to_string(),
    }
}

pub fn render_error(language: Language, error: &RenderError) -> String {
    match error {
        RenderError::NoAdapter { tried } => say!(
            language,
            "No compatible graphics card was found (tried: {tried}). Update the driver, or choose \
             another API with the WGPU_BACKEND variable (vulkan, dx12, metal or gl)",
            "Nenhuma placa de vídeo compatível foi encontrada (tentativas: {tried}). Atualize o \
             driver, ou escolha outra API com a variável WGPU_BACKEND (vulkan, dx12, metal ou gl)",
        ),
        RenderError::Device(error) => say!(
            language,
            "The graphics card refused the connection. Update its driver. Detail: {error}",
            "A placa de vídeo recusou a conexão. Atualize o driver dela. Detalhe: {error}",
        ),
        RenderError::Surface(_) | RenderError::SurfaceUnsupported => say!(
            language,
            "The graphics card cannot draw in this window. Update the driver, or choose another \
             API with the WGPU_BACKEND variable. Detail: {error}",
            "A placa de vídeo não consegue desenhar nesta janela. Atualize o driver, ou escolha \
             outra API com a variável WGPU_BACKEND. Detalhe: {error}",
        ),
        RenderError::ViewFormatsUnsupported(_) => say!(
            language,
            "The graphics card cannot show the scene inside the window. Use WGPU_BACKEND with \
             vulkan, dx12 or metal, or update the driver. Detail: {error}",
            "A placa de vídeo não consegue mostrar a cena dentro da janela. Use WGPU_BACKEND com \
             vulkan, dx12 ou metal, ou atualize o driver. Detalhe: {error}",
        ),
        RenderError::UnknownBackend(name) => say!(
            language,
            "WGPU_BACKEND={name} is not a known API. Use vulkan, dx12, metal or gl, or remove the \
             variable",
            "WGPU_BACKEND={name} não é uma API conhecida. Use vulkan, dx12, metal ou gl, ou \
             remova a variável",
        ),
        RenderError::DeviceLost(reason) => say!(
            language,
            "The graphics card stopped responding, or its driver was restarted. Open the program \
             again and, if it repeats, update the driver. Detail: {reason}",
            "A placa de vídeo parou de responder, ou o driver dela foi reiniciado. Abra o \
             programa de novo e, se repetir, atualize o driver. Detalhe: {reason}",
        ),
        RenderError::OutOfMemory => say!(
            language,
            "The memory of the graphics card ran out. Close other programs or make the window \
             smaller",
            "A memória da placa de vídeo acabou. Feche outros programas ou diminua a janela",
        ),
        RenderError::InvalidBake(reason) => say!(
            language,
            "The light of this scene cannot be baked as it is. Detail: {reason}",
            "Esta cena não pode ter a luz calculada como está. Detalhe: {reason}",
        ),
        RenderError::Validation(reason) => say!(
            language,
            "The graphics card refused the work. Open the program again and, if it repeats, \
             update the driver or report it with this detail: {reason}",
            "A placa de vídeo recusou o trabalho. Abra o programa de novo e, se repetir, atualize \
             o driver ou relate com este detalhe: {reason}",
        ),
        _ => error.to_string(),
    }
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
        Problem::BadClipPath { .. } | Problem::BadClips(_) => (Kind::Animation, Some("file")),
        Problem::BadMove { kind, field, .. } | Problem::MissingMove { kind, field, .. } => {
            (*kind, Some(*field))
        }
        Problem::GesturesWithoutLocomotion => (Kind::Gestures, None),
        Problem::PlayerViewWithoutCamera
        | Problem::PlayerViewWithoutWalker
        | Problem::PlayerViewWithAttach => (Kind::PlayerView, None),
        Problem::LocomotionWithoutModel
        | Problem::LocomotionWithoutWalker
        | Problem::LocomotionWithAnimation => (Kind::Locomotion, None),
        Problem::AttachWithoutModel => (Kind::Attach, None),
        Problem::MissingBone { .. } => (Kind::Attach, Some("bone")),
        Problem::SpotAngles { .. } => (Kind::SpotLight, Some("inner_angle")),
        Problem::MissingClip { .. } => (Kind::Animation, Some("clip")),
        Problem::MeshColliderWithoutModel | Problem::MovingMeshCollider { .. } => {
            (Kind::MeshCollider, None)
        }
        Problem::TwoMovers { body, .. }
        | Problem::BodyWithoutCollider { body }
        | Problem::OnlySensors { body } => (*body, None),
        Problem::WalkerWithBody { walker, .. } => (*walker, None),
        Problem::ShortWalker { walker, .. } => (*walker, Some("height")),
        Problem::TiltedWalker
        | Problem::TiltedWalker2d
        | Problem::TurnedCamera2d
        | Problem::TurnedOutOf2d { above: None, .. }
        | Problem::CameraRoll
        | Problem::CameraPitch { .. } => (Kind::Transform, Some("rotation")),
        Problem::TurnedOutOf2d { kind, .. } | Problem::FlatScene { kind, .. } => (*kind, None),
        Problem::NotWhole { kind, field, .. } => (*kind, Some(*field)),
        Problem::BadImagePath { .. } | Problem::BadImage(_) => (Kind::Sprite, Some("image")),
        Problem::NoSuchFrame { kind, field, .. } => (*kind, Some(*field)),
        Problem::HingeWithoutBody => (Kind::Hinge2d, None),
        Problem::AnimationWithoutSprite => (Kind::SpriteAnimation, None),
        Problem::BadMaterialPath { field, .. } => (Kind::Surface, Some(*field)),
        Problem::BadMaterial(_) => (Kind::Surface, Some("path")),
        Problem::SurfaceOfNothing => (Kind::Surface, None),
        Problem::PartsWithoutModel | Problem::MissingPart { .. } => (Kind::Surface, Some("parts")),
        _ => return None,
    })
}

/// One per line.
pub fn errors(language: Language, errors: &SceneErrors) -> String {
    let lines = errors.0.iter().map(|found| error(language, found));
    lines.collect::<Vec<String>>().join("\n")
}

/// The problem and where it is.
pub fn error(language: Language, error: &SceneError) -> String {
    let mut place = Vec::new();
    if let Some(file) = &error.file {
        place.push(file.display().to_string());
    }
    if let Some(line) = error.line {
        place.push(say!(language, "line {line}", "linha {line}"));
        if let Some(column) = error.column {
            place.push(say!(language, "column {column}", "coluna {column}"));
        }
    }
    let mut said = place.join(", ");
    if !said.is_empty() {
        said.push_str(": ");
    }
    if let Some(entity) = &error.entity {
        let entity = say!(language, "entity \"{entity}\": ", "entidade \"{entity}\": ");
        said.push_str(&entity);
    }
    said + &problem(language, &error.problem)
}

/// The cause and how to fix it. What is about the text of a file has the
/// technical names, which are the ones that it has.
pub fn problem(language: Language, problem: &Problem) -> String {
    let name = |kind: &ComponentKind| component(language, kind.name());
    let at = |kind: ComponentKind, field: &str| place(language, kind, field);
    let fixed = |text: Text| text.get(language).to_owned();
    match problem {
        Problem::Syntax(detail) => say!(
            language,
            "the text is not written as RON. Correct the syntax at this position. Detail: \
             {detail}",
            "o texto não está escrito como RON. Corrija a sintaxe nesta posição. Detalhe: \
             {detail}",
        ),
        Problem::UnsupportedVersion { found, supported } => {
            let fix = if found > supported {
                say!(language, "Update Quilha", "Atualize a Quilha")
            } else {
                say!(
                    language,
                    "Write version: {supported}",
                    "Escreva version: {supported}"
                )
            };
            say!(
                language,
                "the scene is of version {found}, and this Quilha reads version {supported}. {fix}",
                "a cena é da versão {found}, e esta Quilha lê a versão {supported}. {fix}",
            )
        }
        Problem::UnknownComponent { name, known } => {
            let known = known.join(", ");
            say!(
                language,
                "the component \"{name}\" does not exist. Use one of these: {known}",
                "o componente \"{name}\" não existe. Use um destes: {known}",
            )
        }
        Problem::UnknownField {
            owner,
            field,
            known,
        } => {
            let known = known.join(", ");
            say!(
                language,
                "{owner} has no field \"{field}\". Use one of these: {known}",
                "{owner} não tem o campo \"{field}\". Use um destes: {known}",
            )
        }
        Problem::UnknownValue { owner, name, known } => {
            let known = known.join(", ");
            say!(
                language,
                "\"{name}\" is not a value of {owner}. Use one of these: {known}",
                "\"{name}\" não é um valor de {owner}. Use um destes: {known}",
            )
        }
        Problem::InvalidId { id } => say!(
            language,
            "\"{id}\" cannot be an id. Use lowercase letters without accents, digits and single \
             hyphens, such as \"red-lamp\"",
            "\"{id}\" não serve como id. Use letras minúsculas sem acento, números e hifens \
             simples, como \"red-lamp\"",
        ),
        Problem::DuplicateId { id, first_line } => {
            let place = first_line.map_or_else(String::new, |line| {
                say!(language, ", at line {line}", ", na linha {line}")
            });
            say!(
                language,
                "the id \"{id}\" is already used{place}. Give one of the entities another id",
                "o id \"{id}\" já é usado{place}. Dê outro id a uma das entidades",
            )
        }
        Problem::TooLong { what, length, max } => {
            let what = match *what {
                "name" => text("name", "nome").get(language),
                "parent" => text("id of the parent", "id do pai").get(language),
                other => other,
            };
            say!(
                language,
                "the {what} has {length} characters. Use at most {max}",
                "o {what} tem {length} caracteres. Use no máximo {max}",
            )
        }
        Problem::LongField {
            kind,
            field,
            length,
            max,
        } => {
            let at = at(*kind, field);
            say!(
                language,
                "{at} has {length} characters. Use at most {max}",
                "{at} tem {length} caracteres. Use no máximo {max}",
            )
        }
        Problem::InvalidName => fixed(text(
            "the name is blank or has control characters. Give a name with visible text",
            "o nome está em branco ou tem caracteres de controle. Dê um nome com texto visível",
        )),
        Problem::MissingParent { parent, suggestion } => {
            let fix = or_else(
                language,
                suggestion,
                text(
                    "Choose an entity that exists, or leave it without a parent",
                    "Escolha uma entidade que exista, ou deixe-a sem pai",
                ),
            );
            say!(
                language,
                "the parent \"{parent}\" does not exist. {fix}",
                "o pai \"{parent}\" não existe. {fix}",
            )
        }
        Problem::Cycle { chain } => {
            let chain = chain.join(" -> ");
            say!(
                language,
                "an entity would be below itself: {chain}. Choose another parent for one of them",
                "uma entidade ficaria abaixo dela mesma: {chain}. Escolha outro pai para uma \
                 delas",
            )
        }
        Problem::DuplicateComponent { kind } => {
            let name = name(kind);
            say!(
                language,
                "the component \"{name}\" appears more than once. Keep only one",
                "o componente \"{name}\" aparece mais de uma vez. Deixe só um",
            )
        }
        Problem::SecondOfKind { kind, first } => {
            let name = name(kind);
            say!(
                language,
                "a scene has at most one component \"{name}\", and \"{first}\" already has it. \
                 Remove one of the two",
                "uma cena tem no máximo um componente \"{name}\", e \"{first}\" já o tem. Remova \
                 um dos dois",
            )
        }
        Problem::TooMany { kind, max } => {
            let name = name(kind);
            say!(
                language,
                "a scene has at most {max} components \"{name}\". Remove one of them",
                "uma cena tem no máximo {max} componentes \"{name}\". Remova um deles",
            )
        }
        Problem::NotFinite { kind, field, value } => {
            let at = at(*kind, field);
            say!(
                language,
                "{at} is {value}. Use a finite number",
                "{at} é {value}. Use um número finito",
            )
        }
        Problem::OutOfRange {
            kind,
            field,
            value,
            min,
            max,
        } => {
            let at = at(*kind, field);
            say!(
                language,
                "{at} is {value}. Use a value from {min} to {max}",
                "{at} é {value}. Use um valor de {min} a {max}",
            )
        }
        Problem::BadDirection => fixed(text(
            "the Direction of the Sun is zero, too small or too large to point anywhere. Point it \
             the way the light travels, such as 0, -1, 0",
            "a Direção do Sol é zero, pequena demais ou grande demais para apontar para algum \
             lugar. Aponte-a para onde a luz viaja, como 0, -1, 0",
        )),
        Problem::BadModelPath { path } => say!(
            language,
            "the File of the Model is {path:?}. Use a .gltf or .glb file, from the folder of the \
             scene and written with /, such as \"models/boat.glb\"",
            "o Arquivo do Modelo é {path:?}. Use um arquivo .gltf ou .glb, a partir da pasta da \
             cena e escrito com /, como \"models/boat.glb\"",
        ),
        Problem::BadClipPath { path } => say!(
            language,
            "the File of the Animation is {path:?}. Use a .clip file, from the folder of the scene \
             and written with /, such as \"moves/walk.clip\". The import command of Quilha makes \
             them from FBX and GLB",
            "o Arquivo da Animação é {path:?}. Use um arquivo .clip, a partir da pasta da cena e \
             escrito com /, como \"moves/walk.clip\". O comando de importar da Quilha os faz a \
             partir de FBX e GLB",
        ),
        Problem::BadClips(detail) => say!(
            language,
            "could not use the animation. Correct the file or choose another. Detail: {detail}",
            "não foi possível usar a animação. Corrija o arquivo ou escolha outro. Detalhe: \
             {detail}",
        ),
        Problem::BadMove { kind, field, path } => {
            let place = at(*kind, field);
            say!(
                language,
                "{place} is {path:?}. Use a .clip file, from the folder of the scene and written \
                 with /, such as \"moves/walk.clip\", or the name of a clip of the model",
                "{place} é {path:?}. Use um arquivo .clip, a partir da pasta da cena e escrito com \
                 /, como \"moves/walk.clip\", ou o nome de um clipe do modelo",
            )
        }
        Problem::MissingMove {
            kind,
            field,
            clip,
            path,
            known,
        } => {
            let place = at(*kind, field);
            let fix = if known.is_empty() {
                say!(
                    language,
                    "There are none there: choose a .clip file",
                    "Não há nenhum lá: escolha um arquivo .clip"
                )
            } else {
                let known = known.join(", ");
                say!(
                    language,
                    "Use one of these: {known}",
                    "Use um destes: {known}"
                )
            };
            say!(
                language,
                "{place} is {clip:?}, a clip that {path:?} does not have. {fix}",
                "{place} é {clip:?}, um clipe que não existe em {path:?}. {fix}",
            )
        }
        Problem::LocomotionWithoutModel => fixed(text(
            "the Movement clips move the Model of the same entity, and there is none. Add a Model \
             with a skeleton first",
            "o Movimento anima o Modelo da mesma entidade, e não há um. Acrescente antes um Modelo \
             com esqueleto",
        )),
        Problem::LocomotionWithoutWalker => fixed(text(
            "the Movement clips follow a Character, and there is none here or above. Add a \
             Character, or put the entity below the one that has it",
            "o Movimento acompanha um Personagem, e não há um aqui nem acima. Acrescente um \
             Personagem, ou ponha a entidade abaixo da que o tem",
        )),
        Problem::LocomotionWithAnimation => fixed(text(
            "the Animation and the Movement clips would both move the Model of the entity. Remove \
             one of the two",
            "a Animação e o Movimento moveriam o mesmo Modelo. Remova um dos dois",
        )),
        Problem::GesturesWithoutLocomotion => fixed(text(
            "the Mouse gestures are made by the body of the Movement clips of the same entity, and \
             there are none. Add Movement clips first",
            "os Gestos do mouse são feitos pelo corpo do Movimento da mesma entidade, e não há um. \
             Acrescente antes um Movimento",
        )),
        Problem::PlayerViewWithoutCamera => fixed(text(
            "the Player's view moves the Camera of the same entity, and there is none. Add a \
             Camera, or put it on the entity that has the Camera",
            "a Visão do jogador move a Câmera da mesma entidade, e não há uma. Acrescente uma \
             Câmera, ou ponha a visão na entidade que tem a Câmera",
        )),
        Problem::PlayerViewWithoutWalker => fixed(text(
            "the Player's view follows the Character of its parent, which has none. Put the entity \
             of the Camera directly below the one that has the Character",
            "a Visão do jogador acompanha o Personagem do pai, que não tem um. Ponha a entidade da \
             Câmera logo abaixo da que tem o Personagem",
        )),
        Problem::PlayerViewWithAttach => fixed(text(
            "the Player's view and Held by a bone would both place the Camera. Remove one of the two",
            "a Visão do jogador e Preso a um osso poriam a mesma Câmera no lugar. Remova um dos dois",
        )),
        Problem::AttachWithoutModel => fixed(text(
            "it is held by a bone of the Model of its parent, which has none. Put it directly below \
             the entity with the Model, or remove Held by a bone",
            "ela se prende a um osso do Modelo do pai, que não tem um. Ponha-a logo abaixo da \
             entidade com o Modelo, ou remova Preso a um osso",
        )),
        Problem::MissingBone { bone, path, known } => {
            let fix = if known.is_empty() {
                say!(
                    language,
                    "It has no skeleton: use a model that has one",
                    "Ele não tem esqueleto: use um modelo que tenha"
                )
            } else {
                let known = known.join(", ");
                say!(
                    language,
                    "Use one of these: {known}",
                    "Use um destes: {known}"
                )
            };
            say!(
                language,
                "the Bone is {bone:?}, which the skeleton of {path:?} does not have. {fix}",
                "o Osso é {bone:?}, que não existe no esqueleto de {path:?}. {fix}",
            )
        }
        Problem::SpotAngles { inner, outer } => say!(
            language,
            "the Inner angle of the Spot light is {inner} degrees, wider than the Outer angle \
             ({outer}). Make the Inner angle at most as wide as the Outer angle",
            "o Ângulo interno do Refletor é de {inner} graus, maior que o Ângulo externo \
             ({outer}). Deixe o Ângulo interno no máximo igual ao Ângulo externo",
        ),
        Problem::BadModel(detail) => say!(
            language,
            "could not use the model. Correct the file or choose another. Detail: {detail}",
            "não foi possível usar o modelo. Corrija o arquivo ou escolha outro. Detalhe: \
             {detail}",
        ),
        Problem::MissingClip { clip, path, known } if known.is_empty() => say!(
            language,
            "the Clip of the Animation is {clip:?}, but {path:?} has no clips. Leave the Clip \
             empty, or export the model with them",
            "o Clipe da Animação é {clip:?}, mas {path:?} não tem clipes. Deixe o Clipe vazio, ou \
             exporte o modelo com eles",
        ),
        Problem::MissingClip { clip, path, known } => {
            let known = known.join(", ");
            say!(
                language,
                "the Clip of the Animation is {clip:?}, which {path:?} does not have. Use one of \
                 these: {known}",
                "o Clipe da Animação é {clip:?}, que não existe em {path:?}. Use um destes: \
                 {known}",
            )
        }
        Problem::OutsideProject(detail) => outside(language, detail),
        Problem::BadBox(detail) => bad_box(language, detail),
        Problem::MeshColliderWithoutModel => fixed(text(
            "a Mesh collider uses the triangles of the Model of the same entity, and there is \
             none. Add a Model, or use a Box, Ball or Cylinder collider",
            "um Colisor de malha usa os triângulos do Modelo da mesma entidade, e não há um. \
             Acrescente um Modelo, ou use um Colisor de caixa, de esfera ou de cilindro",
        )),
        Problem::MovingMeshCollider { body } => say!(
            language,
            "a Mesh collider is for what does not move, and \"{body}\" has a Dynamic Physics \
             body. Use a Box, Ball or Cylinder collider, or change that body",
            "um Colisor de malha é para o que não se move, e \"{body}\" tem um Corpo físico \
             Dinâmico. Use um Colisor de caixa, de esfera ou de cilindro, ou mude esse corpo",
        ),
        // In 3D there are more colliders to choose from.
        Problem::BodyWithoutCollider {
            body: ComponentKind::Body2d,
        } => fixed(text(
            "a 2D physics body that moves needs a collider, in it or below it. Add a 2D box or \
             2D ball collider before the 2D physics body",
            "um Corpo físico 2D que se move precisa de um colisor, nele ou abaixo dele. \
             Acrescente um Colisor de caixa 2D ou de bola 2D antes do Corpo físico 2D",
        )),
        Problem::NotWhole { kind, field, value } => {
            let at = at(*kind, field);
            say!(
                language,
                "{at} is {value}. Use a whole number",
                "{at} é {value}. Use um número inteiro",
            )
        }
        Problem::NoSuchFrame {
            kind,
            field,
            last,
            frames,
        } => {
            let at = at(*kind, field);
            say!(
                language,
                "{at} reaches frame {last}, but the image of the Sprite has {frames}, counted from \
                 0. Lower it, or raise the Columns or the Rows",
                "{at} chega ao quadro {last}, mas a imagem do Sprite tem {frames}, contando de 0. \
                 Diminua, ou aumente as Colunas ou as Linhas",
            )
        }
        Problem::BadImagePath { path } => say!(
            language,
            "the Image of the Sprite is {path:?}. Use a .png file, from the folder of the scene \
             and written with /, such as \"images/ball.png\"",
            "a Imagem do Sprite é {path:?}. Use um arquivo .png, a partir da pasta da cena e \
             escrito com /, como \"images/ball.png\"",
        ),
        Problem::BadImage(detail) => say!(
            language,
            "could not use the image. Correct the file or choose another. Detail: {detail}",
            "não foi possível usar a imagem. Corrija o arquivo ou escolha outro. Detalhe: \
             {detail}",
        ),
        Problem::FlatScene { kind, camera } => {
            let kind = component(language, kind.name());
            say!(
                language,
                "{kind} does nothing in a 2D scene. Remove it, or replace the 2D camera of \
                 \"{camera}\" with a Camera",
                "{kind} não faz nada em uma cena 2D. Remova, ou troque a Câmera 2D de \
                 \"{camera}\" por uma Câmera",
            )
        }
        Problem::Mixed2d3d => fixed(text(
            "this mixes 2D and 3D physics, in the entity or with those above it. Use only one of \
             them",
            "isto mistura física 2D e 3D, na entidade ou com as que estão acima. Use só uma delas",
        )),
        Problem::TurnedOutOf2d { kind, above } => {
            let kind = component(language, kind.name());
            match above {
                None => say!(
                    language,
                    "{kind} only turns around Z. Set the X and Y of the Rotation to 0",
                    "{kind} só gira em torno de Z. Deixe em 0 o X e o Y da Rotação",
                ),
                Some(id) => say!(
                    language,
                    "{kind} only turns around Z. Set the X and Y of the Rotation of \"{id}\", \
                     which is above it, to 0",
                    "{kind} só gira em torno de Z. Deixe em 0 o X e o Y da Rotação de \"{id}\", \
                     que está acima",
                ),
            }
        }
        Problem::TurnedCamera2d => fixed(text(
            "a 2D camera looks straight ahead. Set the Rotation to 0",
            "uma Câmera 2D olha de frente. Deixe a Rotação em 0",
        )),
        Problem::TiltedWalker2d => fixed(text(
            "a 2D character stands upright. Set the Rotation to 0",
            "um Personagem 2D fica em pé. Deixe a Rotação em 0",
        )),
        Problem::HingeWithoutBody => fixed(text(
            "a 2D hinge holds a body that turns. Add a Dynamic 2D physics body to the entity",
            "um Eixo 2D prende um corpo que gira. Acrescente à entidade um Corpo físico 2D \
             Dinâmico",
        )),
        Problem::AnimationWithoutSprite => fixed(text(
            "a Sprite animation needs a Sprite in the same entity. Add one",
            "uma Animação de sprite precisa de um Sprite na mesma entidade. Acrescente um",
        )),
        Problem::BadMaterialPath { field, path } => {
            let at = at(ComponentKind::Surface, field);
            say!(
                language,
                "{at} is {path:?}. Use a .material.ron file, from the folder of the scene and \
                 written with /, such as \"materials/bark.material.ron\"",
                "{at} é {path:?}. Use um arquivo .material.ron, a partir da pasta da cena e \
                 escrito com /, como \"materials/bark.material.ron\"",
            )
        }
        Problem::BadMaterial(detail) => say!(
            language,
            "could not use the material. Correct the file or choose another. Detail: {detail}",
            "não foi possível usar o material. Corrija o arquivo ou escolha outro. Detalhe: \
             {detail}",
        ),
        Problem::SurfaceOfNothing => fixed(text(
            "a Surface covers the Shape or the Model of the same entity, and there is none. Add \
             one",
            "uma Superfície cobre a Forma ou o Modelo da mesma entidade, e não há nenhum. \
             Acrescente um",
        )),
        Problem::PartsWithoutModel => fixed(text(
            "only a Model has parts, and there is none in this entity. Add a Model, or choose the \
             Material of the Surface",
            "só um Modelo tem partes, e não há um nesta entidade. Acrescente um Modelo, ou \
             escolha o Material da Superfície",
        )),
        Problem::MissingPart { part, path, known } => {
            let known = known.join(", ");
            say!(
                language,
                "the Surface has a material for the part {part:?}, which {path:?} does not have. \
                 The parts are: {known}",
                "a Superfície tem um material para a parte {part:?}, que não existe em {path:?}. \
                 As partes são: {known}",
            )
        }
        Problem::TwoMovers { body: _, mover } => say!(
            language,
            "this Dynamic Physics body is below \"{mover}\", which moves by itself, and both \
             would decide where it is. Take it out of \"{mover}\", or remove one of the two",
            "este Corpo físico Dinâmico está abaixo de \"{mover}\", que se move sozinho, e os \
             dois disputariam a posição. Tire-o de \"{mover}\", ou remova um dos dois",
        ),
        Problem::BodyWithoutCollider { .. } => fixed(text(
            "a Physics body that moves needs a collider, in it or below it. Add a Box, Ball or \
             Cylinder collider before the Physics body",
            "um Corpo físico que se move precisa de um colisor, nele ou abaixo dele. Acrescente \
             um Colisor de caixa, de esfera ou de cilindro antes do Corpo físico",
        )),
        Problem::OnlySensors { .. } => fixed(text(
            "this Dynamic Physics body only has sensors, and would fall through everything. Turn \
             Sensor off in one of its colliders, or add another",
            "este Corpo físico Dinâmico só tem sensores, e cairia através de tudo. Desligue \
             Sensor em um dos colisores, ou acrescente outro",
        )),
        Problem::WalkerWithBody { .. } => fixed(text(
            "the Character already moves the entity. Remove the Physics body or the Character",
            "o Personagem já move a entidade. Remova o Corpo físico ou o Personagem",
        )),
        Problem::TiltedWalker => fixed(text(
            "a Character stands upright. Set the X and Z of the Rotation to 0",
            "um Personagem fica em pé. Deixe em 0 o X e o Z da Rotação",
        )),
        Problem::ShortWalker { height, radius, .. } => {
            let least = 2.0 * radius;
            say!(
                language,
                "the Height of the Character is {height}, less than twice its Radius of {radius}. \
                 Use a height of at least {least}, or a smaller radius",
                "a Altura do Personagem é {height}, menos que o dobro do Raio de {radius}. Use \
                 uma altura de pelo menos {least}, ou um raio menor",
            )
        }
        Problem::CameraRoll => fixed(text(
            "a camera does not roll. Set the Z of the Rotation to 0",
            "uma câmera não rola. Deixe em 0 o Z da Rotação",
        )),
        Problem::CameraPitch { pitch } => say!(
            language,
            "the camera is tilted by {pitch} degrees. Set the X of the Rotation from -90 to 90",
            "a câmera está inclinada em {pitch} graus. Deixe o X da Rotação entre -90 e 90",
        ),
        Problem::WrongForm { form } => say!(
            language,
            "the command is in the wrong form. Write {form}",
            "o comando está na forma errada. Escreva {form}",
        ),
        Problem::TooDeep => fixed(text(
            "the text has too many parentheses or brackets inside of each other. Remove the ones \
             that are left over",
            "o texto tem parênteses ou colchetes demais, uns dentro dos outros. Remova os que \
             sobram",
        )),
        Problem::UnknownEntity { id, suggestion } => {
            let fix = or_else(
                language,
                suggestion,
                text("Choose one in the hierarchy", "Escolha uma na hierarquia"),
            );
            say!(
                language,
                "no entity has the id \"{id}\". {fix}",
                "nenhuma entidade tem o id \"{id}\". {fix}",
            )
        }
        Problem::MissingComponent { kind } => {
            let name = name(kind);
            say!(
                language,
                "there is no component \"{name}\" to remove. Check the entity and the component",
                "não há um componente \"{name}\" para remover. Confira a entidade e o componente",
            )
        }
        Problem::NothingToUndo => fixed(text(
            "there is nothing to undo. Only what changed since the scene was opened or reloaded \
             can be undone",
            "não há o que desfazer. Só dá para desfazer o que mudou desde que a cena foi aberta \
             ou recarregada",
        )),
        Problem::NothingToRedo => fixed(text(
            "there is nothing to redo. Redo only works right after Undo",
            "não há o que refazer. Refazer só vale logo depois de Desfazer",
        )),
        Problem::UnsavedChanges => fixed(text(
            "there are changes that were not saved. Save or discard them before opening",
            "há mudanças que não foram salvas. Salve ou descarte as mudanças antes de abrir",
        )),
        Problem::NoPath => fixed(text(
            "the scene has no file. Use Save as and give a path",
            "a cena não tem arquivo. Use Salvar como e dê um caminho",
        )),
        Problem::NotRon => fixed(text(
            "the file does not end in .ron. Use a name that does",
            "o arquivo não termina em .ron. Use um nome que termine assim",
        )),
        Problem::ColonInName => fixed(text(
            "the name of a file cannot have ':'. Choose a name without it",
            "o nome de um arquivo não pode ter ':'. Escolha um nome sem ele",
        )),
        Problem::FileExists => fixed(text(
            "there is already a file with that name, and it was not changed. Save again to decide \
             whether to replace it, or use another name",
            "já existe um arquivo com esse nome, e ele não foi alterado. Salve de novo para \
             decidir se quer substituí-lo, ou use outro nome",
        )),
        Problem::ChangedOnDisk => fixed(text(
            "the file changed on disk after it was opened or saved, and was left as it is. Save \
             again to decide what to do",
            "o arquivo mudou no disco depois de aberto ou salvo, e não foi alterado. Salve de \
             novo para decidir o que fazer",
        )),
        Problem::TooLarge { max } => say!(
            language,
            "the file has more than {max} MiB, the most for a scene. Check that it is a scene",
            "o arquivo tem mais de {max} MiB, o máximo para uma cena. Confira se é mesmo uma cena",
        ),
        Problem::TooLargeToSave { max } => say!(
            language,
            "the scene has more than {max} MiB as text, and a file like that would not open \
             again. Nothing was written. Delete what is not needed or split it into more scenes",
            "a cena passa de {max} MiB em texto, e um arquivo assim não abriria de novo. Nada foi \
             gravado. Apague o que não for preciso ou divida em mais cenas",
        ),
        Problem::CannotKeepPlace => fixed(text(
            "the entity cannot stay in the same place below that parent: an uneven scale above a \
             rotation would skew it, and the Transform cannot do that. Make the Scale of the \
             parents even, or change the parent without Keep in place",
            "a entidade não pode ficar no mesmo lugar abaixo desse pai: uma escala desigual acima \
             de um giro a entortaria, e a Transformação não faz isso. Deixe uniforme a Escala dos \
             pais, ou troque de pai sem Manter no lugar",
        )),
        Problem::CannotKeepScale { value, min, max } => say!(
            language,
            "to stay in the same place below that parent, undoing its scale, the entity would \
             need a Scale of {value}, and the limits are {min} and {max}. Make the Scale of the \
             parents closer to 1, or change the parent without Keep in place",
            "para ficar no mesmo lugar abaixo desse pai, desfazendo a escala dele, a entidade \
             precisaria de uma Escala de {value}, e os limites são {min} e {max}. Deixe a Escala \
             dos pais mais perto de 1, ou troque de pai sem Manter no lugar",
        ),
        Problem::NoFields { kind } => {
            let name = name(kind);
            say!(
                language,
                "\"{name}\" is a choice and has no fields. Choose one of its options",
                "\"{name}\" é uma escolha e não tem campos. Escolha uma das opções",
            )
        }
        Problem::NoVariants { kind } => {
            let name = name(kind);
            say!(
                language,
                "\"{name}\" has fields, and not options. Change one of its fields",
                "\"{name}\" tem campos, e não opções. Mude um dos campos",
            )
        }
        Problem::WrongType {
            kind,
            field,
            expected,
        } => {
            let at = at(*kind, field);
            let expected = match *expected {
                "number" => text("a number", "um número").get(language),
                "boolean" => text("yes or no", "sim ou não").get(language),
                "vec3" => {
                    text("a group of three numbers", "um grupo de três números").get(language)
                }
                "string" => text("a text", "um texto").get(language),
                other => other,
            };
            say!(
                language,
                "{at} is {expected}. Give a value of that type",
                "{at} é {expected}. Dê um valor desse tipo",
            )
        }
        Problem::SaveNotLast => fixed(text(
            "Save is not the last command of the list. Move it to the end",
            "Save não é o último comando da lista. Passe-o para o fim",
        )),
        Problem::Io { action, message } => {
            let action = match *action {
                "read" => text("read", "ler").get(language),
                "write" => text("write", "gravar").get(language),
                "serialize" => text("make the text for", "montar o texto para").get(language),
                other => other,
            };
            say!(
                language,
                "could not {action} the file: {message}. Check that the file and the folder exist \
                 and that you have access to them",
                "não foi possível {action} o arquivo: {message}. Confira se o arquivo e a pasta \
                 existem e se você tem acesso a eles",
            )
        }
    }
}

fn or_else(language: Language, suggestion: &Option<String>, otherwise: Text) -> String {
    match suggestion {
        Some(found) => say!(
            language,
            "Did you mean \"{found}\"?",
            "Você quis dizer \"{found}\"?"
        ),
        None => otherwise.get(language).to_owned(),
    }
}

/// Why a path was refused.
pub fn project_error(language: Language, error: &ProjectError) -> String {
    match error {
        ProjectError::Open(cause) => say!(
            language,
            "Could not open the folder of the project: {cause}. Give the path of a folder that \
             exists",
            "Não foi possível abrir a pasta do projeto: {cause}. Dê o caminho de uma pasta que \
             exista",
        ),
        ProjectError::Refused { path, reason } => match known_reason(reason) {
            Some((_, reason)) => format!("{path:?} {}", reason.get(language)),
            None => format!("{path:?} {reason}"),
        },
    }
}

/// How each reason of [`ProjectError`] starts, and all of it as told here.
const REASONS: [(&str, Text); 22] = [
    (
        "does not end in .material.ron",
        text(
            "does not end in .material.ron. Use a name that does",
            "não termina em .material.ron. Use um nome que termine assim",
        ),
    ),
    (
        "is not a material",
        text(
            "is not a material. Use a .material.ron file",
            "não é um material. Use um arquivo .material.ron",
        ),
    ),
    (
        "is not an image",
        text(
            "is not an image. Use a .png file",
            "não é uma imagem. Use um arquivo .png",
        ),
    ),
    (
        "leads out of the project folder",
        text(
            "leads out of the project folder. Copy the file into the project and use the copy",
            "leva para fora da pasta do projeto. Copie o arquivo para o projeto e use a cópia",
        ),
    ),
    (
        "goes through a link to a network share",
        text(
            "goes through a link to a network share. Copy the file into the project",
            "passa por um atalho para uma pasta da rede. Copie o arquivo para o projeto",
        ),
    ),
    (
        "goes through a link that leads nowhere",
        text(
            "goes through a link that leads nowhere. Remove the link or bring back what it leads to",
            "passa por um atalho que não leva a lugar nenhum. Remova o atalho ou recupere o destino",
        ),
    ),
    (
        "is not relative",
        text(
            "is not relative. Write the path from the folder of the project, such as \
         \"scenes/room.ron\"",
            "não é relativo. Escreva o caminho a partir da pasta do projeto, como \"cenas/sala.ron\"",
        ),
    ),
    (
        "names a file or folder that starts with a dot",
        text(
            "names a file or folder that starts with a dot, and the editor leaves those alone. Use \
         another name",
            "tem um nome que começa com ponto, e nesses o editor não mexe. Use outro nome",
        ),
    ),
    (
        "is not a file",
        text(
            "is not a file. Give the name of a file",
            "não é um arquivo. Dê o nome de um arquivo",
        ),
    ),
    (
        "does not exist",
        text(
            "does not exist. Check the name in the list of files of the project",
            "não existe. Confira o nome na lista de arquivos do projeto",
        ),
    ),
    (
        "does not end in .ron",
        text(
            "does not end in .ron. Use a name that does",
            "não termina em .ron. Use um nome que termine assim",
        ),
    ),
    (
        "is not a model",
        text(
            "is not a model. Use a .gltf or .glb file",
            "não é um modelo. Use um arquivo .gltf ou .glb",
        ),
    ),
    (
        "is a scene outside the project",
        text(
            "is a scene outside the project. Save it inside the project first",
            "é uma cena fora do projeto. Salve-a dentro dele antes",
        ),
    ),
    (
        "has a file where a folder is needed",
        text(
            "has a file where a folder is needed. Use another folder",
            "tem um arquivo onde deveria haver uma pasta. Use outra pasta",
        ),
    ),
    (
        "cannot be checked",
        text(
            "cannot be checked. See the name and the permissions",
            "não pôde ser conferido. Veja o nome e as permissões",
        ),
    ),
    (
        "is empty",
        text(
            "is empty. Give the name of a file",
            "está vazio. Dê o nome de um arquivo",
        ),
    ),
    (
        "has control characters",
        text(
            "has control characters. Remove them",
            "tem caracteres de controle. Remova-os",
        ),
    ),
    (
        "has one of",
        text(
            "has one of these characters: : < > \" | ? *. Write a relative path without them",
            "tem um destes caracteres: : < > \" | ? *. Escreva um caminho relativo sem eles",
        ),
    ),
    (
        "has an empty part",
        text(
            "has an empty part. Separate the folders with a single /",
            "tem uma parte vazia. Separe as pastas com uma só /",
        ),
    ),
    (
        "uses \"..\"",
        text(
            "uses \"..\". Write the path from the folder of the project",
            "usa \"..\". Escreva o caminho a partir da pasta do projeto",
        ),
    ),
    (
        "has a part that ends in a dot or a space",
        text(
            "has a part that ends in a dot or a space. Remove it",
            "tem uma parte que termina em ponto ou espaço. Remova-o",
        ),
    ),
    (
        "uses a device name",
        text(
            "uses a device name that Windows keeps, such as CON or NUL. Use another name",
            "usa um nome reservado pelo Windows, como CON ou NUL. Use outro nome",
        ),
    ),
];

/// Where a reason starts in a text that ends with it, and how it is told.
fn known_reason(text: &str) -> Option<(usize, Text)> {
    REASONS
        .iter()
        .find_map(|&(start, reason)| Some((text.rfind(start)?, reason)))
}

fn outside(language: Language, detail: &str) -> String {
    let Some((at, reason)) = known_reason(detail) else {
        return detail.to_owned();
    };
    let reason = reason.get(language);
    // What it is about: `the model "a.gltf" refers to "b.bin", which`.
    let what = detail[..at].trim_end();
    let split = || {
        let rest = what.strip_prefix("the model ")?;
        rest.strip_suffix(", which")?.split_once(" refers to ")
    };
    let what = if let Some(name) = what.strip_prefix("the light file ") {
        say!(language, "the light file {name}", "o arquivo de luz {name}")
    } else if what == "the scene file" {
        say!(language, "the file of the scene", "o arquivo da cena")
    } else if let Some((model, file)) = split() {
        say!(
            language,
            "the model {model} uses the file {file}, which",
            "o modelo {model} usa o arquivo {file}, que"
        )
    } else if let Some(name) = what.strip_prefix("Model.path ") {
        say!(
            language,
            "the File of the Model, {name},",
            "o Arquivo do Modelo, {name},"
        )
    } else {
        what.to_owned()
    };
    format!("{what} {reason}")
}

/// The numbers of the message are taken from it.
fn bad_box(language: Language, detail: &str) -> String {
    let detail = detail
        .strip_prefix("cannot bake the light: ")
        .unwrap_or(detail);
    let fix = if detail.contains("is taken at") {
        say!(
            language,
            "the picture of the Reflection probe is taken outside of the box. Make the Offset \
             smaller",
            "a imagem da Sonda de reflexo é tirada fora da caixa. Diminua o Deslocamento",
        )
    } else if detail.contains("probes, more than") {
        let spacing = detail
            .split_once("a spacing of ")
            .and_then(|(_, rest)| rest.split_once(" meters"));
        match spacing {
            Some((spacing, _)) => say!(
                language,
                "the Light volume needs too many probes. Make the box smaller or use a Spacing of \
                 {spacing} meters",
                "o Volume de luz precisa de sondas demais. Diminua a caixa ou use um Espaçamento \
                 de {spacing} metros",
            ),
            None => say!(
                language,
                "the Light volume needs too many probes. Make the box smaller",
                "o Volume de luz precisa de sondas demais. Diminua a caixa",
            ),
        }
    } else if detail.contains("Give each of its sides") {
        say!(
            language,
            "the box is flat or has no valid size. Give more than 0 meters to each side",
            "a caixa está achatada ou não tem um tamanho válido. Dê mais de 0 metros a cada lado",
        )
    } else {
        return say!(
            language,
            "the light of this box cannot be baked. Detail: {detail}",
            "a luz desta caixa não pode ser calculada. Detalhe: {detail}",
        );
    };
    say!(
        language,
        "the light of this box cannot be baked: {fix}",
        "a luz desta caixa não pode ser calculada: {fix}",
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use quilha_engine::Project;
    use quilha_engine::scene::{Document, check_boxes};

    use super::*;

    const PT: Language = Language::Portuguese;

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
            Problem::BadClipPath { path: text() },
            Problem::BadClips("walk.clip: something".to_owned()),
            Problem::BadMove {
                kind: ComponentKind::Locomotion,
                field: "walk",
                path: text(),
            },
            Problem::MissingMove {
                kind: ComponentKind::Gestures,
                field: "attack",
                clip: text(),
                path: text(),
                known: vec![text()],
            },
            Problem::MissingMove {
                kind: ComponentKind::Locomotion,
                field: "run",
                clip: text(),
                path: text(),
                known: Vec::new(),
            },
            Problem::LocomotionWithoutModel,
            Problem::LocomotionWithoutWalker,
            Problem::LocomotionWithAnimation,
            Problem::GesturesWithoutLocomotion,
            Problem::PlayerViewWithoutCamera,
            Problem::PlayerViewWithoutWalker,
            Problem::PlayerViewWithAttach,
            Problem::AttachWithoutModel,
            Problem::MissingBone {
                bone: text(),
                path: text(),
                known: vec![text()],
            },
            Problem::MissingBone {
                bone: text(),
                path: text(),
                known: Vec::new(),
            },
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
            Problem::TwoMovers {
                body: ComponentKind::Body,
                mover: text(),
            },
            Problem::BodyWithoutCollider {
                body: ComponentKind::Body,
            },
            Problem::BodyWithoutCollider {
                body: ComponentKind::Body2d,
            },
            Problem::OnlySensors {
                body: ComponentKind::Body,
            },
            Problem::WalkerWithBody {
                walker: kind,
                body: ComponentKind::Body,
            },
            Problem::TiltedWalker,
            Problem::NotWhole {
                kind: ComponentKind::Sprite,
                field: "columns",
                value: 1.5,
            },
            Problem::NoSuchFrame {
                kind,
                field: "frame",
                last: 8,
                frames: 8,
            },
            Problem::BadImagePath { path: text() },
            Problem::BadImage("ball.png: not a PNG".to_owned()),
            Problem::FlatScene {
                kind,
                camera: text(),
            },
            Problem::Mixed2d3d,
            Problem::TurnedOutOf2d {
                kind: ComponentKind::Body2d,
                above: None,
            },
            Problem::TurnedOutOf2d {
                kind: ComponentKind::Body2d,
                above: some(),
            },
            Problem::TurnedCamera2d,
            Problem::TiltedWalker2d,
            Problem::HingeWithoutBody,
            Problem::AnimationWithoutSprite,
            Problem::BadMaterialPath {
                field: "path",
                path: text(),
            },
            Problem::BadMaterial("oak.material.ron: something".to_owned()),
            Problem::SurfaceOfNothing,
            Problem::PartsWithoutModel,
            Problem::MissingPart {
                part: text(),
                path: text(),
                known: vec![text()],
            },
            Problem::ShortWalker {
                walker: kind,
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
    fn every_problem_is_told_in_both_languages() {
        // The names in the source, so that a new one is not forgotten here.
        let source = include_str!("../../../quilha-engine/src/scene/error.rs");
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
            let english = super::problem(Language::English, &problem);
            let portuguese = super::problem(PT, &problem);
            // The one of the engine would mean that there is none here.
            assert_ne!(portuguese, problem.to_string());
            assert_ne!(portuguese, english);
            for word in [" the ", " is ", " with ", " an ", " and ", "Use a "] {
                assert!(!portuguese.contains(word), "{portuguese}");
            }
            for word in [" o ", " que ", " um ", " uma ", " não ", " e "] {
                assert!(!english.contains(word), "{english}");
            }
            // What is in the way of a command, and not of a button.
            for word in ["overwrite", "discard_changes", "keep_place", "quilha "] {
                assert!(!english.contains(word), "{english}");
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
        for (language, expected) in [
            (
                PT,
                "a.ron, linha 3, coluna 7: entidade \"lamp\": uma câmera",
            ),
            (
                Language::English,
                "a.ron, line 3, column 7: entity \"lamp\": a camera",
            ),
        ] {
            let shown = super::error(language, &error);
            assert!(shown.starts_with(expected), "{shown}");
        }
        assert_eq!(
            field_of(&error.problem),
            Some((ComponentKind::Transform, Some("rotation")))
        );
        let bare = SceneErrors(vec![Problem::NoPath.into(), Problem::NotRon.into()]);
        assert_eq!(errors(PT, &bare).lines().count(), 2);
    }

    #[test]
    fn what_is_new_is_told_as_the_engine_does() {
        let error = ProjectError::Refused {
            path: "a.ron".to_owned(),
            reason: "is something new. Do something".to_owned(),
        };
        assert!(project_error(PT, &error).contains("something new"));
        let new = Problem::OutsideProject("something new".to_owned());
        assert_eq!(problem(PT, &new), "something new");
    }

    /// With the texts of the engine as they are, which these tables depend on.
    #[test]
    fn refused_paths_are_told_in_both_languages() {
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
        let elsewhere = std::env::temp_dir().join("a.ron");
        errors.push(project.model_path(&elsewhere, "a.glb").unwrap_err());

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
            assert!(!project_error(PT, &error).contains(reason.as_str()));
            for language in Language::ALL {
                let told = project_error(language, &error);
                assert!(told.contains(". "), "it does not tell how to fix: {told}");
            }
        }
        let far = super::errors(PT, &far);
        assert!(
            far.contains("o Arquivo do Modelo, \"../a.glb\", leva para fora"),
            "{far}"
        );
        let refers = "the model \"a.gltf\" refers to \"b.bin\", which leads out of the project \
                      folder. Copy the file into the project and refer to the copy";
        assert!(
            outside(PT, refers)
                .starts_with("o modelo \"a.gltf\" usa o arquivo \"b.bin\", que leva")
        );
    }

    #[test]
    fn boxes_that_cannot_be_baked_are_explained() {
        let shown = |components: &str| {
            let text = format!("(version: 1, entities: [(id: \"a\", components: [{components}])])");
            let document = Document::from_ron(&text, Path::new("a.ron")).unwrap();
            errors(PT, &check_boxes(&document).unwrap_err())
        };
        for (components, expected) in [
            (
                "ReflectionProbe(offset: (9.0, 0.0, 0.0))",
                "Diminua o Deslocamento",
            ),
            (
                "Transform(scale: (30.0, 30.0, 30.0)), LightVolume(spacing: 0.25)",
                "ou use um Espaçamento de ",
            ),
        ] {
            let shown = shown(components);
            assert!(shown.contains(expected), "{shown}");
            assert!(!shown.contains("Detalhe"), "{shown}");
        }
    }
}
