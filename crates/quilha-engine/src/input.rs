use glam::Vec2;
use serde::{Deserialize, Serialize};
use winit::event::{ElementState, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

/// Something the player does, independent of the key or button that does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Action {
    Forward,
    Back,
    Left,
    Right,
    Up,
    Down,
    Fast,
    Jump,
    Interact,
    Pause,
    Confirm,
    /// The left button, for what is under a free cursor.
    Click,
    /// The left button, for the character.
    Attack,
    /// The right button, while held.
    Guard,
    /// Goes from the eyes of the character to behind it and back.
    View,
}

impl Action {
    /// In the order of the declaration.
    pub(crate) const ALL: [Self; 15] = [
        Self::Forward,
        Self::Back,
        Self::Left,
        Self::Right,
        Self::Up,
        Self::Down,
        Self::Fast,
        Self::Jump,
        Self::Interact,
        Self::Pause,
        Self::Confirm,
        Self::Click,
        Self::Attack,
        Self::Guard,
        Self::View,
    ];

    fn bit(self) -> u16 {
        1 << self as u16
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trigger {
    /// A physical key, so the movement cluster stays in place in any layout.
    Key(KeyCode),
    Button(MouseButton),
}

use Trigger::{Button, Key};

/// A key with two actions has two bindings.
const BINDINGS: [(Trigger, Action); 21] = [
    (Key(KeyCode::KeyW), Action::Forward),
    (Key(KeyCode::KeyS), Action::Back),
    (Key(KeyCode::KeyA), Action::Left),
    (Key(KeyCode::KeyD), Action::Right),
    (Key(KeyCode::ArrowUp), Action::Forward),
    (Key(KeyCode::ArrowDown), Action::Back),
    (Key(KeyCode::ArrowLeft), Action::Left),
    (Key(KeyCode::ArrowRight), Action::Right),
    (Key(KeyCode::KeyE), Action::Up),
    (Key(KeyCode::KeyQ), Action::Down),
    (Key(KeyCode::ShiftLeft), Action::Fast),
    (Key(KeyCode::ShiftRight), Action::Fast),
    (Key(KeyCode::Space), Action::Jump),
    (Key(KeyCode::KeyE), Action::Interact),
    (Key(KeyCode::Escape), Action::Pause),
    (Key(KeyCode::Enter), Action::Confirm),
    (Key(KeyCode::NumpadEnter), Action::Confirm),
    (Button(MouseButton::Left), Action::Click),
    (Button(MouseButton::Left), Action::Attack),
    (Button(MouseButton::Right), Action::Guard),
    (Key(KeyCode::KeyV), Action::View),
];

/// What the player is doing during one update.
///
/// A window builds it from the keyboard and the mouse. Without one, start from
/// [`Input::default`] and add to it with the `with_` methods.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Input {
    /// Tracked per binding, so releasing one Shift keeps the other in effect.
    held: [bool; BINDINGS.len()],
    /// One bit per action that went down since the last step.
    pressed: u16,
    looking: bool,
    look_delta: Vec2,
    cursor: Option<Vec2>,
    /// Given to the rules of a game as it is, with where the mouse looks.
    of_the_step: bool,
}

impl Input {
    /// Held now, or pressed since the last step: a tap shorter than a step
    /// still counts for one.
    pub fn is_down(&self, action: Action) -> bool {
        self.pressed(action) || self.held(action)
    }

    /// Went down since the last step, even if it is already up.
    pub fn pressed(&self, action: Action) -> bool {
        self.pressed & action.bit() != 0
    }

    /// Mouse movement in pixels during this step while looking around, with
    /// `+x` to the right and `+y` down. Zero otherwise.
    pub fn look_delta(&self) -> Vec2 {
        self.look_delta
    }

    /// Free cursor, in points from the center of the picture; `+y` down.
    pub fn cursor(&self) -> Option<Vec2> {
        self.cursor
    }

    /// With `action` held down, as it was before this step.
    pub fn with_held(mut self, action: Action) -> Self {
        if let Some(index) = BINDINGS.iter().position(|&(_, bound)| bound == action) {
            self.held[index] = true;
        }
        self
    }

    /// With `action` going down in this step. It does not stay held.
    pub fn with_pressed(mut self, action: Action) -> Self {
        self.press(action);
        self
    }

    pub fn with_look(mut self, delta: Vec2) -> Self {
        self.look_delta = delta;
        self.of_the_step = false;
        self
    }

    pub fn with_cursor(mut self, points: Vec2) -> Self {
        self.cursor = Some(points);
        self
    }

