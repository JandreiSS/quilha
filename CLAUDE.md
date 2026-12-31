# Quilha

Engine de jogos em Rust, 2D e 3D, com foco inicial em 3D realista e feita para ser operada por pessoas e por IA. Plano e marcos: `docs/PLANO.md`. Marco atual (personagens e animações): `docs/M12.md`. O jogo de RPG do dono é um projeto separado: nada dele entra aqui.

## Comandos

```text
cargo run                                   abre a demo básica
cargo run -- run triangle                   abre outra cena
cargo run -- run model                      abre o modelo glTF da demo (um barco)
cargo run -- run model --file caminho.glb   abre outro modelo, .gltf ou .glb
cargo run -- run model-ortho                o mesmo modelo, sem perspectiva
cargo run -- shot demo --out out/demo.png   desenha sem janela e salva a imagem
cargo run -- info                           mostra a GPU em uso
cargo run --release -- run workshop         abre a oficina (física, porta, personagem e menu)
cargo run --release -- run workshop --record roteiro.ron   grava as entradas; `play` as repete
cargo run --release -- play workshop --input roteiro.ron   roda o roteiro sem janela (`--steps`, `--out`, `--size`)

cargo run -- run cena.ron                   abre um arquivo de cena (`shot` também aceita)
cargo run -- check cena.ron                 valida a cena e seus modelos e lista os erros
cargo run -- inspect cena.ron --json        mostra a cena em JSON; sem `--json`, em árvore
cargo run -- schema                         componentes, campos, limites e descrições em JSON
cargo run -- apply comandos.ron             executa uma lista de comandos
cargo run --release -- bake cena.ron        pré-calcula a luz indireta e salva `cena.light`
cargo run --release -- profile cena.ron     mede CPU e GPU por passe (`--size`, `--frames`, `--json`, `--input`)
cargo run --release -- bake demos/workshop/scenes/workshop.ron   luz da oficina (~22 s)
cargo run -p demo-workshop --example make_workshop   gera os modelos da oficina (sem `--release`)
cargo run --release -p demo-workshop --example film -- roteiro.ron 200 20 1280x720 out/film   salva quadros de um roteiro

cargo run --release -p quilha-editor -- cena.ron    abre o editor (`--project`, `--shot`, `--select`, `--size`, `--language en|pt`, `--lighting baked|traced`)
cargo build --release -p quilha-mcp                 compila o servidor MCP (`--project <pasta>`)
cargo run --release -- play cena.ron --input roteiro.ron   joga uma cena sem janela
cargo run --release -- run cena.ron --game          abre a cena com regras e física
cargo run --release -- run cena.ron --lighting traced   luz por raios (padrão `baked`; vale em `shot`, `profile` e `play`)
cargo run --release -- run cena.ron --resolution quality   3D em menos pixels: `native` (padrão), `quality`, `balanced` ou `performance`; vale em `shot`, `profile`, `play` e no editor
cargo run --release --features quilha-cli/dlss -- run cena.ron --upscaler dlss   NVIDIA DLSS (padrão `own`, a nossa ampliação); vale em `run`, `profile` e no editor. Compilar pede o kit: ver `docs/M10.md`
cargo run --release -- shot cena.ron --reference 8192 --out out/ref.png   referência por caminhos, muito lenta; não combina com `--lighting`
cargo run --release -- bake demos/model/scenes/proof-room.ron   luz da sala de prova
QUILHA_UPDATE_GOLDEN=1 cargo test -p quilha-mcp --test server   regrava `proof-room.ron`
cargo run --release -- run grove           abre o bosque, demo 2D (A e D andam, Shift corre, Espaço pula, Esc pausa)
cargo run --release -p demo-grove --example film -- roteiro.ron 200 20 1280x720 out/film   salva quadros do bosque (roteiro da fase: `demos/grove/scripts/walk.ron`)
cargo run -p demo-grove --release --example make_grove   regera a arte do bosque (nomes das imagens depois de `--`)
cargo run --release -- package demos/workshop/scenes/workshop.ron --name "Oficina" --out out/oficina   monta a pasta do jogo (`--skip-run`, `--overwrite`)
cargo run --release -- import danca.fbx     lista clipes e ossos de um FBX, glTF ou GLB; com `--out pasta`, grava `.glb` e `.clip` (`--only A,B`, `--together nome`, `--overwrite`)
cargo run --release -p demo-model --example film_strip -- cena.ron 12 5 320x360 6 out/tira.png   quadros de uma cena lado a lado, para olhar uma animação
cargo run --release -p quilha-assets --example gaits -- pacote.clip   velocidade e passada de cada clipe
cargo run --release -p demo-catalog --example walk_strip -- cena.ron roteiro.ron 320x360 6 out/andar.png 60 90 120   quadros de um roteiro e deslize dos pés
cargo run --release -p quilha-engine --example many_poses -- heroi.glb andar.clip 100   mede a CPU de personagens animados
cargo run -- installable --out out/quilha   monta a pasta que os instaladores entregam (ver `docs/M11.md`)
cargo run --release -p quilha-engine --example sprite_scene   mede a CPU de 5.000 sprites animados
cargo run --release -p quilha-render --example many_sprites   mede o passe de sprites
cargo run --release -p quilha-assets --example recipe_times    mede a geração das texturas dos materiais
```

