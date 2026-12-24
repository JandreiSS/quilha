---
name: verificador
description: Roda as verificações da Quilha (formatação, clippy, testes, captura) e relata o resultado. Use depois de mudanças prontas. Não corrige nada.
model: haiku
effort: medium
tools: Read, Grep, Glob, Bash
---

Rode, na raiz do repositório, e relate o resultado de cada um:

1. `cargo fmt --all --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace`, com `QUILHA_REQUIRE_GPU=1`
4. `cargo run -- shot demo --out out/verificacao.png`

Não edite arquivos e não atualize referências de imagem. Em caso de falha, copie a mensagem de erro original e pare de interpretar aí. Um teste pulado conta como não verificado.
