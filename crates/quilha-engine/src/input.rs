use glam::Vec2;
use winit::event::ElementState;
use winit::keyboard::{KeyCode, PhysicalKey};

/// An action the engine understands, independent of the key that triggers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Forward,
    Back,
    Left,
    Right,
    Up,
    Down,
    Fast,
}

/// Physical keys, so the movement cluster stays in place in any layout.
const BINDINGS: [(KeyCode, Key); 8] = [
    (KeyCode::KeyW, Key::Forward),
    (KeyCode::KeyS, Key::Back),
    (KeyCode::KeyA, Key::Left),
    (KeyCode::KeyD, Key::Right),
    (KeyCode::KeyE, Key::Up),
    (KeyCode::KeyQ, Key::Down),
    (KeyCode::ShiftLeft, Key::Fast),
    (KeyCode::ShiftRight, Key::Fast),
];

/// What the player is doing during one update.
#[derive(Debug, Clone, Default)]
pub struct Input {
    /// Tracked per binding, so releasing one Shift keeps the other in effect.
    held: [bool; BINDINGS.len()],
    looking: bool,
    look_delta: Vec2,
}

impl Input {
    pub fn is_down(&self, key: Key) -> bool {
        BINDINGS
            .iter()
            .zip(self.held)
            .any(|(&(_, bound), held)| held && bound == key)
    }

    /// Mouse movement in pixels during this frame while looking around, with
    /// `+x` to the right and `+y` down. Zero otherwise.
    pub fn look_delta(&self) -> Vec2 {
        self.look_delta
    }

    pub(crate) fn key_event(&mut self, key: PhysicalKey, state: ElementState) {
        let binding = BINDINGS
            .iter()
            .position(|&(code, _)| key == PhysicalKey::Code(code));
        if let Some(index) = binding {
            self.held[index] = state.is_pressed();
        }
    }

    pub(crate) fn is_looking(&self) -> bool {
        self.looking
    }

    pub(crate) fn set_looking(&mut self, looking: bool) {
        self.looking = looking;
    }

    /// Raw mouse movement, ignored unless looking.
    pub(crate) fn mouse_motion(&mut self, (x, y): (f64, f64)) {
        if self.looking {
            self.look_delta += Vec2::new(x as f32, y as f32);
        }
    }

    /// Forgets what only lasts one frame.
    pub(crate) fn end_frame(&mut self) {
        self.look_delta = Vec2::ZERO;
    }

    /// Forgets everything, for when release events may never arrive.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ElementState::{Pressed, Released};

    fn key(input: &mut Input, code: KeyCode, state: ElementState) {
        input.key_event(PhysicalKey::Code(code), state);
    }

    #[test]
    fn physical_keys_map_to_actions() {
        for (code, action) in BINDINGS {
            let mut input = Input::default();
            key(&mut input, code, Pressed);
            assert!(input.is_down(action), "{code:?}");
            key(&mut input, code, Released);
            assert!(!input.is_down(action), "{code:?}");
        }
    }

    #[test]
    fn unbound_keys_do_nothing() {
        let mut input = Input::default();
        key(&mut input, KeyCode::KeyZ, Pressed);
        assert_eq!(input.held, [false; BINDINGS.len()]);
    }

    #[test]
    fn either_shift_keeps_fast_held() {
        let mut input = Input::default();
        key(&mut input, KeyCode::ShiftLeft, Pressed);
        key(&mut input, KeyCode::ShiftRight, Pressed);
        key(&mut input, KeyCode::ShiftLeft, Released);
        assert!(input.is_down(Key::Fast));
    }

    #[test]
    fn mouse_moves_the_view_only_while_looking() {
        let mut input = Input::default();
        input.mouse_motion((5.0, 5.0));
        assert_eq!(input.look_delta(), Vec2::ZERO);

        input.set_looking(true);
        input.mouse_motion((2.0, -1.0));
        input.mouse_motion((1.0, -1.0));
        assert_eq!(input.look_delta(), Vec2::new(3.0, -2.0));
    }

    #[test]
    fn a_frame_ends_the_delta_but_not_the_keys() {
        let mut input = Input::default();
        key(&mut input, KeyCode::KeyW, Pressed);
        input.set_looking(true);
        input.mouse_motion((2.0, 2.0));
        input.end_frame();
        assert_eq!(input.look_delta(), Vec2::ZERO);
        assert!(input.is_down(Key::Forward));
        assert!(input.is_looking());
    }

    #[test]
    fn clear_releases_everything() {
        let mut input = Input::default();
        key(&mut input, KeyCode::KeyW, Pressed);
        input.set_looking(true);
        input.mouse_motion((2.0, 2.0));
        input.clear();
        assert!(!input.is_down(Key::Forward));
        assert!(!input.is_looking());
        assert_eq!(input.look_delta(), Vec2::ZERO);
    }
}
