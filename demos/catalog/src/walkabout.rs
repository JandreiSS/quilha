//! The rules of a scene that has none of its own.

use quilha_engine::ecs::entity::Entity;
use quilha_engine::ecs::query::With;
use quilha_engine::glam::{Vec2, Vec4};
use quilha_engine::render::{Overlay, OverlayItem, Place};
use quilha_engine::scene::{Gestures, PlayerView, Walker, Walker2d};
use quilha_engine::{Action, EngineError, Game, Input, Stage};

/// Walks with the `Walker` or the `Walker2d`, if there is one; without it,
/// physics runs and the camera of the scene looks. Esc pauses, which frees the cursor, and the window
/// closes the game. A character with a `PlayerView` or `Gestures` starts with the
/// keys on the screen for a while.
#[derive(Default)]
pub struct Walkabout {
    walker: Option<Entity>,
    walker2d: Option<Entity>,
    paused: bool,
    /// What to do, and for how many more steps it is told.
    hints: Vec<&'static str>,
    hinted: u32,
}

/// 8 seconds, of which the last one fades.
const HINTED: u32 = 480;
const FADES: u32 = 60;

impl Game for Walkabout {
    fn start(&mut self, stage: &mut Stage) -> Result<(), EngineError> {
        let mut walkers = stage.world.query_filtered::<Entity, With<Walker>>();
        self.walker = walkers.iter(stage.world).next();
        let mut walkers = stage.world.query_filtered::<Entity, With<Walker2d>>();
        self.walker2d = walkers.iter(stage.world).next();
        if self.walker.is_some() {
            let views = stage.world.query::<&PlayerView>().iter(stage.world).count();
            let mut gestures = stage.world.query::<&Gestures>();
            let gestures: Vec<&Gestures> = gestures.iter(stage.world).collect();
            let any = |clip: fn(&Gestures) -> &str| gestures.iter().any(|g| !clip(g).is_empty());
            let mouse = [
                (any(|g| &g.attack), "Botão esquerdo golpeia"),
                (any(|g| &g.guard), "Botão direito segura a pose"),
                (views > 0, "V troca a câmera"),
            ];
            let mouse = mouse.into_iter().filter(|(there, _)| *there);
            self.hints = mouse.map(|(_, hint)| hint).collect();
            if !self.hints.is_empty() {
                self.hints
                    .push("W A S D anda, Shift corre, Espaço pula, Esc pausa");
                self.hinted = HINTED;
            }
        }
        Ok(())
    }

    fn step(&mut self, stage: &mut Stage, input: &Input) {
        if input.pressed(Action::Pause) {
            self.paused = !self.paused;
            *stage.paused = self.paused;
            return;
        }
        if !self.paused {
            self.hinted = self.hinted.saturating_sub(1);
        }
        if let Some(walker) = self.walker {
            stage.walk(walker, input);
        } else if let Some(walker) = self.walker2d {
            stage.walk2d(walker, input);
        }
    }

