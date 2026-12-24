use glam::{Vec2, Vec3};
use quilha_render::Camera;

use crate::{Action, Input};

/// Short of straight up or down, where the view would flip.
const MAX_PITCH: f32 = 89_f32.to_radians();
const FAST_FACTOR: f32 = 4.0;

/// Free flight like in an editor viewport.
#[derive(Debug, Clone, Copy)]
pub struct FlyCamera {
    /// Meters per second.
    pub speed: f32,
    /// Radians per pixel of mouse movement.
    pub sensitivity: f32,
}

impl Default for FlyCamera {
    fn default() -> Self {
        Self {
            speed: 4.0,
            sensitivity: 0.0025,
        }
    }
}

impl FlyCamera {
    /// Turns by the mouse movement, then moves along the new direction.
    pub fn update(&self, camera: &mut Camera, input: &Input, dt: f32) {
        // Not scaled by `dt`: the delta is already the movement of this frame.
        let look = input.look_delta() * self.sensitivity;
        // Without movement, a pitch authored beyond the limit is left alone.
        if look != Vec2::ZERO {
            camera.yaw -= look.x;
            camera.pitch = (camera.pitch - look.y).clamp(-MAX_PITCH, MAX_PITCH);
        }

        let axis = |positive, negative| {
            f32::from(u8::from(input.is_down(positive)))
                - f32::from(u8::from(input.is_down(negative)))
        };
        // Limited rather than normalized, so keys that nearly cancel out (up
        // while flying forward and down) do not add up to full speed.
        let direction = (camera.forward() * axis(Action::Forward, Action::Back)
            + camera.right() * axis(Action::Right, Action::Left)
            + Vec3::Y * axis(Action::Up, Action::Down))
        .clamp_length_max(1.0);
        let boost = if input.is_down(Action::Fast) {
            FAST_FACTOR
        } else {
            1.0
        };
        camera.position += direction * self.speed * boost * dt;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::event::ElementState;
    use winit::keyboard::{KeyCode, PhysicalKey};

    fn holding(codes: &[KeyCode]) -> Input {
        let mut input = Input::default();
        for &code in codes {
            input.key_event(PhysicalKey::Code(code), ElementState::Pressed);
        }
        input
    }

    fn mouse(x: f64, y: f64) -> Input {
        let mut input = Input::default();
        input.set_looking(true);
        input.mouse_motion((x, y));
        input
    }

    /// How far one second of `codes` moves a level camera.
    fn moved(codes: &[KeyCode]) -> Vec3 {
        let mut camera = Camera::default();
        let start = camera.position;
        FlyCamera::default().update(&mut camera, &holding(codes), 1.0);
        camera.position - start
    }

    #[test]
    fn mouse_right_turns_right() {
        let mut camera = Camera::default();
        let right = camera.right();
        FlyCamera::default().update(&mut camera, &mouse(100.0, 0.0), 0.016);
        assert!(camera.forward().dot(right) > 0.0);
    }

    #[test]
    fn mouse_up_looks_up() {
        let mut camera = Camera::default();
        FlyCamera::default().update(&mut camera, &mouse(0.0, -100.0), 0.016);
        assert!(camera.forward().y > 0.0);
    }

    #[test]
    fn pitch_is_clamped_both_ways() {
        let mut camera = Camera::default();
        FlyCamera::default().update(&mut camera, &mouse(0.0, -1e6), 0.016);
        assert_eq!(camera.pitch, MAX_PITCH);
        FlyCamera::default().update(&mut camera, &mouse(0.0, 1e6), 0.016);
        assert_eq!(camera.pitch, -MAX_PITCH);
    }

    #[test]
    fn keys_move_along_the_camera_and_world_axes() {
        let camera = Camera::default();
        let cases = [
            (KeyCode::KeyW, camera.forward()),
            (KeyCode::KeyS, -camera.forward()),
            (KeyCode::KeyD, camera.right()),
            (KeyCode::KeyA, -camera.right()),
            (KeyCode::KeyE, Vec3::Y),
            (KeyCode::ArrowUp, camera.forward()),
            (KeyCode::ArrowLeft, -camera.right()),
            (KeyCode::KeyQ, Vec3::NEG_Y),
        ];
        for (code, direction) in cases {
            let delta = moved(&[code]);
            assert!(delta.abs_diff_eq(direction * 4.0, 1e-5), "{code:?} {delta}");
        }
    }

    #[test]
    fn diagonals_are_not_faster() {
        let delta = moved(&[KeyCode::KeyW, KeyCode::KeyD, KeyCode::KeyE]);
        assert!((delta.length() - 4.0).abs() < 1e-5, "{delta}");
    }

    #[test]
    fn shift_is_four_times_faster() {
        let delta = moved(&[KeyCode::KeyW, KeyCode::ShiftLeft]);
        assert!((delta.length() - 16.0).abs() < 1e-4, "{delta}");
    }

    #[test]
    fn nothing_held_stays_still() {
        assert_eq!(moved(&[]), Vec3::ZERO);
    }
}
