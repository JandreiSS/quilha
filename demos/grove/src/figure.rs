//! Which frame of the walker to show, from what it is doing.

use quilha_engine::glam::Vec2;

use crate::DT;

// Frames of `walker.png`: the first and how many.
const IDLE: (u32, u32) = (0, 6);
const WALK: (u32, u32) = (6, 8);
const RISE: (u32, u32) = (14, 2);
const FALL: (u32, u32) = (16, 2);
const PUSH: (u32, u32) = (18, 6);

/// Meters that one turn of the walking frames covers. The frames follow the
/// distance, not the time, so the feet do not slide at any speed.
const STRIDE: f32 = 1.2;
/// Frames per second.
const IDLE_FPS: u32 = 5;
const AIR_FPS: u32 = 8;
const PUSH_FPS: u32 = 9;
/// Meters per second below which the walker stands.
const STILL: f32 = 0.3;
/// Steps off the ground that are not seen, such as going down a ramp; a jump is
/// seen at once.
const GRACE: u32 = 4;
/// Meters per second up that only a jump has.
const LEAPING: f32 = 2.0;
/// Meters per second down of a fall that is seen and heard when it ends.
const HARD: f32 = 3.0;
/// Steps the knees stay bent after it.
const BENT: u32 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pose {
    #[default]
    Idle,
    Walk,
    Rise,
    Fall,
    Push,
    Land,
}

/// What happens to be heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// A foot touches the ground.
    Footstep,
    Jump,
    Land,
}

#[derive(Debug, Clone, Copy)]
pub struct Seen {
    pub grounded: bool,
    pub velocity: Vec2,
    pub pushing: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Shown {
    pub frame: u32,
    #[cfg(test)]
    pub pose: Pose,
    pub event: Option<Event>,
}

#[derive(Debug, Clone, Default)]
pub struct Animator {
    pose: Pose,
    /// Steps in this pose.
    steps: u32,
    /// Meters into the stride.
    walked: f32,
    /// Steps off the ground.
    air: u32,
    /// The fastest fall since it left.
    falling: f32,
    bent: u32,
}

impl Animator {
    pub fn step(&mut self, seen: Seen) -> Shown {
        let Seen {
            grounded,
            velocity,
            pushing,
        } = seen;
        let flew = matches!(self.pose, Pose::Rise | Pose::Fall);
        let mut event = None;
        let pose = if grounded {
            if flew && self.falling > HARD {
                event = Some(Event::Land);
                self.bent = BENT;
            }
            (self.air, self.falling) = (0, 0.0);
            self.bent = self.bent.saturating_sub(1);
            let speed = velocity.length();
            if pushing {
                Pose::Push
            } else if speed > STILL {
                Pose::Walk
            } else if self.bent > 0 {
                Pose::Land
            } else {
                Pose::Idle
            }
        } else {
            self.air += 1;
            self.falling = self.falling.max(-velocity.y);
            self.bent = 0;
            if self.air <= GRACE && velocity.y < LEAPING {
                self.pose
            } else if velocity.y > 0.0 {
                if !flew && velocity.y >= LEAPING {
                    event = Some(Event::Jump);
                }
                Pose::Rise
            } else {
                Pose::Fall
            }
        };
        if pose != self.pose {
            (self.pose, self.steps, self.walked) = (pose, 0, 0.0);
        } else {
            self.steps += 1;
        }
        if pose == Pose::Walk && grounded {
            let half = STRIDE / 2.0;
            let before = (self.walked / half) as u32;
            self.walked += velocity.length() * DT;
            // The feet touch at the start and at the middle of the stride.
            if (self.walked / half) as u32 != before {
                event = event.or(Some(Event::Footstep));
            }
            self.walked %= STRIDE;
        }
        Shown {
            frame: self.frame(),
            #[cfg(test)]
            pose,
            event,
        }
    }

