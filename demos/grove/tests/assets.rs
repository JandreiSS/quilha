//! The scene and its images, checked without a GPU.

use std::path::Path;

use demo_grove::poses;
use quilha_engine::scene::{ComponentData, ComponentKind, Document, check_sprites};

fn document() -> Document {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenes/grove.ron");
    Document::open(&path).expect("the scene is valid")
}

#[test]
fn the_scene_is_canonical_and_its_images_fit() {
    let document = document();
    let path = document.path().expect("it came from a file");
    let text = std::fs::read_to_string(path).expect("the scene is there");
    assert_eq!(
        document.to_ron().expect("it can be written"),
        text.replace("\r\n", "\n")
    );
    assert_eq!(check_sprites(&document), []);
}

/// The rules of the game look for these.
#[test]
fn the_scene_has_what_the_game_uses() {
    let document = document();
    let mut wanted: Vec<(String, ComponentKind)> = [
        ("camera", ComponentKind::Camera2d),
        ("walker", ComponentKind::Walker2d),
        ("walker-picture", ComponentKind::Sprite),
        ("walker-scarf", ComponentKind::Sprite),
        ("walker-glow", ComponentKind::Sprite),
        ("plate", ComponentKind::BoxCollider2d),
        ("gate", ComponentKind::Body2d),
        ("gate-light", ComponentKind::Sprite),
        ("crate-light", ComponentKind::Body2d),
        ("crate-heavy", ComponentKind::Body2d),
        ("ball", ComponentKind::BallCollider2d),
        ("log", ComponentKind::BallCollider2d),
        ("boulder", ComponentKind::Body2d),
        ("seesaw", ComponentKind::Hinge2d),
        ("portal", ComponentKind::Sprite),
        ("portal-swirl", ComponentKind::SpriteAnimation),
        ("portal-glow", ComponentKind::Sprite),
    ]
    .map(|(id, kind)| (id.to_owned(), kind))
    .into();
    for number in 1..=4 {
        wanted.push((format!("lantern-{number}"), ComponentKind::Sprite));
        wanted.push((format!("lantern-{number}-glow"), ComponentKind::Sprite));
    }
    for number in 1..=16 {
        wanted.push((format!("firefly-{number}"), ComponentKind::Sprite));
    }
    for group in ["sky", "mountains", "hills", "woods", "trees", "front"] {
        wanted.push((format!("parallax-{group}"), ComponentKind::Transform));
    }
    for (id, kind) in wanted {
        let entity = document.entities().iter().find(|entity| entity.id == id);
        let entity = entity.unwrap_or_else(|| panic!("no {id}"));
        assert!(entity.component(kind).is_some(), "{id} has no {kind}");
    }
}

/// The sheet of the walker has the frames that the rules show.
#[test]
fn the_walker_has_its_frames() {
    let document = document();
    let picture = document
        .entities()
        .iter()
        .find(|e| e.id == "walker-picture");
    let picture = picture.and_then(|entity| entity.component(ComponentKind::Sprite));
    let Some(ComponentData::Sprite(sprite)) = picture else {
        panic!("the walker is not drawn");
    };
    let sheet = (sprite.columns as usize, sprite.rows as usize);
    assert_eq!(sheet, (poses::COLUMNS, poses::ROWS));
}
