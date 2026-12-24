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
```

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
quilha-engine  trait App, janela, entrada, câmera livre e captura sem janela
quilha-cli     comando `quilha`
demos/basic   ambiente inicial e exemplo de uso
demos/model   mostra um glTF e leva o modelo importado ao renderer
```

Um `App` tem `load` (opcional: envia recursos à GPU uma vez), `update` (entrada e tempo) e `view` (o que desenhar). `run` o executa em uma janela e `capture`, sem janela, com passo fixo. O mesmo `Renderer` atende aos dois.

`Renderer::add_mesh`, `add_texture` e `add_material` devolvem identificadores tipados, usados em `Scene::meshes`. Os recursos duram tanto quanto o renderer. O barco da demo é gerado por `cargo run -p demo-model --example make_boat`.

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
