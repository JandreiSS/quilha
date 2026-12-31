//! Friendly names of the components, their fields and their choices.
//!
//! The descriptions in English are the ones of the schema. What is not in these
//! tables, such as a component made after them, keeps its technical name.

use quilha_engine::scene::{ComponentKind, ComponentSchema, FieldSchema, VariantSchema};

use super::{Language, Text, fold, label, text};

/// What the tables tell of a component, a field or a choice.
struct Words {
    name: Text,
    /// With the space before it.
    unit: &'static str,
    /// The description in Portuguese.
    about: &'static str,
}

const fn words(english: &'static str, portuguese: &'static str, about: &'static str) -> Words {
    measure(english, portuguese, "", about)
}

const fn measure(
    english: &'static str,
    portuguese: &'static str,
    unit: &'static str,
    about: &'static str,
) -> Words {
    Words {
        name: text(english, portuguese),
        unit,
        about,
    }
}

/// `name` is the technical one, as in all of these.
pub fn component(language: Language, name: &'static str) -> &'static str {
    known_component(name).map_or(name, |words| words.name.get(language))
}

/// `component` is the technical name of the one that has the field.
pub fn field<'a>(language: Language, component: &str, name: &'a str) -> &'a str {
    known_field(component, name).map_or(name, |words| words.name.get(language))
}

/// `component` is the technical name of the one that is this choice.
pub fn variant<'a>(language: Language, component: &str, name: &'a str) -> &'a str {
    known_variant(component, name).map_or(name, |words| words.name.get(language))
}

/// Of a field, with the space before it. Empty if it has none.
pub fn unit(component: &str, name: &str) -> &'static str {
    known_field(component, name).map_or("", |words| words.unit)
}

/// The title of the group that starts at a field, for the ones with many.
pub fn group(component: &str, name: &str) -> Option<Text> {
    Some(match (component, name) {
        ("Camera", "exposure") => text("Picture", "Imagem"),
        ("SpotLight", "inner_angle") => text("Cone", "Cone"),
        (_, "friction") => text("Surface", "Superfície"),
        ("Walker", "speed") => text("Movement", "Movimento"),
        _ => return None,
    })
}

pub fn about_component(language: Language, schema: &ComponentSchema) -> String {
    let known = known_component(schema.name);
    about(language, schema.name, known, &schema.description)
}

pub fn about_field(language: Language, component: &str, schema: &FieldSchema) -> String {
    let known = known_field(component, schema.name);
    about(language, component, known, &schema.description)
}

pub fn about_variant(language: Language, component: &str, schema: &VariantSchema) -> String {
    let known = known_variant(component, schema.name);
    about(language, component, known, &schema.description)
}

fn about(language: Language, component: &str, known: Option<Words>, description: &str) -> String {
    match (language, known) {
        (Language::Portuguese, Some(words)) => words.about.to_owned(),
        _ => plain(component, description),
    }
}

/// Whether a search is for a component, by its name in the interface or in the
/// file.
pub fn finds_component(language: Language, search: &str, name: &'static str) -> bool {
    finds(search, &[component(language, name), name])
}

pub fn finds_field(language: Language, search: &str, component: &str, name: &str) -> bool {
    finds(search, &[field(language, component, name), name])
}

fn finds(search: &str, names: &[&str]) -> bool {
    let search = fold(search.trim());
    names.iter().any(|name| fold(name).contains(&search))
}

/// A description of the schema with the names that the interface shows, in place
/// of the ones of the file.
fn plain(component: &str, description: &str) -> String {
    let parts = description.split('`').enumerate();
    // Every other part was between two marks.
    parts
        .map(|(index, part)| {
            if index % 2 == 0 {
                part.to_owned()
            } else {
                friendly(component, part)
            }
        })
        .collect()
}

fn friendly(component: &str, code: &str) -> String {
    let english = |words: Words| words.name.get(Language::English).to_owned();
    let code = code.trim_end_matches("()");
    if code == "quilha bake" {
        return label::BAKE.get(Language::English).to_owned();
    }
    if let Some((owner, choice)) = code.strip_suffix(')').and_then(|code| code.split_once('('))
        && let Some(words) = known_variant(owner, choice)
    {
        return english(words);
    }
    if let Some((owner, name)) = code.split_once('.')
        && let (Some(owner), Some(field)) = (known_component(owner), known_field(owner, name))
    {
        return format!("{} > {}", english(owner), english(field));
    }
    known_component(code)
        .or_else(|| known_field(component, code))
        .map_or_else(|| code.to_owned(), english)
}

/// Where a field is in the inspector.
pub(super) fn place(language: Language, kind: ComponentKind, name: &str) -> String {
    let (component, field) = (
        component(language, kind.name()),
        field(language, kind.name(), name),
    );
    format!("{component} > {field}")
}

