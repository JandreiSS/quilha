# Plano da Game Engine

Status: **aprovado em 23/12/2026**. Nome: **Quilha** (prefixo `quilha-`).

## 1. Objetivo

Engine própria em Rust, modular, capaz de servir jogos 2D e 3D, operável por pessoas e por IA. O foco inicial é 3D realista. Uma **demo básica e neutra** valida a engine e serve de ambiente inicial. O RPG de mundo fechado é um projeto posterior e não faz parte deste plano.

### Fora do escopo inicial

- Paridade com a Unreal, incluindo equivalentes a Nanite e Lumen
- Consoles, celular, web e macOS
- Mundo aberto, terreno, streaming e multiplayer
- Importação de FBX (o Blender converte para glTF)

## 2. Princípios

1. Cada marco termina em algo executável e verificável por comando.
2. Um recurso só entra na engine quando a demo precisa dele.
3. Tudo que o editor faz também pode ser feito por API, linha de comando e IA.
4. O estado do projeto fica em texto legível. Binários são apenas assets e cache.
5. Bibliotecas externas ficam atrás de interfaces nossas quando trocá-las for plausível (GPU, física, áudio). O ECS é exceção: será usado diretamente.

## 3. Tecnologias

Versões consultadas no crates.io em 23/12/2026.

| Área | Escolha | Observação |
|---|---|---|
| GPU | `wgpu` 30.x | **Não usar a 31 ainda**: `egui-wgpu` 0.38 exige `wgpu` ^30 |
| Janela | `winit` 0.30.x | A 0.31 está em beta, e o `egui-wgpu` pede ^0.30 |
| Shaders | WGSL | Recarga em tempo de execução |
| ECS | `bevy_ecs` 0.20 e `bevy_reflect` | Sem o restante da Bevy |
| Matemática | `glam` | Versão alinhada com as demais dependências no M0 |
| Física | `rapier3d` 0.36, depois `rapier2d` | Passo fixo |
| Áudio | `kira` 0.12 | |
| Modelos | `gltf` 1.4 | glTF e GLB |
| Cenas | RON com `serde` | Formato versionado |
| Editor | `egui` 0.38 | Aplicação separada |
| IA | `rmcp` 3.x | Servidor MCP |

No Windows, o backend padrão será **Vulkan**. No `wgpu` 30, ray query é experimental e documentado apenas para Vulkan. DX12 fica como alternativa sem ray tracing.

## 4. Arquitetura

Começar com poucas crates e dividir quando houver motivo real:

```text
crates/
  quilha-core      tempo, erros, log, matemática
  quilha-render    GPU, render graph, materiais, passes (não conhece o ECS)
  quilha-assets    importação, identificadores, cache, recarga
  quilha-engine    ECS, cenas, comandos, física, entrada, áudio, loop
  quilha-cli       executar, validar, capturar, inspecionar
  quilha-mcp       comandos expostos para IA (M7)
  quilha-editor    interface visual (M7)
demos/
  basic           ambiente inicial da engine, aberto por `cargo run`
```

Fluxo de dados: `cena em texto → ECS → extração → renderer → janela ou imagem`.

### Renderer

- Forward+ em clusters, com pré-passe de profundidade, normais, rugosidade e vetores de movimento.
- O pré-passe viabiliza oclusão de ambiente, reflexos e antisserrilhamento temporal sem um G-buffer completo.
- Render graph simples a partir do M4, para que novos efeitos sejam passes isolados.
- HDR linear do início ao fim, com unidades de luz relativas (não são lux nem lúmens, no M4) e exposição.
- Níveis de qualidade conforme os recursos da GPU.

### Camada para IA

- **Comandos:** operações tipadas, como criar entidade, alterar componente, carregar cena e desfazer. É o único caminho de edição.
- **Esquemas:** gerados a partir dos componentes, com nome, tipo, limites e descrição.
- **Observação:** estado em JSON, captura de imagem, métricas e logs estruturados.
- **Execução sem janela:** roda N quadros com passo fixo e semente definida.
- **Erros acionáveis:** arquivo, local, causa e correção sugerida.
- **Segurança:** o MCP atua somente dentro da pasta do projeto e não executa comandos do sistema.