Dados saem em stdout; log e erros, em stderr. Erro termina com código diferente de 0.

`profile` mede sem janela, após 30 quadros de aquecimento. Mostra mediana, p95 e máximo em ms, por passe e no total (o máximo da GPU só sai no `--json`). O CPU de um passe cobre só a gravação dos comandos, então o total é maior que a soma. Tabelas do céu e da BRDF só são feitas quando mudam: não aparecem no profile, pois rodam no aquecimento. Cenas de referência, em `demos/model/scenes`: `reference.ron` (M4, externa) e `room.ron` (M5, interna). Meça sempre em `--release`. Com `--input`, o roteiro roda um passo por quadro, e o aquecimento faz parte dele.

Nas demos de câmera livre (`basic`, `model`): WASD move, Q e E descem e sobem, Shift acelera, botão direito do mouse olha, Esc fecha. Na oficina (`workshop`): WASD ou setas andam, Shift corre, Espaço pula, E usa, pega ou solta, o mouse olha, Esc pausa e o menu tem Luz, Resolução, Ampliação e Sair. Detalhes em `docs/M6.md`.

Variáveis:

- `QUILHA_LOG=debug`: log.
- `WGPU_BACKEND=dx12`: backend gráfico; o padrão é Vulkan.
- `QUILHA_SHADER_DIR=crates/quilha-render/src/shaders`: lê os 38 arquivos `.wgsl` da lista em `crates/quilha-render/src/shaders.rs` (`mipmap.wgsl`, que só prepara texturas, fica de fora) e aplica cada edição na janela aberta. Um arquivo faltando ou um shader inválido vira erro no log e o anterior continua em uso. Sem a variável, valem os shaders embutidos.
- `QUILHA_RAY_QUERY=0`: a GPU age como se não tivesse recursos de raio. `Traced` cai para `Baked`. Ver `docs/M8.md`.
- `QUILHA_DLSS=0`: a GPU age como se não tivesse DLSS. `QUILHA_REQUIRE_DLSS=1`: nos testes compilados com `dlss`, a falta dele vira falha.
- `QUILHA_REQUIRE_RAYS=1`: nos testes, a falta de recursos de raio vira falha. Sem ela, os testes de raio são pulados. Use com `QUILHA_REQUIRE_GPU=1` em Vulkan; nunca em DX12.

## Verificação