fn known_component(name: &str) -> Option<Words> {
    Some(match name {
        "Transform" => words(
            "Transform",
            "Transformação",
            "Onde a entidade está, para onde está virada e o tamanho dela, em relação ao pai.",
        ),
        "Camera" => words(
            "Camera",
            "Câmera",
            "O ponto de vista da cena. Olha para o -Z local.",
        ),
        "Sun" => words(
            "Sun",
            "Sol",
            "Uma luz distante, com a mesma força em toda parte.",
        ),
        "Sky" => words(
            "Sky",
            "Céu",
            "As cores do céu, usadas também como luz ambiente e como névoa ao longe.",
        ),
        "Fog" => words(
            "Fog",
            "Névoa",
            "Ar que brilha onde a luz passa e esconde o que está longe. Substitui a névoa do céu.",
        ),
        "PointLight" => words(
            "Point light",
            "Luz pontual",
            "Uma lâmpada que ilumina em todas as direções e enfraquece com o quadrado da \
             distância.",
        ),
        "SpotLight" => words(
            "Spot light",
            "Refletor",
            "Uma lâmpada que ilumina em cone, na direção do -Z local, e enfraquece com o quadrado \
             da distância.",
        ),
        "LightVolume" => words(
            "Light volume",
            "Volume de luz",
            "Uma caixa cujo interior é iluminado por uma grade de sondas, e não pelo céu. A caixa \
             é o cubo de 1 metro da Transformação, e a Escala é o tamanho dela em metros. Com a \
             luz por raios, vale na hora. Com a luz pré-calculada, só tem efeito depois de Refazer \
             luz.",
        ),
        "ReflectionProbe" => words(
            "Reflection probe",
            "Sonda de reflexo",
            "Uma caixa cujo interior reflete uma imagem tirada de um ponto. A caixa é o cubo de 1 \
             metro da Transformação, e a Escala é o tamanho dela em metros: ajuste-a às paredes. \
             Só tem efeito depois de Refazer luz.",
        ),
        "Shape" => words(
            "Shape",
            "Forma",
            "Uma forma pronta, com um metro de largura e o centro na entidade.",
        ),
        "Material" => words(
            "Material",
            "Material",
            "A aparência da superfície de uma forma.",
        ),
        "Surface" => words(
            "Surface",
            "Superfície",
            "Materiais de arquivos, para a forma ou o modelo da entidade. Tomam o lugar do \
             componente Material e dos materiais do modelo.",
        ),
        "Model" => words(
            "Model",
            "Modelo",
            "Um modelo 3D de um arquivo, com materiais próprios. O componente Material não o \
             afeta.",
        ),
        "Body" => words(
            "Physics body",
            "Corpo físico",
            "Como a física move a entidade. Os colisores dela são os seus e os de quem está \
             abaixo.",
        ),
        "BoxCollider" => words(
            "Box collider",
            "Colisor de caixa",
            "Uma caixa sólida para a física. Com os valores padrão, cobre um Cubo.",
        ),
        "BallCollider" => words(
            "Ball collider",
            "Colisor de esfera",
            "Uma bola sólida para a física. Com os valores padrão, cobre uma Esfera.",
        ),
        "CylinderCollider" => words(
            "Cylinder collider",
            "Colisor de cilindro",
            "Um cilindro sólido para a física, como uma lata ou uma roda. Fica em pé no Y da \
             entidade e rola deitado.",
        ),
        "MeshCollider" => words(
            "Mesh collider",
            "Colisor de malha",
            "Os triângulos do Modelo da mesma entidade, como um sólido. Para o que não se move.",
        ),
        "Walker" => words(
            "Character",
            "Personagem",
            "Um personagem que anda sobre o que é sólido. A entidade fica nos pés dele, e uma \
             Câmera filha fica na altura dos olhos.",
        ),
        "Animation" => words(
            "Animation",
            "Animação",
            "Toca um clipe no Modelo da mesma entidade.",
        ),
        "Locomotion" => words(
            "Movement clips",
            "Movimento",
            "Escolhe a animação do Modelo pelo que o Personagem faz: parado, andando, correndo, \
             pulando ou caindo. Os passos acompanham a velocidade.",
        ),
        "Attach" => words(
            "Held by a bone",
            "Preso a um osso",
            "Prende a entidade a um osso do Modelo do pai, como um capacete ou uma espada. É só \
             visual: a física não sabe onde o osso está.",
        ),
        "PlayerView" => words(
            "Player's view",
            "Visão do jogador",
            "Mostra o jogo pelos olhos do Personagem ou por trás dele, e a tecla V alterna. Fica na \
             Câmera, logo abaixo do Personagem. No jogo ela põe a Câmera no lugar; a Transformação só dá \
             a inclinação do começo.",
        ),
        "Gestures" => words(
            "Mouse gestures",
            "Gestos do mouse",
            "O que os botões do mouse fazem com o corpo do Movimento. O golpe do botão esquerdo \
             empurra os corpos dinâmicos à frente; dano e vida são regras de cada jogo.",
        ),
        "Camera2d" => words(
            "2D camera",
            "Câmera 2D",
            "O ponto de vista de uma cena 2D: olha de frente para o plano XY, e nada fica menor \
             por estar longe. Só os Sprites aparecem, sobre uma cor.",
        ),
        "Sprite" => words(
            "Sprite",
            "Sprite",
            "Uma imagem plana no plano XY da entidade, nas cores exatas do arquivo. Nenhuma luz \
             a altera, e ela fica na frente de tudo o que é 3D.",
        ),
        "SpriteAnimation" => words(
            "Sprite animation",
            "Animação de sprite",
            "Mostra um quadro depois do outro do Sprite da mesma entidade.",
        ),
        "Body2d" => words(
            "2D physics body",
            "Corpo físico 2D",
            "Como a física 2D trata a entidade e os colisores 2D dela e abaixo dela.",
        ),
        "BoxCollider2d" => words(
            "2D box collider",
            "Colisor de caixa 2D",
            "Um retângulo sólido para a física 2D, com o centro na entidade.",
        ),
        "BallCollider2d" => words(
            "2D ball collider",
            "Colisor de bola 2D",
            "Um disco sólido para a física 2D, com o centro na entidade.",
        ),
        "Hinge2d" => words(
            "2D hinge",
            "Eixo 2D",
            "Prende o centro de um Corpo físico 2D dinâmico onde ele começa, para que só gire, \
             como uma gangorra ou uma roda.",
        ),
        "Walker2d" => words(
            "2D character",
            "Personagem 2D",
            "Um personagem que anda e pula, visto de lado. A entidade fica nos pés dele, e o \
             desenho é uma entidade filha.",
        ),
        _ => return None,
    })
}