    /// Whether a key or button of `action` is down right now.
    pub(crate) fn held(&self, action: Action) -> bool {
        BINDINGS
            .iter()
            .zip(self.held)
            .any(|(&(_, bound), held)| held && bound == action)
    }

    pub(crate) fn press(&mut self, action: Action) {
        self.pressed |= action.bit();
    }

    pub(crate) fn key_event(&mut self, key: PhysicalKey, state: ElementState) {
        if let PhysicalKey::Code(code) = key {
            self.trigger(Key(code), state.is_pressed(), true);
        }
    }

    /// A key that is down without having just gone down: a repetition of the
    /// keyboard, or a key already down when the window gained focus.
    pub(crate) fn key_still_down(&mut self, key: PhysicalKey) {
        if let PhysicalKey::Code(code) = key {
            self.trigger(Key(code), true, false);
        }
    }

    pub(crate) fn button_event(&mut self, button: MouseButton, state: ElementState) {
        self.trigger(Button(button), state.is_pressed(), true);
    }

    fn trigger(&mut self, trigger: Trigger, down: bool, fresh: bool) {
        for (index, &(bound, action)) in BINDINGS.iter().enumerate() {
            if bound == trigger {
                if down && fresh && !self.held(action) {
                    self.press(action);
                }
                self.held[index] = down;
            }
        }
    }

    pub(crate) fn set_cursor(&mut self, cursor: Option<Vec2>) {
        self.cursor = cursor;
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

    /// Joins what happened since: what is held is as in `newer`, and the rest
    /// adds up.
    pub(crate) fn absorb(&mut self, newer: &Self) {
        *self = Self {
            pressed: self.pressed | newer.pressed,
            look_delta: self.look_delta + newer.look_delta,
            ..newer.clone()
        };
    }

    /// Marks what a game gets for a step, to tell it from what the rules make up.
    pub(crate) fn for_the_step(mut self) -> Self {
        self.of_the_step = true;
        self
    }

    pub(crate) fn is_of_the_step(&self) -> bool {
        self.of_the_step
    }

    /// The input of one step. What only happens once is not in the next.
    pub(crate) fn take_step(&mut self) -> Self {
        let step = self.clone();
        self.end_frame();
        step
    }

    /// Forgets what only lasts one frame.
    pub(crate) fn end_frame(&mut self) {
        self.pressed = 0;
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
        for (trigger, action) in BINDINGS {
            let mut input = Input::default();
            let mut send = |state| match trigger {
                Trigger::Key(code) => {
                    key(&mut input, code, state);
                    input.clone()
                }
                Trigger::Button(button) => {
                    input.button_event(button, state);
                    input.clone()
                }
            };
            let down = send(Pressed);
            assert!(down.is_down(action) && down.pressed(action), "{trigger:?}");
            let mut up = send(Released);
            up.end_frame();
            assert!(!up.is_down(action), "{trigger:?}");
        }
    }

    #[test]
    fn a_tap_between_steps_is_seen_once() {
        let mut input = Input::default();
        key(&mut input, KeyCode::Space, Pressed);
        key(&mut input, KeyCode::Space, Released);
        assert!(input.pressed(Action::Jump) && input.is_down(Action::Jump));
        input.end_frame();
        assert!(!input.pressed(Action::Jump) && !input.is_down(Action::Jump));
    }

    #[test]
    fn a_repeated_key_is_held_but_not_pressed_again() {
        let code = PhysicalKey::Code(KeyCode::KeyE);
        let mut input = Input::default();
        input.key_event(code, Pressed);
        input.end_frame();
        input.key_still_down(code);
        assert!(input.is_down(Action::Interact) && input.is_down(Action::Up));
        assert!(!input.pressed(Action::Interact) && !input.pressed(Action::Up));
        // The same after a second event that does not say it is a repetition.
        input.key_event(code, Pressed);
        assert!(!input.pressed(Action::Interact));
    }

    #[test]
    fn a_second_key_of_a_held_action_is_not_a_new_press() {
        let mut input = Input::default();
        key(&mut input, KeyCode::KeyW, Pressed);
        input.end_frame();
        key(&mut input, KeyCode::ArrowUp, Pressed);
        assert!(!input.pressed(Action::Forward));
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
        assert!(input.is_down(Action::Fast));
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
        assert!(input.is_down(Action::Forward));
        assert!(input.is_looking());
    }

    #[test]
    fn clear_releases_everything() {
        let mut input = Input::default();
        key(&mut input, KeyCode::KeyW, Pressed);
        input.set_looking(true);
        input.mouse_motion((2.0, 2.0));
        input.clear();
        assert!(!input.is_down(Action::Forward));
        assert!(!input.is_looking());
        assert_eq!(input.look_delta(), Vec2::ZERO);
    }
}
