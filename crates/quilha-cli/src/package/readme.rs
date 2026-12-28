//! `LEIA-ME.txt`, for who plays: how, what is needed and where the log is.

use std::path::Path;

use quilha_engine::scene::{ComponentKind, Document};

/// The controls of the game of the scene, as `demo_catalog::open_game` chooses it.
fn controls(document: &Document, scene: &Path) -> &'static [(&'static str, &'static str)] {
    let two_dimensional = document
        .entities()
        .iter()
        .any(|entity| entity.component(ComponentKind::Walker2d).is_some());
    if scene == Path::new(demo_workshop::SCENE) {
        &[
            ("Andar", "W, A, S, D ou setas"),
            ("Correr", "Shift"),
            ("Pular", "Espaço"),
            ("Usar, pegar ou soltar", "E"),
            ("Olhar", "mouse"),
            ("Pausar e abrir o menu", "Esc"),
            (
                "No menu, escolher",
                "W e S, ou setas para cima e para baixo",
            ),
            ("No menu, volume", "A e D, ou setas para os lados"),
            ("No menu, confirmar", "Enter ou clique esquerdo"),
        ]
    } else if scene == Path::new(demo_grove::SCENE) {
        &[
            ("Andar", "A e D, ou setas"),
            ("Correr", "Shift"),
            ("Pular", "Espaço"),
            ("Pausar e abrir o menu", "Esc"),
            (
                "No menu, escolher",
                "W e S, ou setas para cima e para baixo",
            ),
            ("No menu, volume", "A e D, ou setas para os lados"),
            ("No menu, confirmar", "Enter ou clique esquerdo"),
        ]
    } else if two_dimensional {
        &[
            ("Andar", "setas ou A e D"),
            ("Correr", "Shift"),
            ("Pular", "Espaço"),
            ("Pausar", "Esc"),
        ]
    } else {
        &[
            ("Andar", "W, A, S, D ou setas"),
            ("Correr", "Shift"),
            ("Pular", "Espaço"),
            ("Olhar", "mouse"),
            ("Pausar", "Esc"),
        ]
    }
}

pub(super) fn readme(name: &str, document: &Document, scene: &Path) -> String {
    let mut text = format!("{name}\n\nPara jogar, abra o programa {name} desta pasta.\n");
    text.push_str("Mantenha o programa junto do game.ron e da pasta data.\n\nControles\n\n");
    for (action, keys) in controls(document, scene) {
        text.push_str(&format!("  {action}: {keys}\n"));
    }
    text.push_str(
        "\nPara sair, feche a janela (ou use Sair no menu, se houver).\n\nRequisitos\n\n",
    );
    text.push_str(if cfg!(windows) {
        "  Windows 10 ou 11 de 64 bits, placa de vídeo com Vulkan ou DirectX 12 e driver\n  \
         atualizado.\n  O programa não é assinado: se o Windows avisar, escolha \"Mais \
         informações\" e\n  \"Executar assim mesmo\".\n"
    } else {
        "  Linux de 64 bits, placa de vídeo com driver Vulkan e a biblioteca libasound2.\n  \
         Precisa de uma glibc igual ou mais nova que a da máquina que fez o pacote.\n"
    });
    text.push_str(
        "\nSe algo der errado\n\n  O programa grava log.txt nesta pasta e, se não conseguir \
         abrir, erro.txt.\n  Se a pasta não aceitar escrita, eles ficam na pasta temporária, \
         com o nome\n  quilha-log.txt e quilha-erro.txt.\n\nLicenças: LICENCAS.txt e a pasta \
         licencas.\n",
    );
    if cfg!(windows) {
        text = text.replace('\n', "\r\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_controls_are_those_of_the_game() {
        let document = |components: &str| {
            let text = format!("(version: 1, entities: [(id: \"a\", components: [{components}])])");
            Document::from_ron(&text, Path::new("a.ron")).unwrap()
        };
        let plain = document("");
        let workshop = readme("O", &plain, Path::new(demo_workshop::SCENE));
        assert!(workshop.contains("pegar ou soltar"), "{workshop}");
        let other = readme("O", &plain, Path::new("a.ron"));
        assert!(!other.contains("pegar") && other.contains("mouse"));
        let flat = readme("Bosque", &document("Walker2d()"), Path::new("a.ron"));
        assert!(
            flat.contains("setas ou A e D") && !flat.contains("mouse"),
            "{flat}"
        );
        assert!(flat.contains("abra o programa Bosque"));
        let grove = readme("Bosque", &plain, Path::new(demo_grove::SCENE));
        assert!(grove.contains("No menu, volume") && !grove.contains("mouse"));
    }
}