fn known_field(component: &str, field: &str) -> Option<Words> {
    Some(match (component, field) {
        ("Transform", "position") => measure(
            "Position",
            "Posição",
            " m",
            "Onde a entidade fica, em metros, com +Y para cima.",
        ),
        ("Transform", "rotation") => measure(
            "Rotation",
            "Rotação",
            "°",
            "Graus: X inclina, Y gira e Z rola. A ordem é rolar, inclinar e girar.",
        ),
        ("Transform", "scale") => words(
            "Scale",
            "Escala",
            "Quantas vezes maior ou menor em cada eixo local: 1 é o tamanho original.",
        ),

        ("Camera", "fov_y") => measure(
            "Field of view",
            "Campo de visão",
            "°",
            "Ângulo que a câmera enxerga na vertical. Maior mostra mais e deixa tudo menor.",
        ),
        ("Camera", "near") => measure(
            "Near limit",
            "Limite próximo",
            " m",
            "Distância a partir da qual se desenha. O que está mais perto não aparece.",
        ),
        ("Camera", "exposure") => measure(
            "Exposure",
            "Exposição",
            " EV",
            "Claridade da imagem: cada unidade a mais dobra a luz.",
        ),
        ("Camera", "bloom") => words(
            "Bloom",
            "Brilho difuso",
            "Parte da imagem que se espalha em volta do que brilha; 0 desliga.",
        ),

        ("Sun", "direction") => words(
            "Direction",
            "Direção",
            "Direção em que a luz viaja. O comprimento não importa, mas não pode ser zero, nem \
             muito pequeno ou muito grande.",
        ),
        ("Sun", "color") => words(
            "Color",
            "Cor",
            "Cor e intensidade da luz, em RGB linear. Pode passar de 1.",
        ),
        ("Sun", "shadow_distance") => measure(
            "Shadow range",
            "Alcance da sombra",
            " m",
            "Até que distância da câmera há sombra; 0 desliga.",
        ),

        ("Sky", "zenith") => words(
            "Top color",
            "Cor do alto",
            "Cor bem no alto, em RGB linear.",
        ),
        ("Sky", "horizon") => words(
            "Horizon color",
            "Cor do horizonte",
            "Cor no horizonte, em RGB linear.",
        ),
        ("Sky", "ground") => words(
            "Ground color",
            "Cor do chão",
            "Cor bem embaixo, em RGB linear.",
        ),

        ("Fog", "color") => words("Color", "Cor", "Cor do ar, em RGB linear."),
        ("Fog", "density") => measure(
            "Density",
            "Densidade",
            " /m",
            "Parte da luz que se perde a cada metro.",
        ),
        ("Fog", "anisotropy") => words(
            "Directionality",
            "Direcionalidade",
            "Acima de 0, a luz segue mais para a frente, e a névoa fica mais clara em volta das \
             lâmpadas; em 0, ela se espalha por igual.",
        ),

        ("PointLight" | "SpotLight", "color") => words(
            "Color",
            "Cor",
            "Cor e intensidade da luz a um metro, em RGB linear, na mesma unidade da Cor do Sol. \
             Pode passar de 1.",
        ),
        ("PointLight" | "SpotLight", "range") => measure(
            "Range",
            "Alcance",
            " m",
            "Distância na qual a luz some. A Escala da Transformação não a altera.",
        ),
        ("PointLight" | "SpotLight", "shadows") => words(
            "Casts shadows",
            "Projeta sombras",
            "Se os objetos bloqueiam esta luz. Só um número limitado de luzes pode ter sombra.",
        ),
        ("SpotLight", "inner_angle") => measure(
            "Inner angle",
            "Ângulo interno",
            "°",
            "Graus a partir do eixo dentro dos quais a luz tem força total. No máximo o Ângulo \
             externo.",
        ),
        ("SpotLight", "outer_angle") => measure(
            "Outer angle",
            "Ângulo externo",
            "°",
            "Graus a partir do eixo fora dos quais não há luz.",
        ),

        ("LightVolume", "spacing") => measure(
            "Spacing",
            "Espaçamento",
            " m",
            "Distância máxima entre as sondas. Menor dá mais detalhe e demora mais para calcular.",
        ),
        ("ReflectionProbe", "offset") => measure(
            "Offset",
            "Deslocamento",
            " m",
            "Do centro da caixa até o ponto de onde a imagem é tirada, ao longo dos lados da \
             caixa, que giram com ela. Serve para sair de dentro de um móvel, e precisa ficar \
             dentro da caixa.",
        ),

        ("Material", "color") => words("Color", "Cor", "Cor base, em RGB linear."),
        ("Material", "roughness") => words(
            "Roughness",
            "Rugosidade",
            "0 brilha como um espelho e 1 é totalmente fosco.",
        ),
        ("Material", "metallic") => words(
            "Metallic",
            "Metálico",
            "0 é plástico, madeira ou pedra; 1 é metal puro.",
        ),
        ("Material", "emissive") => words(
            "Emission",
            "Emissão",
            "Luz que a superfície emite, em RGB linear. Só ilumina o que está em volta pela luz \
             pré-calculada, dentro de um Volume de luz: fora dele, acrescente uma Luz pontual \
             para isso.",
        ),
        ("Material", "grid") => words(
            "Grid",
            "Grade",
            "Desenha uma grade de um metro, alinhada ao mundo. Serve de régua em pisos.",
        ),

        ("Surface", "path") => words(
            "Material",
            "Material",
            "Um arquivo .material.ron para o objeto todo, a partir da pasta do arquivo da cena e \
             escrito com /. Vazio mantém os materiais do modelo.",
        ),
        ("Surface", "parts") => words(
            "Parts",
            "Partes",
            "Outros arquivos para algumas partes do modelo, pelo nome do material que cada uma \
             tem nele. Um vazio mantém esse material.",
        ),

        // Of a material file, which is not a component.
        ("MaterialFile", "color") => words(
            "Color",
            "Cor",
            "RGB linear. Multiplica a textura: o branco a deixa como é.",
        ),
        ("MaterialFile", same @ ("roughness" | "metallic")) => {
            return known_field("Material", same);
        }
        ("MaterialFile", "emissive") => words(
            "Emission",
            "Emissão",
            "Luz que a superfície emite por si mesma, em RGB linear.",
        ),
        ("MaterialFile", "size") => measure(
            "Texture size",
            "Tamanho",
            " m",
            "Metros que a textura cobre antes de se repetir, a partir de 0,01. Com 0, ela segue a \
             malha, como precisam as folhas e os modelos pintados para as próprias imagens.",
        ),
        ("MaterialFile", "bumps") => measure(
            "Bumps",
            "Relevo",
            " ×",
            "Quão fundo o relevo parece: 0 é liso e 1 é como a textura o tem.",
        ),
        ("MaterialFile", "cutoff") => words(
            "Holes",
            "Recorte",
            "Partes da textura menos opacas que isto viram buracos. Com 0, não há buracos.",
        ),
        ("MaterialFile", "double_sided") => words(
            "Both sides",
            "Dois lados",
            "Mostra também o verso, como em folhas e tecidos.",
        ),
        ("Recipe", "seed") => words(
            "Seed",
            "Semente",
            "Outra semente dá outra textura do mesmo tipo.",
        ),
        ("Recipe", "pixels") => words(
            "Detail",
            "Detalhe",
            "Pixels de cada lado: 128, 256, 512, 1024 ou 2048. Com mais, demora mais e ocupa \
             mais memória.",
        ),
        ("Recipe", "scale") => words(
            "Pieces",
            "Elementos",
            "Quantas placas, blocos, anéis ou nervuras há de lado a lado.",
        ),
        ("Recipe", "stretch") => measure(
            "Stretch",
            "Alongamento",
            " ×",
            "Quanto o desenho é mais comprido que largo.",
        ),
        ("Recipe", "relief") => words(
            "Depth",
            "Profundidade",
            "Do ponto mais baixo ao mais alto, em partes do lado da textura.",
        ),
        ("Recipe", "dark") => words(
            "Low color",
            "Cor do fundo",
            "Cor do que é fundo, em RGB linear.",
        ),
        ("Recipe", "light") => words(
            "High color",
            "Cor do alto",
            "Cor do que é alto, em RGB linear.",
        ),
        ("Recipe", "roughness") => return known_field("Material", "roughness"),
        ("Recipe", "accent") => words("Accent", "Destaque", "Cor do destaque, em RGB linear."),
        ("Recipe", "accent_amount") => words(
            "Accent amount",
            "Quantidade",
            "Mais ou menos quanto do destaque existe.",
        ),
        ("Images", "color") => words("Color", "Cor", "A cor, com os buracos na transparência."),
        ("Images", "normal") => words(
            "Bumps (normal)",
            "Relevo (normal)",
            "O relevo, como mapa de normais com o verde para cima (OpenGL).",
        ),
        ("Images", "flip_normal") => words(
            "Flip bumps",
            "Inverter relevo",
            "O mapa de normais tem o verde para baixo (DirectX).",
        ),
        ("Images", "height") => words(
            "Height",
            "Altura",
            "O branco é alto. Sem mapa de normais, o relevo sai daqui.",
        ),
        ("Images", "occlusion") => words(
            "Occlusion",
            "Oclusão",
            "O preto é fresta, aonde chega menos da luz em volta.",
        ),
        ("Images", "roughness") => words("Roughness", "Rugosidade", "O branco é fosco."),
        ("Images", "metallic") => words("Metallic", "Metálico", "O branco é metal."),
        ("Images", "emissive") => words(
            "Emission",
            "Emissão",
            "O que emite luz. Multiplica a Emissão do material, a não ser que ela seja 0.",
        ),

        ("Model", "path") => words(
            "File",
            "Arquivo",
            "Obrigatório. Um arquivo .gltf ou .glb, a partir da pasta do arquivo da cena e \
             escrito com /, como models/boat.glb.",
        ),

        ("BoxCollider", "size") => measure(
            "Size",
            "Tamanho",
            " m",
            "Metros, antes da Escala da Transformação.",
        ),
        ("BoxCollider", "offset") => measure(
            "Offset",
            "Deslocamento",
            " m",
            "Da entidade ao centro da caixa, em metros locais.",
        ),
        ("BallCollider", "radius") => measure(
            "Radius",
            "Raio",
            " m",
            "Metros, multiplicados pelo maior eixo da Escala da Transformação.",
        ),
        ("BallCollider", "offset") => measure(
            "Offset",
            "Deslocamento",
            " m",
            "Da entidade ao centro da bola, em metros locais.",
        ),
        ("CylinderCollider", "radius") => measure(
            "Radius",
            "Raio",
            " m",
            "Metros, multiplicados pelo maior entre o X e o Z da Escala da Transformação.",
        ),
        ("CylinderCollider", "height") => measure(
            "Height",
            "Altura",
            " m",
            "Metros, multiplicados pelo Y da Escala da Transformação.",
        ),
        ("CylinderCollider", "offset") => measure(
            "Offset",
            "Deslocamento",
            " m",
            "Da entidade ao centro do cilindro, em metros locais.",
        ),
        ("BoxCollider" | "BallCollider" | "CylinderCollider" | "MeshCollider", "friction") => {
            words(
                "Friction",
                "Atrito",
                "0 é gelo, e valores maiores escorregam menos.",
            )
        }
        ("BoxCollider" | "BallCollider" | "CylinderCollider" | "MeshCollider", "bounce") => words(
            "Bounciness",
            "Quique",
            "Parte da velocidade que sobra depois de bater: 0 fica no chão e 1 volta à mesma \
             altura. Entre dois que se tocam, vale o que quica mais.",
        ),
        ("BallCollider" | "CylinderCollider", "rolling") => words(
            "Rolling drag",
            "Freio ao rolar",
            "O quanto freia ao rolar: com 0, nunca para.",
        ),
        ("BoxCollider" | "BallCollider" | "CylinderCollider", "mass") => measure(
            "Mass",
            "Massa",
            " kg",
            "Quilogramas. Só conta em um corpo que se move.",
        ),
        ("BoxCollider" | "BallCollider" | "CylinderCollider", "sensor") => words(
            "Sensor",
            "Sensor",
            "Não bloqueia nada, e só informa o que está dentro dele.",
        ),

        ("Walker", "height") => measure("Height", "Altura", " m", "Dos pés ao topo da cabeça."),
        ("Walker", "radius") => measure("Radius", "Raio", " m", "Em volta do eixo do corpo."),
        ("Walker", "speed") => measure(
            "Walking speed",
            "Velocidade",
            " m/s",
            "Velocidade ao andar, em metros por segundo.",
        ),
        ("Walker", "run") => measure(
            "Running speed",
            "Corrida",
            " ×",
            "Quantas vezes mais rápido ele corre.",
        ),
        ("Walker", "jump") => measure(
            "Jump height",
            "Altura do pulo",
            " m",
            "Quanto ele sobe ao pular; com 0, não pula.",
        ),
        ("Walker", "step") => measure(
            "Step height",
            "Altura do degrau",
            " m",
            "O maior degrau que ele sobe sem pular.",
        ),
        ("Walker", "slope") => measure(
            "Steepest ramp",
            "Rampa máxima",
            "°",
            "Inclinação da rampa mais íngreme que ele sobe.",
        ),

        ("Animation", "clip") => words("Clip", "Clipe", "Nome do clipe; vazio toca o primeiro."),
        ("Animation", "speed") => measure(
            "Speed",
            "Velocidade",
            " ×",
            "Vezes a velocidade do clipe; 0 o deixa parado.",
        ),
        ("Animation", "fade") => measure(
            "Transition",
            "Transição",
            " s",
            "Segundos para passar de um clipe ao seguinte.",
        ),
        ("Animation", "repeat") => words(
            "Repeat",
            "Repetir",
            "Recomeça ao chegar ao fim, em vez de ficar na última pose.",
        ),
        ("Animation", "file") => words(
            "File",
            "Arquivo",
            "Onde está o clipe: um arquivo .clip feito pelo comando de importar da Quilha, a \
             partir da pasta da cena, que toca em qualquer esqueleto humano; vazio usa os clipes do modelo.",
        ),

        ("Locomotion", "idle") => words(
            "Standing",
            "Parado",
            "Clipe de quando está parado: o nome de um clipe do modelo, um arquivo .clip a partir \
             da pasta da cena, ou um clipe dele, como em moves/pack.clip#Walk.",
        ),
        ("Locomotion", "walk") => words(
            "Walking",
            "Andando",
            "Clipe de andar, escrito como o de parado.",
        ),
        ("Locomotion", "run") => words(
            "Running",
            "Correndo",
            "Clipe de correr, escrito como o de parado. Entre andar e correr, os dois se misturam.",
        ),
        ("Locomotion", "jump") => words(
            "Jumping",
            "Pulando",
            "Clipe da subida do pulo, escrito como o de parado.",
        ),
        ("Locomotion", "fall") => words(
            "Falling",
            "Caindo",
            "Clipe de cair, escrito como o de parado; vazio usa o do pulo.",
        ),
        ("Locomotion", "turn") => words(
            "Turn the body",
            "Virar o corpo",
            "O corpo olha para onde vai. Desligado, olha para onde o Personagem olha e anda de \
             costas.",
        ),
        ("Locomotion", "fade") => measure(
            "Transition",
            "Transição",
            " s",
            "Segundos para passar do chão ao ar, voltar e mudar de passo.",
        ),

        ("Attach", "bone") => words(
            "Bone",
            "Osso",
            "Head, RightHand, LeftHand ou outro osso humano, com o mesmo nome em todo esqueleto, \
             ou o nome de uma junta do arquivo do modelo.",
        ),

        ("PlayerView", "behind") => words(
            "Start behind",
            "Começar por trás",
            "Começa atrás do Personagem, e o mouse gira em volta dele. Desligado, começa nos olhos \
             dele, onde só a Câmera não vê a cabeça.",
        ),
        ("PlayerView", "eyes") => measure(
            "Eye height",
            "Altura dos olhos",
            " m",
            "Metros dos pés aos olhos. A câmera de trás também olha para essa altura.",
        ),
        ("PlayerView", "distance") => measure(
            "Distance behind",
            "Distância de trás",
            " m",
            "Metros da câmera de trás até o Personagem. Ela chega mais perto se algo fixo estiver \
             no caminho.",
        ),
        ("PlayerView", "shoulder") => measure(
            "Over the shoulder",
            "Sobre o ombro",
            " m",
            "Metros para o lado do Personagem na visão de trás; negativo é para a esquerda.",
        ),

        ("Gestures", "attack") => words(
            "Strike",
            "Golpe",
            "Botão esquerdo: um clipe tocado uma vez, escrito como o de parado do Movimento; vazio \
             não faz nada. Andando, só o corpo da cintura para cima golpeia.",
        ),
        ("Gestures", "guard") => words(
            "Held pose",
            "Pose mantida",
            "Botão direito: uma pose, como guardar ou mirar, enquanto o botão está apertado; vazio \
             não faz nada.",
        ),
        ("Gestures", "moment") => words(
            "Moment of the hit",
            "Momento do golpe",
            "Parte do clipe, de 0 a 1, em que o golpe acerta.",
        ),
        ("Gestures", "reach") => measure(
            "Reach",
            "Alcance",
            " m",
            "Metros à frente do Personagem que o golpe alcança.",
        ),
        ("Gestures", "push") => measure(
            "Push",
            "Empurrão",
            " kg·m/s",
            "Força do empurrão: 40 leva 10 kg a 4 m/s, e 80 kg a 0,5 m/s. 0 não empurra.",
        ),

        ("Camera2d", "height") => measure(
            "Visible height",
            "Altura visível",
            " m",
            "Quantos metros cabem na imagem, na vertical.",
        ),
        ("Camera2d", "background") => words(
            "Background",
            "Fundo",
            "O que se vê onde não há Sprite, em RGB linear. Aparece exatamente assim.",
        ),

        ("Sprite", "image") => words(
            "Image",
            "Imagem",
            "Obrigatória. Um arquivo .png, a partir da pasta do arquivo da cena e escrito com /, \
             como images/ball.png.",
        ),
        ("Sprite", "width") => measure(
            "Width",
            "Largura",
            " m",
            "Metros, multiplicados pelo X da Escala da Transformação.",
        ),
        ("Sprite", "height") => measure(
            "Height",
            "Altura",
            " m",
            "Metros, multiplicados pelo Y da Escala da Transformação.",
        ),
        ("Sprite", "columns") => words(
            "Columns",
            "Colunas",
            "Quantos quadros do mesmo tamanho a imagem tem lado a lado. São no máximo 256 quadros \
             ao todo.",
        ),
        ("Sprite", "rows") => words("Rows", "Linhas", "Quantas linhas de quadros a imagem tem."),
        ("Sprite", "frame") => words(
            "Frame",
            "Quadro",
            "Qual quadro mostrar, contando de 0 no alto à esquerda, linha por linha.",
        ),
        ("Sprite", "color") => words(
            "Tint",
            "Cor",
            "Multiplica a imagem, em RGB linear. O branco a deixa como é.",
        ),
        ("Sprite", "opacity") => words(
            "Opacity",
            "Opacidade",
            "0 é invisível e 1 é tão sólido quanto a imagem.",
        ),
        ("Sprite", "layer") => words(
            "Layer",
            "Camada",
            "A maior fica na frente, não importa o Z da Posição.",
        ),
        ("Sprite", "order") => words(
            "Order in layer",
            "Ordem na camada",
            "Dentro da camada, a maior fica na frente. Se for igual, vale a que vem depois na cena.",
        ),
        ("Sprite", "flip_x") => words(
            "Mirrored",
            "Espelhado",
            "Inverte a imagem da esquerda para a direita.",
        ),
        ("Sprite", "glow") => words(
            "Glows",
            "Brilha",
            "Soma a luz da imagem ao que está atrás, em vez de cobrir.",
        ),
        ("Sprite", "pixel") => words(
            "Pixel art",
            "Pixel art",
            "Mantém os pixels bem marcados quando a imagem é ampliada.",
        ),

        ("SpriteAnimation", "first") => words(
            "First frame",
            "Primeiro quadro",
            "O primeiro quadro, contando de 0.",
        ),
        ("SpriteAnimation", "count") => words(
            "Frame count",
            "Quadros",
            "Quantos quadros, um depois do outro na imagem.",
        ),
        ("SpriteAnimation", "fps") => measure(
            "Speed",
            "Velocidade",
            " /s",
            "Quadros por segundo; 0 a deixa parada.",
        ),
        ("SpriteAnimation", "repeat") => words(
            "Repeat",
            "Repetir",
            "Recomeça ao chegar ao fim, em vez de ficar no último quadro.",
        ),

        ("BoxCollider2d", "width") => measure(
            "Width",
            "Largura",
            " m",
            "Metros, multiplicados pelo X da Escala da Transformação.",
        ),
        ("BoxCollider2d", "height") => measure(
            "Height",
            "Altura",
            " m",
            "Metros, multiplicados pelo Y da Escala da Transformação.",
        ),
        ("BallCollider2d", "radius") => measure(
            "Radius",
            "Raio",
            " m",
            "Metros, multiplicados pelo maior entre o X e o Y da Escala da Transformação.",
        ),
        // The same as in 3D.
        ("BoxCollider2d", same @ ("friction" | "bounce" | "mass" | "sensor")) => {
            return known_field("BoxCollider", same);
        }
        ("BallCollider2d", same @ ("friction" | "bounce" | "rolling" | "mass" | "sensor")) => {
            return known_field("BallCollider", same);
        }
        ("Hinge2d", "limit") => measure(
            "Limit",
            "Limite",
            "°",
            "Quantos graus pode girar para cada lado; com 180, gira livre.",
        ),
        ("Walker2d", "jump") => measure(
            "Jump height",
            "Altura do pulo",
            " m",
            "Quanto ele sobe ao pular com a tecla presa; com 0, não pula.",
        ),
        ("Walker2d", same) => return known_field("Walker", same),
        _ => return None,
    })
}