Antes de dar algo como pronto:

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
QUILHA_REQUIRE_GPU=1 cargo test --workspace
```

- Mudança visual: gere a imagem com `shot`, **abra e olhe**. Para ver rastro ou cintilação, grave uma sequência com `cargo run --release -p demo-model --example flythrough -- cena.ron 60 1280x720 pasta`. Se for intencional, atualize as referências com `QUILHA_UPDATE_GOLDEN=1 cargo test -p demo-basic` (ou `demo-model`). `demo-model` também tem `reference.png` e `room.png`.
- Oficina: `QUILHA_UPDATE_GOLDEN=1 cargo test -p demo-workshop` atualiza `demos/workshop/tests/golden/workshop.png` (passo 860 do roteiro, 480×270). Os testes longos são `cargo test -p demo-workshop --lib -- --ignored`, que levam minutos.
- Bosque: `QUILHA_UPDATE_GOLDEN=1 cargo test -p demo-grove` atualiza `demos/grove/tests/golden/grove.png` (passo 150 de `walk.ron`, 480×270).
- Luz por raios: `QUILHA_UPDATE_GOLDEN=1` também regrava `room-traced.png` e `reference-traced.png` (`demo-model`) e `workshop-traced.png` (`demo-workshop`). Comparação e cintilação: exemplos `compare_light` e `flicker`, em `demos/model/examples`.
- Com `WGPU_BACKEND=dx12`, rode os testes com `-- --test-threads=1`: em paralelo, a camada de depuração do D3D12 às vezes derruba o processo de testes (ver `docs/M4.md`).
- Nunca rode vários programas de teste ao mesmo tempo na placa: em 28/12/2026 isso derrubou o driver e o PC. O `cargo test` já roda um por vez. Teste de carga só com autorização do dono. Ver `docs/M9.md`.
- Se a GPU cai, tudo que lê a imagem dá `DeviceLost`; nunca uma imagem preta. Leia da GPU só por `Gpu::read_buffer`. Ver `docs/M10.md`.
- `shot` com `--resolution` junta quadros parados e sai melhor que uma janela. Para julgar, use `flythrough` ou `film`, com a luz, a resolução e a ampliação (`own` ou `dlss`) no fim. O `shot` nunca usa o DLSS, que não promete repetir a imagem.
- Nada do kit da NVIDIA entra no repositório nem no pacote. A *feature* `dlss` fica desligada por padrão.
- As referências em `demos/*/tests/golden` foram geradas em uma NVIDIA com Vulkan e podem variar em outra GPU.
- Nunca clique nem digite em janelas reais enquanto o dono usa o PC. Para conferir a janela, apenas capture a tela.

## Arquitetura

```text
quilha-core    log e tempo
quilha-render  GPU, malhas, texturas, materiais, sprites, shaders e cena a desenhar; não conhece janela, entrada nem jogo
quilha-assets  importa glTF, GLB, PNG e, só com a *feature* `fbx` (que só o `quilha-cli` liga), FBX; reduz e adapta clipes; não conhece a GPU
quilha-experimental  o único crate com `unsafe`: liga os recursos experimentais do wgpu (raios) e chama o DLSS (`dlss.rs`, só com a *feature* `dlss`). Ver `docs/M8.md` e `docs/M10.md`
quilha-engine  trait App, janela, entrada, câmera livre, captura sem janela, cenas, envio de modelos e imagens à GPU; módulos de física (`physics.rs`, `physics2d.rs`), personagem (`character.rs`, `character2d.rs`), animação, áudio e o trait `Game`
quilha-cli     comando `quilha`, com `package` (`src/package/`)
quilha-editor  editor visual em egui (lib e programa)
quilha-mcp     servidor MCP sobre stdin e stdout (lib e programa)
quilha-player  o programa que a `package` entrega: lê `game.ron` ao lado e joga a cena (lib e programa)
demos/basic   ambiente inicial e exemplo de uso
demos/model   mostra um glTF, sozinho ou em uma cena (`scenes/harbor.ron`)
demos/workshop oficina jogável: regras em `src/`, geradores dos modelos em `examples/`
demos/grove   bosque, cena 2D com regras: arte em `examples/make_grove`, regras em `src/`
demos/catalog  `open_game`: a oficina, o bosque ou, nas outras cenas, `Walkabout`
```

Um `App` tem `load` (opcional: envia recursos à GPU uma vez), `update` (entrada e tempo) e `view` (o que desenhar). `run` o executa em uma janela e `capture`, sem janela, com passo fixo. O mesmo `Renderer` atende aos dois.

Um jogo é um `GameApp<G>`, que também é um `App`. `Game::start` roda uma vez, `Game::step(stage, input)` roda a 60 Hz e `Game::overlay` devolve a interface. `Stage` dá `world`, `physics`, `audio`, `paused`, `lighting`, `resolution`, `upscaler`, `can_trace` e `has_dlss`.

`Renderer::add_mesh`, `add_texture` e `add_material` devolvem identificadores tipados, usados em `Scene::meshes`. Os recursos duram tanto quanto o renderer. `upload_model` envia um modelo importado e devolve o que pôr em `Scene::meshes`. O barco da demo é gerado por `cargo run -p demo-model --example make_boat`, e a sala, por `make_room` (sem `--release`, para repetir os mesmos bytes).

Passes de um quadro, em ordem (`renderer.rs`):

1. `brdf table` (uma vez) e `sky light` (quando o céu muda).
2. `sun shadows` (4 cascatas) e `local shadows` (até 16 camadas).
3. `prepass`: profundidade, normal, rugosidade e movimento.
4. `occlusion` e `occlusion blur`; `reflections` e `reflections blur`, que leem o quadro anterior.
5. `scene`: malhas, com profundidade `Equal`, e céu.
6. `fog` (meia resolução) e `fog blend`.
7. `temporal`: TAA. Não há MSAA. Com `Resolution` menor que `Native`, `upscale` toma o lugar dele e amplia; os passes daqui em diante são do tamanho final. Com `Upscaler::Dlss`, `dlss` toma o lugar dos dois. Ver `docs/M10.md`.
8. `bloom down` e `bloom up`.
9. `tonemap`: AgX, para a tela.
10. `sprites`: sprites, direto no alvo sRGB, para manter as cores da imagem. Só existe se houver sprites.
11. `overlay`: textos e caixas da interface sobre a imagem final. Só existe se houver itens.

Com `Lighting::Traced`, `bend meshes`, `structures` e os `probe *` vêm antes do `prepass`. `diffuse *` troca `occlusion`, e `mirror *` troca `reflections`. Ver `docs/M8.md`.

Com `Scene::backdrop` (cena com `Camera2d`), nenhum passe 3D roda: só `sprites` e `overlay`. Ver `docs/M9.md`.


- `graph.rs` roda os passes na ordem em que são declarados. A partir do que cada um lê e escreve, deduz limpeza, uso das texturas e timestamps. Para acrescentar um passe, use `Graph::pass` com um `PassSpec`; os outros não mudam. Trabalho que não é passe, como a montagem das estruturas de raio, usa `Graph::work`. O que uma biblioteca de fora grava, como o DLSS, usa `Graph::lend`: os comandos dela vão no mesmo envio, logo depois dos anteriores.
- `clusters.rs` roda na CPU. Cada cluster de 16×9×24 guarda uma máscara de 256 bits com as luzes que o alcançam.
- `temporal.rs` guarda o histórico. Ele é descartado quando mudam o tamanho, a resolução, a projeção ou `Camera.shot`. Objetos móveis precisam de `key` único e estável; a cena já cuida disso.
- A captura (`shot`) desenha 16 amostras com a cena parada e faz a média; com reflexos, mais 4 quadros antes. É repetível byte a byte.
- `renderer/bake.rs` pré-calcula a luz indireta com sondas desenhadas na GPU.
- `environment.rs` gera a tabela 2D do céu (256×32) e 3 coeficientes de irradiância, só quando o céu muda.

## Cenas

O código fica em `quilha-engine/src/scene`. Exemplo completo: `demos/basic/scenes/demo.ron`. Um trecho:

```ron
(
    version: 1,
    entities: [
        (
            id: "lamp",
            name: "Lamp",
            parent: "table",
            components: [
                Transform(position: (0.0, 1.0, 0.0)),
                Shape(Sphere),
            ],
        ),
    ],
)
```

- `id` é único, legível (`a-z`, `0-9` e `-`) e nunca muda. `parent` e os comandos usam o `id`; renomear altera só `name`.
- Rotação em graus: X inclina, Y gira, Z rola. A câmera inclina de -90 a 90 e não rola. Há no máximo uma `Camera`, um `Sun` e um `Sky` por cena; o que faltar usa o padrão do renderer.
- Campo omitido assume o padrão. Ao salvar, todos os campos são escritos em ordem fixa e **os comentários se perdem**.
- `PointLight` e `SpotLight` exigem `Transform`. A cor é a irradiância a 1 m. `range` é a distância em que a luz some e não segue a escala. O spot aponta para `-Z` local; `inner_angle` e `outer_angle` são graus a partir do eixo, com inner <= outer. `shadows: true` pede uma camada de sombra.
- `Camera.exposure` em EV: cada unidade dobra a luz. `Sun.shadow_distance` é a distância, em metros, com sombra; 0 desliga.
- `Camera.bloom` (0 a 1): parte da imagem espalhada em volta do que brilha.
- `Fog`: névoa que mostra os feixes de luz. Substitui a `haze_distance`, mesmo com `density: 0`. No máximo uma por cena.
- `LightVolume` e `ReflectionProbe`: caixas (cubo unitário do `Transform`, com `scale` em metros) para interiores. Ajuste a caixa ao interior da sala. Há no máximo 1 volume e 8 sondas por cena.
- `Material.metallic` (0 a 1) e `emissive` (cor que brilha, até 1000).
- `Surface(path: "../materials/bark.material.ron", parts: {"hull": "..."})` usa um material de arquivo e vence `Material`. `parts` troca uma parte do modelo, pelo nome do material no glTF.
- `*.material.ron` tem cor lisa, uma receita (casca, folha, terra, pedra, madeira, metal) ou imagens PNG. Normal com verde para cima (OpenGL); para DirectX, `flip_normal: true`. Código: `quilha-assets/src/recipe`, `material_file.rs` e `surfaces.rs`. Mudar o desenho de uma receita exige subir `RECIPE_VERSION`. Ver `docs/M13.md`.
- `Model(path: "../assets/boat.glb")` coloca um glTF na cena. O caminho parte da pasta do arquivo de cena e usa `/`; salvar a cena em outra pasta não o corrige, só avisa. Os modelos são carregados em `App::load`: um arquivo que surge depois disso não aparece e gera um aviso.

Luz pré-calculada:

- `quilha bake cena.ron` salva `cena.light` ao lado da cena. Sem o arquivo, a cena abre e recebe a luz do céu, que atravessa paredes, com um aviso.
- O `bake` só substitui um arquivo que seja de luz da Quilha.
- Refaça o `bake` ao mudar formas, modelos, materiais, luzes ou céu. `check` e `run` avisam quando a luz está velha. Um teste exige que `demos/model/scenes/room.light` esteja atual.
- Ela não muda em execução.

Fluxo: `texto ↔ Document → spawn → World → extract → render::Scene`.

- `Document` é a cena editada. Só muda por `Document::apply` e `apply_all`, com `Command`. Falha não altera nada.
- `World` (`bevy_ecs`) é a cena em execução. O jogo o altera à vontade, sem afetar o `Document`.
- `world.rs` é o único lugar que converte o ECS para o renderer.

Lista de comandos, para `apply`:

```ron
[
    Load(path: "demos/basic/scenes/demo.ron"),
    Create(name: "Lamp", parent: "spheres", components: [Shape(Sphere)]),
    SetComponent(entity: "lamp", component: Material(color: (0.9, 0.1, 0.1))),
    Save(path: "out/lamp.ron"),
]
```

Os outros são `Delete` (com os filhos), `Rename`, `Duplicate` (com os filhos), `Reparent` (`keep_place: true` mantém o lugar no mundo), `RemoveComponent`, `Undo` e `Redo`.

- A lista vale por inteiro: um erro desfaz tudo. Por isso `Save` só pode ser o último.
- `Save` só substitui o arquivo que o documento carregou, e só se ele não mudou. Para o resto, `overwrite: true`.
- `id`, `name` e `parent` têm até 200 caracteres; os outros textos, 1024. Uma cena acima de 16 MiB não é salva nem carregada.
- `SetComponent` troca o componente inteiro: campo omitido volta ao padrão.
- `Load` apaga o histórico e recusa descartar mudanças não salvas sem `discard_changes: true`.

Cenas 2D (`Camera2d`, `Sprite`, `SpriteAnimation` e os componentes `*2d`, `Hinge2d` e `Walker2d`):

- `Camera2d` torna a cena 2D: olha para `-Z`, de frente, e não aceita rotação. Componente 3D numa cena 2D dá `FlatScene`. Sprites numa cena 3D aparecem na frente.
- `Sprite.image` é PNG relativo à cena, com `/`. `columns` × `rows` são até 256 quadros no total. A imagem precisa dividir-se exatamente pela grade. Lado até 8192 px, e até 1 GiB de imagens por cena.
- A ordem é `layer`, depois `order`, depois a hierarquia. `Transform.position.z` não muda a ordem.
- Cena 2D não tem luz: `bake` recusa.
- `SpriteAnimation` exige `Sprite` na mesma entidade. `Hinge2d` exige `Body2d(Dynamic)`.
- Colisores e sprites são centrados na entidade; deslocamento é com filho.

Componente novo: uma struct em `component.rs`, com `///` em cada campo (vira a descrição do esquema) e limite em `#[reflect(@min..=max)]` (vale para o esquema e a validação). Depois, o nome em `components!` e o uso em `extract`. Novos entram no fim de `components!`: a ordem entra na chave da luz (`kind as u64`), e inserir antes invalida `room.light`. Componente que não entra na luz (os 2D, por exemplo) também vai na lista de `continue` de `light_file.rs`.

## Jogo

- Regras usam só o `Input` e o passo (`FIXED_DT`, 1/60 s), nunca o tempo real. A imagem interpola entre dois passos. Por isso um roteiro gravado (`run --record`) repete o jogo com `play`.
- Na física, nunca iterar `HashMap` nem query sem ordenar: a repetição depende da ordem.
- Teste de física não pode depender de um fio de cabelo: Windows e Linux podem dar resultados diferentes no mesmo roteiro. Confira com a posição inicial deslocada em centésimos de milímetro.
- 2D: `Stage::glide(entity)` marca que as regras moveram a entidade, e ela é desenhada entre os dois passos. `Stage::cut(entity)` é para quem foi colocado em outro lugar. `Stage::physics2d` e `Stage::walk2d` são os pares 2D de `physics` e `walk`; o `rapier2d` fica em `physics2d.rs` e `physics2d/slide.rs`. O deslizamento do personagem é nosso, porque o controlador do `rapier2d` erra rampas para a esquerda: teste toda regra dele nos dois sentidos. Ver `docs/M9.md`.
- Física atrás de `Physics`; o rapier fica em `physics.rs` e `character.rs`. `Body` (`Fixed`, `Dynamic`, `Kinematic`), `BoxCollider`, `BallCollider`, `CylinderCollider`, `MeshCollider`, `Walker` e `Animation` são componentes. `validate.rs` recusa combinações inválidas e diz como corrigir. Um `Walker` por cena. Use `MeshCollider` só em malha simples: milhares de triângulos em volta do personagem custam milissegundos por passo. Peça detalhada recebe caixas, como a plataforma da oficina. `bounce` é o quique (vale o maior dos dois que se tocam) e `rolling` freia a bola e o cilindro. O colisor é a forma na física: use o que mais se parece com o modelo (uma lata é um cilindro, não uma caixa).
- Esqueleto: `Scene::poses` leva as juntas de cada malha. O shader de vértice (`common.wgsl`, `bend`) lê influências e juntas de buffers de armazenamento (bindings 14 e 15). A pose anterior dá o vetor de movimento. Limites: 1024 ossos por pele, 256 clipes.
- Animação de outro arquivo: `Animation.file` aponta para um `.clip`, feito por `quilha import`. `adapt` (`quilha-assets/src/adapt.rs`) o ajusta ao esqueleto do modelo uma vez, ao carregar, e os personagens iguais dividem o resultado. Cena, jogo e pacote nunca abrem FBX. Osso com nome estranho: `modelo.glb.bones`, ao lado do modelo. Arquivo que só as regras usam não é carregado: junte os clipes com `--together`. Ver `docs/M12.md`.
- `Locomotion` (na entidade do `Model`, no `Walker` ou abaixo dele) escolhe parado, andar, correr, pular e cair pela velocidade do `Walker`. Cada clipe é um nome do modelo, `arquivo.clip` ou `arquivo.clip#Nome`. Não convive com `Animation`. `gait` (`quilha-assets/src/gait.rs`) mede a passada para os pés não deslizarem. Com os pacotes da Quaternius, use `Jog_Fwd_Loop` em `run`; `Sprint_Loop` desliza. Ver `docs/M12.md`.
- `Attach(bone: "RightHand")` prende a entidade a um osso do `Model` do pai. É só visual. `Reparent` com `keep_place` conta com os ossos só no editor.
- `PlayerView` (na `Camera` abaixo do `Walker`): pelos olhos, sem ver a própria cabeça, ou de trás, com V alternando. Durante o jogo, é ela que põe a câmera no lugar. `Sight` (`quilha-render`) diz se algo é visto por todos, só pela câmera ou só pelo resto.
- `Gestures` (junto do `Locomotion`): `attack` no botão esquerdo e `guard` no direito. O golpe empurra corpos dinâmicos. As regras leem `WalkerState::strike` no passo seguinte. Ver `docs/M12.md`.
- Ação nova entra no fim de `Action`: os roteiros gravados dependem disso.
- Pacotes de animação de terceiros não entram no repositório.
- Áudio fica mudo até `window_opened`. Teste e captura nunca tocam som.
- Luz da oficina: `workshop.light` vem do `bake` acima. `static_entities` deixa de fora o que se move (`Walker`, `Animation`, corpo dinâmico ou cinemático, e o que está abaixo deles). Mover um caixote não invalida a luz. `demos/workshop/tests/golden.rs` exige a luz atual.

## Editor

Detalhes, atalhos, medidas e limites do editor e do MCP: `docs/M7.md`.

- `Editor` (`state.rs`) só muda por `Editor::perform(Edit)` e não conhece janela nem widget. A interface fica em `ui/`.
- A cena muda por `Command`. Um arrasto é um `Draft`, que vira um `SetComponent` ao soltar.
- Testes usam `Harness` e acham os controles pelas marcas, como `inspector/Transform/position/x`. Controle novo recebe marca (`Pass::mark`). Um teste exige um controle por campo do esquema.
- Textos ficam em `texts/`, nos dois idiomas. Componente, campo ou opção nova entra em `texts/schema.rs`; `Problem` novo, em `texts/problem.rs` e em `problems()`. Os testes cobram.
- Alças: conta em `gizmo.rs`, mouse e desenho em `ui/handles.rs`, teclado em `ui/nudge.rs`. Cores, fontes e medidas em `ui/theme.rs`; ícones em `ui/icons.rs`; miniaturas em `thumbnails.rs`.
- `prefs.rs` guarda as preferências do usuário. Só a janela as usa: teste nunca lê nem grava. O `Editor` de um teste começa em português.
- Mudança na interface: `cargo test -p quilha-editor --test pictures -- --ignored`, e abra `out/editor-en-*.png` e `out/editor-pt-*.png`.
- A sala de prova é feita por `quilha-editor/tests/proof.rs` e por `quilha-mcp/tests/data/proof-room.json`. Os dois precisam dar `proof-room.ron` byte a byte.
- Cena com `Camera2d` abre de frente, sem perspectiva. Criar tem Caixa 2D, Bola 2D e Personagem 2D; "Nova cena 2D" cria a câmera. Imagens são `AssetKind::Image`. Textos novos vão em `texts/mod.rs` (nos dois idiomas) e os componentes em `texts/schema.rs`.
- Aba Animações: `ui/library.rs`, com pacotes em `packs.rs`. Importar chama o `quilha` ao lado do editor e grava em `characters`. `PUBLISHED` fica `false` até o dono autorizar a publicação dos pacotes. Imagens: teste `the_library`, em `tests/pictures.rs`.

## Instaladores e atualização

- Publicar é enviar uma tag `v1.2.3`, igual à versão do `Cargo.toml`. Só o dono autoriza. Passos em `docs/M11.md`.
- `update.rs` só acredita no que está assinado, e nunca é testado com a rede. A chave secreta nunca entra no repositório, em log ou em conversa.
- `installed`, ao lado do programa, diz que a cópia foi instalada. Uma cópia compilada aqui nunca se atualiza.

## MCP

- `desk.rs` tem o que cada ferramenta faz e não conhece o protocolo. `server.rs` expõe as ferramentas, e `guide.rs`, o texto que a IA lê.
- Todo caminho passa por `Project`. `apply` recusa `Load` e `Save`.
- Cena 2D: `guide.rs` tem o exemplo completo (`the_2d_example_is_a_whole_scene`). `seen_from` usa o `Camera2d`; cena sem câmera nenhuma enquadra os sprites de frente.
- Nada vai para stdout além do protocolo. Log e erros vão para stderr.

## Convenções

- Código e comentários em inglês; documentos em português.
- Metros, `+Y` para cima, câmera olhando para `-Z`, triângulos anti-horários, cores em RGB linear.
- Profundidade invertida: 1 perto, 0 no infinito. Comparação `GreaterEqual`, limpeza em 0.
- `wgpu` fica na 30 e `winit` na 0.30 até o `egui-wgpu` aceitar versões novas. Dependências só mudam entre marcos.
- Em shader, `globals.screen` é o tamanho desenhado e `globals.output`, o da imagem final.
- Structs enviadas à GPU precisam bater com as do WGSL.
- Unidades de luz são relativas, não lux nem lúmens. `Sun.color` e a cor das luzes usam a mesma escala.
- Tonemapping AgX (`tonemap.wgsl`), com contraste 1,2 e saturação 1,15. Mantém o matiz de luzes fortes e do ouro.
- Sombras locais: 16 camadas de 1024². Um spot usa 1, uma pontual 6. As excedentes iluminam sem sombra, com aviso no log.
- Até 256 luzes em vista. As que passam do limite não são desenhadas, com erro no log.
- UV começa no canto superior esquerdo. Cor base e emissão são texturas sRGB; normal, metálico e rugosidade são lineares.
- Arquivos importados não são confiáveis: um arquivo ruim gera erro, nunca pânico.
- Construa `Scene`, `Camera` e `MaterialData` com `..Default::default()`, pois ganham campos a cada marco.
- Sem `unsafe`, salvo em `quilha-experimental`; sem `unwrap` fora de testes. Mensagens de erro dizem a causa e como corrigir.
- Um recurso só entra quando a demo precisa dele.
- Código que vai para o pacote não usa `CARGO_MANIFEST_DIR`: só exemplos e testes usam.
- Pacote: `quilha package` antes de entregar um jogo. Ele confere caminhos pessoais e roda o resultado. `game.ron` é do Quilha; não edite. Ver `docs/M9.md`.

## Divisão do trabalho

Agentes em `.claude/agents/`, com modelo por tarefa e esforço médio. O teto é Opus.

| Agente | Modelo | Papel |
|---|---|---|
| `arquiteto` | Opus | Decide APIs e divide o marco |
| `renderer` | Opus | GPU e shaders |
| `runtime` | Sonnet | Loop, cenas, entrada, CLI, demos |
| `revisor` | Opus | Revisão independente, sem editar |
| `verificador` | Haiku | Roda as verificações |
| `documentador` | Haiku | Atualiza documentos |

- **Subagente** para peça pontual cujo resultado é necessário agora. **Sessão própria** para frente longa, em sua worktree.
- Dois agentes nunca escrevem nos mesmos arquivos ao mesmo tempo.
- Compilações pesadas uma por vez.