    fn frame(&self) -> u32 {
        let at = |fps: u32| self.steps * fps / 60;
        match self.pose {
            Pose::Idle => IDLE.0 + at(IDLE_FPS) % IDLE.1,
            Pose::Walk => WALK.0 + (self.walked / STRIDE * WALK.1 as f32) as u32 % WALK.1,
            Pose::Rise => RISE.0 + at(AIR_FPS).min(RISE.1 - 1),
            Pose::Fall => FALL.0 + at(AIR_FPS).min(FALL.1 - 1),
            Pose::Push => PUSH.0 + at(PUSH_FPS) % PUSH.1,
            Pose::Land => RISE.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(grounded: bool, x: f32, y: f32) -> Seen {
        Seen {
            grounded,
            velocity: Vec2::new(x, y),
            pushing: false,
        }
    }

    fn run(animator: &mut Animator, seen: Seen, steps: usize) -> Vec<Shown> {
        (0..steps).map(|_| animator.step(seen)).collect()
    }

    #[test]
    fn standing_breathes() {
        let shown = run(&mut Animator::default(), seen(true, 0.0, 0.0), 80);
        let frames: Vec<u32> = shown.iter().map(|shown| shown.frame).collect();
        assert_eq!(
            [frames[0], frames[12], frames[60], frames[72]],
            [0, 1, 5, 0]
        );
        assert!(shown.iter().all(|shown| shown.event.is_none()));
    }

    #[test]
    fn the_feet_cover_the_ground_they_show() {
        for speed in [1.0_f32, 4.0, 6.4] {
            let mut animator = Animator::default();
            let shown = run(&mut animator, seen(true, speed, 0.0), 600);
            assert!(shown.iter().all(|shown| shown.pose == Pose::Walk));
            assert!(shown.iter().all(|shown| (6..14).contains(&shown.frame)));
            // One turn of frames every `STRIDE` meters, two feet in each.
            let meters = speed * 10.0;
            let steps = shown
                .iter()
                .filter(|shown| shown.event == Some(Event::Footstep))
                .count() as f32;
            assert!((steps - meters / 0.6).abs() <= 1.0, "{speed}: {steps}");
            // A foot is heard on the frames where it touches.
            for shown in &shown {
                if shown.event.is_some() {
                    assert!([6, 10].contains(&shown.frame), "{}", shown.frame);
                }
            }
        }
    }

    #[test]
    fn a_jump_rises_falls_and_lands() {
        let mut animator = Animator::default();
        run(&mut animator, seen(true, 4.0, 0.0), 10);
        let up = run(&mut animator, seen(false, 4.0, 7.0), 20);
        assert_eq!(up[0].event, Some(Event::Jump));
        assert_eq!((up[0].pose, up[0].frame), (Pose::Rise, 14));
        assert!(up[1..].iter().all(|shown| shown.event.is_none()));
        assert_eq!(up[19].frame, 15);
        let down = run(&mut animator, seen(false, 4.0, -6.0), 20);
        assert_eq!((down[0].pose, down[0].frame), (Pose::Fall, 16));
        assert_eq!(down[19].frame, 17);
        let land = run(&mut animator, seen(true, 0.0, 0.0), 12);
        assert_eq!(land[0].event, Some(Event::Land));
        assert_eq!((land[0].pose, land[0].frame), (Pose::Land, 14));
        assert!(land[1..].iter().all(|shown| shown.event.is_none()));
        assert_eq!(land[11].pose, Pose::Idle);
    }

    #[test]
    fn a_few_steps_in_the_air_are_not_a_fall() {
        let mut animator = Animator::default();
        run(&mut animator, seen(true, 4.0, 0.0), 10);
        let off = run(&mut animator, seen(false, 4.0, -0.5), 4);
        assert!(off.iter().all(|shown| shown.pose == Pose::Walk));
        let back = animator.step(seen(true, 4.0, 0.0));
        assert_eq!((back.pose, back.event), (Pose::Walk, None));
        // Longer, it falls, and a soft landing is not heard.
        let fall = run(&mut animator, seen(false, 4.0, -1.0), 8);
        assert_eq!(fall[7].pose, Pose::Fall);
        assert_eq!(animator.step(seen(true, 0.0, 0.0)).event, None);
    }

    #[test]
    fn pushing_shows_even_when_nothing_gives_way() {
        let mut animator = Animator::default();
        let push = Seen {
            pushing: true,
            ..seen(true, 0.0, 0.0)
        };
        let shown = run(&mut animator, push, 60);
        assert!(shown.iter().all(|shown| shown.pose == Pose::Push));
        assert!(shown.iter().all(|shown| (18..24).contains(&shown.frame)));
        assert_ne!(shown[0].frame, shown[30].frame);
    }
}