fn known_variant(component: &str, variant: &str) -> Option<Words> {
    Some(match (component, variant) {
        ("Shape", "Cube") => words("Cube", "Cubo", "Um cubo."),
        ("Shape", "Sphere") => words("Sphere", "Esfera", "Uma esfera."),
        ("Shape", "Plane") => words("Plane", "Plano", "Um quadrado horizontal voltado para +Y."),
        ("Body", "Fixed") => words(
            "Fixed",
            "Fixo",
            "Fica onde está: pisos e paredes. É o mesmo que não ter Corpo físico.",
        ),
        ("Body", "Dynamic") => words("Dynamic", "Dinâmico", "Cai, é empurrado e bate nas coisas."),
        ("Body", "Kinematic") => words(
            "Kinematic",
            "Cinemático",
            "Movido pelo jogo, como uma porta: empurra os outros e nada o empurra.",
        ),
        ("Body2d", "Fixed") => words(
            "Fixed",
            "Fixo",
            "Fica onde está: chão e paredes. É o mesmo que não ter Corpo físico 2D.",
        ),
        ("Body2d", "Dynamic") => words(
            "Dynamic",
            "Dinâmico",
            "Cai, é empurrado e bate nas coisas. Só gira em torno de Z.",
        ),
        ("Body2d", "Kinematic") => return known_variant("Body", "Kinematic"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use quilha_engine::scene::schemas;

    use super::*;

    /// A name that is new in the schema fails here until it has its words.
    #[test]
    fn everything_in_the_schema_has_words() {
        let mut checked = 0;
        let mut check = |what: String, words: Option<Words>, english: String| {
            let words = words.unwrap_or_else(|| panic!("{what} has no words"));
            for language in Language::ALL {
                let name = words.name.get(language);
                assert!(!name.trim().is_empty() && !name.contains('_'), "{what}");
            }
            for about in [words.about, &english] {
                assert!(about.ends_with('.'), "{what}: {about}");
                assert!(!about.contains('`'), "{what}: {about}");
            }
            assert_ne!(words.about, english, "{what} is not translated");
            checked += 1;
        };
        let english = Language::English;
        for schema in schemas() {
            let name = schema.name;
            let about = about_component(english, &schema);
            check(name.to_owned(), known_component(name), about);
            for f in &schema.fields {
                let about = about_field(english, name, f);
                check(
                    format!("{name}.{}", f.name),
                    known_field(name, f.name),
                    about,
                );
            }
            for v in &schema.variants {
                let about = about_variant(english, name, v);
                check(
                    format!("{name}({})", v.name),
                    known_variant(name, v.name),
                    about,
                );
            }
        }
        use quilha_engine::scene::{Images, MaterialFile, Recipe};
        for (name, fields) in [
            ("MaterialFile", MaterialFile::fields()),
            ("Images", Images::fields()),
            ("Recipe", Recipe::fields()),
        ] {
            for f in &fields {
                let about = about_field(english, name, f);
                check(
                    format!("{name}.{}", f.name),
                    known_field(name, f.name),
                    about,
                );
            }
        }
        assert!(checked > 90, "{checked}");
    }

    /// Two of the same name could not be told apart.
    #[test]
    fn names_are_not_repeated() {
        for language in Language::ALL {
            let all = schemas();
            let unique = |names: Vec<&str>| {
                let mut sorted = names.clone();
                sorted.sort_unstable();
                sorted.dedup();
                assert_eq!(sorted.len(), names.len(), "{names:?}");
            };
            unique(all.iter().map(|s| component(language, s.name)).collect());
            for s in &all {
                let fields = s.fields.iter().map(|f| field(language, s.name, f.name));
                unique(fields.collect());
            }
        }
    }

    #[test]
    fn descriptions_use_the_names_of_the_interface() {
        let shown = |kind: ComponentKind, name: &str| {
            let schema = quilha_engine::scene::schema(kind);
            let field = schema.fields.iter().find(|field| field.name == name);
            about_field(Language::English, kind.name(), field.unwrap())
        };
        let spot = ComponentKind::SpotLight;
        assert!(shown(spot, "inner_angle").ends_with("At most Outer angle."));
        assert!(shown(spot, "range").contains("Transform > Scale does not change it"));
        let volume = quilha_engine::scene::schema(ComponentKind::LightVolume);
        let volume = about_component(Language::English, &volume);
        assert!(
            volume.ends_with("With baked light, it takes effect after Bake light."),
            "{volume}"
        );
        let collider = quilha_engine::scene::schema(ComponentKind::BoxCollider);
        let collider = about_component(Language::English, &collider);
        assert!(
            collider.ends_with("Box collider covers Cube."),
            "{collider}"
        );
    }

    #[test]
    fn what_is_new_keeps_its_technical_name() {
        let mut schema = schemas().remove(0);
        let known = schema.name;
        schema.name = "BrandNew";
        schema.fields[0].name = "brand_new";
        for language in Language::ALL {
            assert_eq!(component(language, "BrandNew"), "BrandNew");
            assert_eq!(field(language, known, "brand_new"), "brand_new");
            assert_eq!(field(language, "BrandNew", "position"), "position");
            assert_eq!(variant(language, "Shape", "New"), "New");
            assert_eq!(unit("BrandNew", "position"), "");
            assert!(finds_component(language, "brandn", "BrandNew"));
            // In English, which is better than nothing.
            assert_eq!(
                about_component(language, &schema),
                schema.description.replace('`', "")
            );
            let new = about_field(language, known, &schema.fields[0]);
            assert_eq!(new, schema.fields[0].description.replace('`', ""));
        }
    }

    #[test]
    fn a_search_takes_the_friendly_and_the_technical_name() {
        let (en, pt) = (Language::English, Language::Portuguese);
        for search in ["refletor", "Spot", "SPOTLIGHT", " letor "] {
            assert!(finds_component(pt, search, "SpotLight"), "{search}");
        }
        assert!(!finds_component(en, "refletor", "SpotLight"));
        for search in ["angulo", "Ângulo", "inner_", "inner"] {
            assert!(finds_field(pt, search, "SpotLight", "inner_angle"));
        }
        assert!(finds_field(en, "inner a", "SpotLight", "inner_angle"));
        assert!(!finds_field(pt, "cor", "SpotLight", "inner_angle"));
    }
}
