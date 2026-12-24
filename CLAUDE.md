# Quilha

Engine de jogos em Rust, 2D e 3D, com foco inicial em 3D realista e feita para ser operada por pessoas e por IA. Plano e marcos: `docs/PLANO.md`. O jogo de RPG do dono é um projeto separado: nada dele entra aqui.

## Comandos

```text
cargo run                                   abre a demo básica
cargo run -- run triangle                   abre outra cena
cargo run -- run model                      abre o modelo glTF da demo (um barco)
cargo run -- run model --file caminho.glb   abre outro modelo, .gltf ou .glb
cargo run -- run model-ortho                o mesmo modelo, sem perspectiva
cargo run -- shot demo --out out/demo.png   desenha sem janela e salva a imagem
cargo run -- info                           mostra a GPU em uso

cargo run -- run cena.ron                   abre um arquivo de cena (`shot` também aceita)
cargo run -- check cena.ron                 valida a cena e seus modelos e lista os erros
cargo run -- inspect cena.ron --json        mostra a cena em JSON; sem `--json`, em árvore
cargo run -- schema                         componentes, campos, limites e descrições em JSON
cargo run -- apply comandos.ron             executa uma lista de comandos
```

Dados saem em stdout; log e erros, em stderr. Erro termina com código diferente de 0.

Nas demos: WASD move, Q e E descem e sobem, Shift acelera, botão direito do mouse olha, Esc fecha.

Variáveis:

- `QUILHA_LOG=debug`: log.
- `WGPU_BACKEND=dx12`: backend gráfico; o padrão é Vulkan.
- `QUILHA_SHADER_DIR=crates/quilha-render/src/shaders`: lê `scene.wgsl` e `triangle.wgsl` dessa pasta e aplica cada edição na janela aberta. Um shader inválido vira erro no log e o anterior continua em uso. Sem a variável, valem os shaders embutidos.

## Verificação

Antes de dar algo como pronto:

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
QUILHA_REQUIRE_GPU=1 cargo test --workspace
```

- Mudança visual: gere a imagem com `shot`, **abra e olhe**. Se for intencional, atualize as referências com `QUILHA_UPDATE_GOLDEN=1 cargo test -p demo-basic` (ou `demo-model`).
- As referências em `demos/*/tests/golden` foram geradas em uma NVIDIA com Vulkan e podem variar em outra GPU.
- Nunca clique nem digite em janelas reais enquanto o dono usa o PC. Para conferir a janela, apenas capture a tela.

## Arquitetura

```text
quilha-core    log e tempo
quilha-render  GPU, malhas, texturas, materiais, shaders e cena a desenhar; não conhece janela, entrada nem jogo
quilha-assets  importa glTF e GLB para dados de CPU; não conhece a GPU
quilha-engine  trait App, janela, entrada, câmera livre, captura sem janela, cenas e envio de modelos à GPU
quilha-cli     comando `quilha`
demos/basic   ambiente inicial e exemplo de uso
demos/model   mostra um glTF, sozinho ou em uma cena (`scenes/harbor.ron`)
```

Um `App` tem `load` (opcional: envia recursos à GPU uma vez), `update` (entrada e tempo) e `view` (o que desenhar). `run` o executa em uma janela e `capture`, sem janela, com passo fixo. O mesmo `Renderer` atende aos dois.

`Renderer::add_mesh`, `add_texture` e `add_material` devolvem identificadores tipados, usados em `Scene::meshes`. Os recursos duram tanto quanto o renderer. `upload_model` envia um modelo importado e devolve o que pôr em `Scene::meshes`. O barco da demo é gerado por `cargo run -p demo-model --example make_boat`.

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
- `Model(path: "../assets/boat.glb")` coloca um glTF na cena. O caminho parte da pasta do arquivo de cena e usa `/`; salvar a cena em outra pasta não o corrige, só avisa. Os modelos são carregados em `App::load`: um arquivo que surge depois disso não aparece e gera um aviso.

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

Os outros são `Delete` (com os filhos), `Rename`, `Reparent`, `RemoveComponent`, `Undo` e `Redo`.

- A lista vale por inteiro: um erro desfaz tudo. Por isso `Save` só pode ser o último.
- `SetComponent` troca o componente inteiro: campo omitido volta ao padrão.
- `Load` apaga o histórico e recusa descartar mudanças não salvas sem `discard_changes: true`.

Componente novo: uma struct em `component.rs`, com `///` em cada campo (vira a descrição do esquema) e limite em `#[reflect(@min..=max)]` (vale para o esquema e a validação). Depois, o nome em `components!` e o uso em `extract`.

## Convenções

- Código e comentários em inglês; documentos em português.
- Metros, `+Y` para cima, câmera olhando para `-Z`, triângulos anti-horários, cores em RGB linear.
- Profundidade invertida: 1 perto, 0 no infinito. Comparação `GreaterEqual`, limpeza em 0.
- `wgpu` fica na 30 e `winit` na 0.30 até o `egui-wgpu` aceitar versões novas. Dependências só mudam entre marcos.
- Structs enviadas à GPU precisam bater com as do WGSL.
- UV começa no canto superior esquerdo. Cor base e emissão são texturas sRGB; normal, metálico e rugosidade são lineares.
- Arquivos importados não são confiáveis: um arquivo ruim gera erro, nunca pânico.
- Construa `Scene`, `Camera` e `MaterialData` com `..Default::default()`, pois ganham campos a cada marco.
- Sem `unsafe`; sem `unwrap` fora de testes. Mensagens de erro dizem a causa e como corrigir.
- Um recurso só entra quando a demo precisa dele.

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