    fn overlay(&self) -> Overlay {
        if !self.paused {
            let alpha = self.hinted.min(FADES) as f32 / FADES as f32;
            let lines = self.hints.iter().rev().filter(|_| alpha > 0.0);
            let lines = (0_u8..).zip(lines).map(|(line, hint)| OverlayItem::Text {
                place: Place {
                    anchor: Vec2::new(0.5, 1.0),
                    offset: Vec2::new(0.0, -36.0 - 30.0 * f32::from(line)),
                },
                size: 22.0,
                color: Vec4::ONE.with_w(alpha),
                text: (*hint).to_owned(),
            });
            return Overlay {
                items: lines.collect(),
            };
        }
        let place = |y: f32| Place {
            anchor: Vec2::splat(0.5),
            offset: Vec2::new(0.0, y),
        };
        let text = |y, size, text: &str| OverlayItem::Text {
            place: place(y),
            size,
            color: Vec4::ONE,
            text: text.to_owned(),
        };
        // Larger than any picture, to make the texts readable over it.
        let shade = OverlayItem::Box {
            place: place(0.0),
            size: Vec2::splat(20_000.0),
            radius: 0.0,
            color: Vec4::new(0.0, 0.0, 0.0, 0.6),
        };
        Overlay {
            items: vec![
                shade,
                text(-50.0, 52.0, "Pausado"),
                text(20.0, 28.0, "Esc para continuar"),
                text(64.0, 22.0, "Para sair, feche a janela"),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use quilha_engine::render::View;
    use quilha_engine::scene::Document;
    use quilha_engine::{App, CursorMode, GameApp, simulate};

    use super::*;
    use crate::open_game;

    const FLOOR: &str = r#"(id: "floor", components: [
        Transform(position: (0.0, -0.5, 0.0), scale: (40.0, 1.0, 40.0)), BoxCollider(),
    ]),"#;

    fn open(entities: &str) -> GameApp<Box<dyn Game>> {
        let text = format!("(version: 1, entities: [{FLOOR}{entities}])");
        open_game(&Document::from_ron(&text, "test.ron".as_ref()).unwrap()).unwrap()
    }

    fn camera(app: &GameApp<Box<dyn Game>>) -> quilha_engine::glam::Vec3 {
        match app.view() {
            View::Scene(scene) => scene.camera.position,
            View::Triangle => panic!("a game shows a scene"),
        }
    }

    #[test]
    fn a_walker_walks_looks_jumps_and_pauses() {
        let mut app = open(
            r#"(id: "walker", components: [Transform(position: (0.0, 0.01, 0.0)), Walker()]),
            (id: "eyes", parent: "walker", components: [
                Transform(position: (0.0, 1.65, 0.0)), Camera()]),"#,
        );
        let ahead = Input::default()
            .with_held(Action::Forward)
            .with_held(Action::Fast);
        simulate(&mut app, vec![ahead.clone(); 60]);
        let walker = app.report().walker.unwrap();
        assert!(walker.position[2] < -2.0 && walker.grounded, "{walker:?}");

        let look = Input::default()
            .with_look(Vec2::new(100.0, 0.0))
            .with_pressed(Action::Jump);
        simulate(&mut app, [look, Input::default()]);
        let walker = app.report().walker.unwrap();
        assert!(walker.yaw < 0.0 && !walker.grounded, "{walker:?}");

        let pause = Input::default().with_pressed(Action::Pause);
        simulate(&mut app, [pause.clone()]);
        let report = app.report();
        assert!(report.paused);
        assert_eq!(app.window_mode().cursor, CursorMode::Free);
        assert!(report.texts.contains(&"Pausado".to_owned()));
        assert!(report.texts.contains(&"Esc para continuar".to_owned()));
        simulate(&mut app, vec![ahead.clone(); 30]);
        assert_eq!(app.report().walker, report.walker);

        simulate(&mut app, [pause]);
        simulate(&mut app, vec![ahead; 30]);
        let after = app.report();
        assert!(!after.paused && after.texts.is_empty());
        assert_eq!(app.window_mode().cursor, CursorMode::Captured);
        assert_ne!(after.walker, report.walker);
    }

    #[test]
    fn the_keys_of_a_character_are_told_for_some_seconds() {
        let mut app = open(
            r#"(id: "walker", components: [Transform(position: (0.0, 0.01, 0.0)), Walker()]),
            (id: "eyes", parent: "walker", components: [Camera(), PlayerView()]),"#,
        );
        simulate(&mut app, vec![Input::default(); 30]);
        let texts = app.report().texts;
        assert_eq!(texts.len(), 2);
        assert!(texts.contains(&"V troca a câmera".to_owned()));
        // Not while the pause covers them.
        let pause = Input::default().with_pressed(Action::Pause);
        simulate(&mut app, [pause.clone()]);
        simulate(&mut app, vec![Input::default(); 600]);
        assert!(app.report().texts.contains(&"Pausado".to_owned()));
        simulate(&mut app, [pause]);
        assert_eq!(app.report().texts, texts);
        simulate(&mut app, vec![Input::default(); 480]);
        assert!(app.report().texts.is_empty());
    }

    #[test]
    fn a_2d_walker_walks_jumps_and_pauses() {
        let mut app = open_game(
            &Document::from_ron(
                r#"(version: 1, entities: [
                    (id: "floor", components: [
                        Transform(position: (0.0, -0.5, 0.0)),
                        BoxCollider2d(width: 40.0, height: 1.0)]),
                    (id: "hero", components: [Walker2d()]),
                    (id: "view", components: [Camera2d()]),
                ])"#,
                "test.ron".as_ref(),
            )
            .unwrap(),
        )
        .unwrap();
        let ahead = Input::default().with_held(Action::Right);
        simulate(&mut app, vec![ahead.clone(); 60]);
        let walker = app.report().walker2d.unwrap();
        assert!(walker.position[0] > 3.0 && walker.grounded, "{walker:?}");
        simulate(&mut app, [Input::default().with_pressed(Action::Jump)]);
        assert!(!app.report().walker2d.unwrap().grounded);
        simulate(&mut app, [Input::default().with_pressed(Action::Pause)]);
        let report = app.report();
        simulate(&mut app, vec![ahead; 30]);
        assert_eq!(app.report().walker2d, report.walker2d);
    }

    #[test]
    fn without_a_walker_bodies_fall_under_the_camera_of_the_scene() {
        let mut app = open(
            r#"(id: "box", components: [
                Transform(position: (0.0, 3.0, 0.0)), Body(Dynamic), BoxCollider()]),
            (id: "view", components: [Transform(position: (0.0, 2.0, 6.0)), Camera()]),"#,
        );
        let held = Input::default().with_held(Action::Forward);
        simulate(&mut app, vec![held; 120]);
        let report = app.report();
        assert!(report.walker.is_none());
        let fallen = report.entities[0].position[1];
        assert!((fallen - 0.5).abs() < 0.05, "{fallen}");
        assert_eq!(camera(&app).to_array(), [0.0, 2.0, 6.0]);
        simulate(&mut app, [Input::default().with_pressed(Action::Pause)]);
        assert!(app.report().paused);
    }
}