Interface pretendida:

```text
quilha run cena.ron
quilha check cena.ron
quilha shot cena.ron --frames 60 --out imagem.png
quilha inspect cena.ron --json
```

### Lógica de jogo

Rust no início. A escolha de scripting (WASM ou Lua) fica para depois do M6, quando a demo mostrar o que precisa de iteração rápida.

### 2D

O núcleo não pressupõe 3D: câmera ortográfica já no M2. Sprites, atlas e `rapier2d` entram no M9.

## 5. Marcos

| Marco | Entrega | Pronto quando |
|---|---|---|
| **M0 Fundação** | Git, workspace, log, erros, CI, regras no `CLAUDE.md` | Compila, testes e `clippy` passam sem avisos |
| **M1 Triângulo e demo** | Janela, GPU, redimensionamento, renderização sem janela, demo básica com câmera livre | O mesmo quadro aparece na janela e em `quilha shot`, e um teste compara a imagem |
| **M2 Malhas** | Câmera ortográfica, texturas, glTF, recarga de shaders | Um modelo glTF é exibido e navegável |
| **M3 Cenas e comandos** | ECS, hierarquia, cenas RON, comandos, esquemas | A cena é criada por comandos, salva, recarregada e idêntica |
| **M4 Realismo base** (concluído) | Render graph, PBR, HDR, luz por imagem, luzes em clusters, sombras, tonemapping | Cena de referência aprovada visualmente e medida em CPU e GPU. Ver `docs/M4.md` |
| **M5 Realismo de interiores** (concluído) | Oclusão de ambiente, TAA, bloom, reflexos, névoa, iluminação indireta pré-calculada | Sala fechada convincente a 60 FPS em 1440p na RTX 4070 Ti. Ver `docs/M5.md` |
| **M6 Fatia jogável** (concluído) | Física, entrada, áudio, animação, interface de jogo | Uma sala de demonstração com personagem, porta e objetos físicos. Ver `docs/M6.md` |
| **M7 Editor e MCP** (concluído) | Hierarquia, inspetor, gizmos, assets, desfazer, servidor MCP | Uma pessoa e uma IA montam a mesma sala, cada uma pelo seu caminho. Ver `docs/M7.md` |
| **M8 Ray tracing** (concluído) | Iluminação global e reflexos com ray query, opcionais | Ganho visual medido, com alternativa funcional sem ray tracing. Ver `docs/M8.md` |
| **M9 2D e distribuição** (concluído) | Sprites, `rapier2d`, empacotamento, Linux | Uma demo 2D e a demo 3D empacotadas. Ver `docs/M9.md` |
| **M10 DLSS** (concluído) | Imagem desenhada em resolução menor e ampliada pelo DLSS, opcional | Ganho de tempo medido com ray tracing em 1440p, sem rastro visível, com alternativa funcional sem DLSS. Ver `docs/M10.md` |
| **M11 Instaladores** (concluído) | Instaladores para Windows e Linux e atualização pelo editor | Qualquer pessoa instala por um link, cria e exporta um jogo sem o Rust, e recebe as versões novas assinadas. Ver `docs/M11.md` |
| **M12 Personagens** (em andamento) | Importar do Mixamo, pacotes livres, adaptar animações entre personagens e criar novas no editor | Um personagem usa animações de duas fontes e uma feita no editor, na versão instalada. Ver `docs/M12.md` |
| **M13 Materiais** (feito; falta a prova na versão instalada) | Criar e editar materiais no editor, com texturas prontas ou geradas (casca, folha, terra, pedra), salvos em arquivo e reutilizáveis | Uma cena troca todos os seus materiais sem sair da Quilha. Ver `docs/M13.md` |
| **M14 Terreno** (pedido em 31/12/2026) | Esculpir, alisar e pintar o chão com materiais, com física e detalhe conforme a distância | Um terreno feito no editor é percorrido pelo personagem |
| **M15 Árvores e vegetação** (pedido em 31/12/2026) | Gerar árvores por receita (altura, idade, galhos, casca, folhas), com vento, versões leves para longe e pincel para espalhar; depois, arbustos, grama e pedras | Um bosque 3D feito só na Quilha. Referência do dono: [TreeGen Studio](https://github.com/SamG-Coder/ProcThreeTree), licença MIT |

Os detalhes de cada marco são definidos quando o anterior termina.

## 6. Primeira entrega: M0 e M1

1. Iniciar o Git, `.gitignore`, workspace, `rust-toolchain.toml` e versões centralizadas.
2. Criar somente `quilha-core`, `quilha-render`, `quilha-engine`, `quilha-cli` e `demos/basic`.
3. Configurar log estruturado, erros, formatação, `clippy` e CI.
4. Inicializar a GPU separada da janela, para servir aos dois modos.
5. Desenhar o triângulo em uma textura e apresentá-la na janela.
6. Implementar `quilha shot` e o teste por imagem, com tolerância.
7. Tratar redimensionamento, minimização e perda da superfície.
8. Criar a demo básica: piso com grade, cubo, esferas, sol, céu e câmera livre.
9. Documentar no `CLAUDE.md` a arquitetura, os comandos e as convenções.

### Ambiente inicial: o que as outras engines fazem

| Engine | Ponto de partida | O que adotamos |
|---|---|---|
| [Unity (URP)](https://docs.unity3d.com/Manual/urp/scene-templates.html) | Cena básica só com câmera e luz | Câmera e sol sempre presentes |
| [Unreal](https://dev.epicgames.com/documentation/en-us/unreal-engine/level-designer-quick-start-in-unreal-engine) | Guia inicial monta piso, luz direcional e céu | Piso, sol e céu na cena inicial |
| [Godot](https://docs.godotengine.org/en/stable/tutorials/3d/introduction_to_3d.html) | O editor mostra sol e ambiente de prévia se a cena não tiver | Cena nunca abre preta: luz e céu têm padrão |
| [Bevy](https://bevy.org/examples/3d-rendering/3d-scene) | Exemplo com base, cubo, luz e câmera, em pouco código | Demo curta, legível como exemplo de uso |

## 7. Verificação

- **A cada mudança:** `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`.
- **Imagem:** comparação com tolerância. Referências por GPU, pois o resultado varia entre fabricantes.
- **Desempenho:** cena fixa, com tempos de CPU e GPU registrados a partir do M4.

## 8. Frentes de trabalho

Agentes, modelos e regras estão no `CLAUDE.md`. Cada frente longa vira uma sessão própria:

| Frente | Marcos | Modelo |
|---|---|---|
| Gráficos | M2, M4, M5, M8 | Opus |
| Runtime e cenas | M3, M6 | Opus no projeto, Sonnet na implementação |
| Editor e IA | M7 | Opus no projeto, Sonnet na implementação |
| 2D e distribuição | M9 | Sonnet |

O render graph saiu do M3 para a frente de gráficos, porque pertence ao `quilha-render`.

M2 e M3 podem andar em paralelo depois do M1. A sessão principal integra, revisa e trata das decisões com o dono.

## 9. Riscos

| Risco | Resposta |
|---|---|
| Escopo infinito | Princípio 2 e lista fora do escopo |
| Mudanças frequentes em `wgpu`, `egui` e `bevy_ecs` | Versões fixas, atualização apenas entre marcos |
| Ray query experimental | Nenhum marco antes do M8 depende dele |
| Realismo limitado por assets | Usar assets PBR prontos, com licença verificada |
| Editor consumir o projeto | Só começa depois da fatia jogável |

## 10. Decisões aprovadas

1. Bibliotecas maduras na base, com renderer, cenas, comandos e editor próprios.
2. Windows primeiro, Linux no M9.
3. Fatia jogável antes do editor.
4. O repositório contém a engine e suas demos. O RPG não entra agora.
5. Nome Quilha: a peça que sustenta o navio inteiro. O nome anterior, Rivet, já era usado por outra engine. As crates ficam com `publish = false` até haver decisão de publicar.
6. DLSS depois do M9, para compensar o custo do ray tracing (28/12/2026). Só existe em placas NVIDIA RTX, e o kit da NVIDIA tem licença própria: baixá-lo, e qualquer `unsafe` novo, dependem de aprovação.
7. Repositório público no GitHub, com no máximo um envio por dia: os commits ficam locais até lá (29/12/2026).
