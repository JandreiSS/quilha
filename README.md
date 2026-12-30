# Quilha

Engine de jogos em Rust, 2D e 3D, feita para ser usada por pessoas e por IA. O foco inicial é o 3D realista.

![Sala iluminada pelo sol que entra pela janela, com reflexos e luz indireta](docs/imagens/sala.jpg)

> **Em desenvolvimento.** A Quilha está na versão 0.1: formatos e APIs ainda podem mudar.

## Baixar

| Sistema | Arquivo |
|---|---|
| Windows 10 e 11 | [**Quilha-Setup.exe**](https://github.com/JandreiSS/quilha/releases/latest/download/Quilha-Setup.exe) |
| Linux de 64 bits (experimental) | [**Quilha-x86_64.AppImage**](https://github.com/JandreiSS/quilha/releases/latest/download/Quilha-x86_64.AppImage) |

- **Windows:** o instalador ainda não tem um certificado pago. Se aparecer "O Windows protegeu o computador", clique em **Mais informações** e em **Executar assim mesmo**. Não precisa da senha de administrador.
- **Linux:** permita a execução com `chmod +x Quilha-x86_64.AppImage` e abra o arquivo.
- A placa de vídeo precisa de Vulkan ou DirectX 12, com o driver atualizado.

O editor abre com as demos prontas para mexer: escolha uma cena e clique em **Testar**. Quando houver uma versão nova, ele avisa e se atualiza.

## O que ela já faz

- **3D realista:** materiais PBR, sombras, reflexos, névoa, bloom e luz indireta pré-calculada.
- **Ray tracing opcional:** luz indireta e reflexos por raios, em placas compatíveis, com Vulkan. Nas outras, vale a luz pré-calculada.
- **Mais quadros por segundo:** o 3D pode ser desenhado em resolução menor e ampliado pela própria Quilha, sem depender da marca da placa. O DLSS da NVIDIA é opcional.
- **2D:** sprites, animação por quadros, camadas, física e personagem de plataforma.
- **Jogo:** física, personagem, animação com esqueleto, áudio, menus e gravação de partidas para repetir em testes.
- **Editor visual:** hierarquia, inspetor, alças, arquivos, desfazer e teste do jogo, em português e inglês.
- **Aberta à IA:** um servidor MCP permite que uma IA crie, altere, valide e veja as cenas.
- **Cenas em texto:** arquivos RON legíveis, que também podem ser alterados pela linha de comando.
- **Empacotamento:** um comando monta a pasta do jogo, pronta para entregar. A Quilha instalada faz isso sem o Rust: veja [como](docs/M11.md#exportar-um-jogo-sem-o-rust).
- **Instaladores:** para Windows e Linux, com atualizações assinadas.

| Oficina, demo 3D | Bosque, demo 2D |
|---|---|
| ![Oficina com bancada, caixotes e um boneco de madeira](docs/imagens/oficina.jpg) | ![Personagem com lanterna em um bosque ao entardecer](docs/imagens/bosque.jpg) |

![Editor da Quilha com a oficina aberta](docs/imagens/editor.jpg)

## Compilar do código-fonte

Você precisa de:

- [Git](https://git-scm.com/) e [Rust](https://rustup.rs/). A versão certa do Rust é escolhida pelo projeto.
- No Windows, as ferramentas de C++ do Visual Studio, que o instalador do Rust oferece.
- No Linux, `libasound2-dev`.
- Uma placa de vídeo com Vulkan ou DirectX 12.

```text
git clone https://github.com/JandreiSS/quilha.git
cd quilha
cargo run --release -- run workshop
```

A primeira compilação leva alguns minutos. Outros comandos:

```text
cargo run --release -- run grove
cargo run --release -p quilha-editor -- demos/workshop/scenes/workshop.ron
cargo fetch --locked
cargo run --release -- package demos/grove/scenes/grove.ron --name "Bosque" --out out/bosque
cargo build --release -p quilha-mcp
```

Eles abrem o bosque, abrem a oficina no editor, baixam as bibliotecas que faltam, montam um jogo para entregar e compilam o servidor MCP.

| Demo | Controles |
|---|---|
| Oficina | WASD anda, o mouse olha, Shift corre, Espaço pula, E usa ou pega, Esc pausa |
| Bosque | A e D andam, Shift corre, Espaço pula, Esc pausa |

## Sistemas

| Sistema | Situação |
|---|---|
| Windows | Desenvolvida e testada no Windows 11, com uma placa NVIDIA. O Windows 10 não foi testado |
| Linux | Compila e passa por testes automáticos, mas ainda não foi testada com janela e placa de vídeo |
| macOS, celular, consoles e web | Fora dos planos atuais |

Testou em outra placa ou no Linux? Conte o resultado em uma [issue](https://github.com/JandreiSS/quilha/issues).

## Documentação

- [Plano e marcos](docs/PLANO.md)
- [Física, personagem e jogo](docs/M6.md)
- [Editor e servidor MCP](docs/M7.md)
- [Ray tracing](docs/M8.md)
- [2D e empacotamento](docs/M9.md)
- [Resolução, ampliação e DLSS](docs/M10.md)
- [Instaladores e atualizações](docs/M11.md)
- [Comandos, arquitetura e convenções](CLAUDE.md)

## Licença

A Quilha pode ser usada sob a licença [MIT](LICENSE-MIT) ou a [Apache 2.0](LICENSE-APACHE), à sua escolha. Jogos feitos com ela são seus e podem ser vendidos.

As bibliotecas e as fontes incluídas mantêm as próprias licenças. Salvo aviso em contrário, contribuições enviadas ao projeto ficam sob as mesmas duas licenças, sem condições adicionais.
