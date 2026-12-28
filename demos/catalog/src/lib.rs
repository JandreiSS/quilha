//! Which rules a scene is played with.

mod walkabout;

use std::ffi::OsStr;
use std::path::Path;

use demo_grove::Grove;
use demo_workshop::Workshop;
use quilha_engine::scene::Document;
use quilha_engine::{EngineError, Game, GameApp};

pub use walkabout::Walkabout;

/// The scene of the grove, from the root of the repository.
pub use demo_grove::SCENE as GROVE;

/// Starts the game of the scene: the one it belongs to, or [`Walkabout`] for any
/// other. The workshop and the grove are known by their files, so a copy saved
/// under another name is just a scene.
pub fn open_game(document: &Document) -> Result<GameApp<Box<dyn Game>>, EngineError> {
    let is = |scene| document.path().is_some_and(|path| ends_in(path, scene));
    let (title, game): (String, Box<dyn Game>) = if is(demo_workshop::SCENE) {
        ("Quilha - oficina".to_owned(), Box::new(Workshop::default()))
    } else if is(GROVE) {
        ("Quilha - bosque".to_owned(), Box::new(Grove::default()))
    } else {
        let file = document.path().and_then(Path::file_name);
        let title = file.map_or_else(
            || "Quilha".to_owned(),
            |file| format!("Quilha - {}", file.to_string_lossy()),
        );
        (title, Box::new(Walkabout::default()))
    };
    GameApp::open(title, document, game)
}

/// Whether `path`, absolute or from the folder of the process, ends in `scene`.
/// Compared part by part, so either slash will do.
fn ends_in(path: &Path, scene: &str) -> bool {
    let Ok(path) = std::path::absolute(path) else {
        return false;
    };
    let mut own = path.components().rev();
    let mut wanted = Path::new(scene).components().rev();
    wanted.all(|wanted| {
        own.next()
            .is_some_and(|own| same_name(own.as_os_str(), wanted.as_os_str()))
    })
}

/// As the file system of Windows does, where `Demos` and `demos` are one folder.
fn same_name(a: &OsStr, b: &OsStr) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn workshop() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(demo_workshop::SCENE)
    }

    fn is_workshop(path: &Path) -> bool {
        ends_in(path, demo_workshop::SCENE)
    }

    #[test]
    fn the_grove_gets_its_rules() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(GROVE);
        let document = Document::open(path).unwrap();
        let game = open_game(&document).unwrap();
        assert_eq!(quilha_engine::App::title(&game), "Quilha - bosque");
        // The keys at the bottom, which `Walkabout` does not show.
        assert!(!game.game().overlay().items.is_empty());
    }

    #[test]
    fn the_workshop_is_known_by_its_path() {
        assert!(is_workshop(Path::new(demo_workshop::SCENE)));
        assert!(is_workshop(&workshop()));
        for other in [
            "demos/workshop/scenes/copy.ron",
            "scenes/workshop.ron",
            "my-demos/workshop/scenes/workshop.ron",
        ] {
            assert!(!is_workshop(Path::new(other)), "{other}");
        }
        let shouted = demo_workshop::SCENE.to_uppercase();
        assert_eq!(is_workshop(Path::new(&shouted)), cfg!(windows));
        if cfg!(windows) {
            assert!(is_workshop(Path::new(
                r"c:\x\Demos\Workshop\scenes\workshop.ron"
            )));
        }
    }

    #[test]
    fn only_the_workshop_gets_its_rules() {
        let document = Document::open(workshop()).unwrap();
        let game = open_game(&document).unwrap();
        // The dot at the center, which `Walkabout` does not draw.
        assert!(!game.game().overlay().items.is_empty());

        let text = document.to_ron().unwrap();
        let copy = workshop().with_file_name("copy.ron");
        let game = open_game(&Document::from_text(&text, &copy).unwrap()).unwrap();
        assert!(game.game().overlay().items.is_empty());
    }
}
