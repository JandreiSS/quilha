//! Which frame of the walker to show, from what it is doing.

use quilha_engine::glam::Vec2;

use crate::DT;
use crate::poses::{AIR, BLENDS, FALLING, FIRST_BLEND, IDLE, LAND, PUSH, QUARTER, TOP, WALK};

/// Meters that one turn of the walking frames covers. The frames follow the
/// distance, not the time, so the feet do not slide at any speed.
const STRIDE: f32 = 1.2;
/// Frames per second.
const IDLE_FPS: u32 = 12;
const PUSH_FPS: u32 = 18;
/// Meters per second, up and down, of the first and the last frames in the air.
const AIR_SPEED: (f32, f32) = (7.0, 9.0);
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
    picture: Picture,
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
            (self.pose, self.walked) = (pose, 0.0);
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
            frame: self.picture.step(pose, self.walked, velocity.y),
            #[cfg(test)]
            pose,
            event,
        }
    }
}

/// What is drawn: a pose, or a drawing on the way to it.
#[derive(Debug, Clone, Default)]
struct Picture {
    pose: Pose,
    /// Steps in the pose, or in the way to it.
    steps: u32,
    frame: u32,
    way: Option<Way>,
}

/// Frames to show before those of a pose.
#[derive(Debug, Clone, Copy)]
struct Way {
    first: u32,
    count: u32,
    backwards: bool,
    /// Steps that each one is shown for.
    hold: u32,
}

impl Picture {
    fn step(&mut self, pose: Pose, walked: f32, up: f32) -> u32 {
        // Rising and falling are the same frames.
        let air = |pose| matches!(pose, Pose::Rise | Pose::Fall);
        if pose != self.pose && !(air(pose) && air(self.pose)) {
            self.steps = 0;
            self.way = self.way_to(pose);
            if self.way.is_none() && air(pose) {
                self.frame = if pose == Pose::Rise { AIR.0 } else { TOP };
            }
        } else {
            self.steps += 1;
        }
        self.pose = pose;
        if let Some(way) = self.way {
            let index = self.steps / way.hold;
            if index < way.count {
                let index = if way.backwards {
                    way.count - 1 - index
                } else {
                    index
                };
                self.frame = way.first + index;
                return self.frame;
            }
            (self.way, self.steps) = (None, 0);
            if air(pose) {
                self.frame = if pose == Pose::Rise { AIR.0 } else { TOP };
                return self.frame;
            }
        }
        let at = |fps: u32| self.steps * fps / 60;
        self.frame = match pose {
            Pose::Idle => IDLE.0 + at(IDLE_FPS) % IDLE.1,
            Pose::Walk => WALK.0 + (walked / STRIDE * WALK.1 as f32) as u32 % WALK.1,
            Pose::Push => PUSH.0 + at(PUSH_FPS) % PUSH.1,
            Pose::Land => LAND,
            Pose::Rise | Pose::Fall => {
                let wanted = air_frame(up);
                // One at a time, whatever happens to the speed.
                match self.frame {
                    now if !(AIR.0..=FALLING).contains(&now) => wanted,
                    now if wanted > now => now + 1,
                    now if wanted < now => now - 1,
                    now => now,
                }
            }
        };
        self.frame
    }

    /// The drawings between what is shown now and the start of a pose.
    fn way_to(&self, pose: Pose) -> Option<Way> {
        let to = match pose {
            Pose::Idle => IDLE.0,
            Pose::Walk => WALK.0,
            Pose::Rise => AIR.0,
            Pose::Fall => TOP,
            Pose::Push => PUSH.0,
            Pose::Land => LAND,
        };
        let hold = if pose == Pose::Idle { 2 } else { 1 };
        let from = self.anchor(pose);
        if pose == Pose::Walk && from != IDLE.0 && from != LAND {
            // Already moving, it is ahead in the stride when it gets there.
            return blend(from, to + QUARTER, hold);
        }
        blend(from, to, hold)
    }

    /// The nearest frame to the one shown that has ways from it.
    fn anchor(&self, next: Pose) -> u32 {
        let mut frame = self.frame;
        if let Some((from, to, part)) = ends(frame) {
            frame = if part < 0.5 { from } else { to };
        }
        let nearest = |(first, count): (u32, u32), every: u32| {
            first + (frame - first + every / 2) / every * every % count
        };
        if frame < WALK.0 {
            IDLE.0
        } else if frame < AIR.0 {
            nearest(WALK, QUARTER)
        } else if frame < PUSH.0 {
            // It comes down as from a long fall, and stands up from bent knees.
            if next == Pose::Idle { LAND } else { FALLING }
        } else if frame < LAND {
            nearest(PUSH, PUSH.1 / 2)
        } else {
            LAND
        }
    }
}

/// The frames in the air by the speed up.
fn air_frame(up: f32) -> u32 {
    let (rise, fall) = ((TOP - AIR.0) as f32, (FALLING - TOP) as f32);
    let part = if up > 0.0 {
        -(up / AIR_SPEED.0).min(1.0) * rise
    } else {
        (-up / AIR_SPEED.1).min(1.0) * fall
    };
    (TOP as f32 + part).round() as u32
}

fn blend(from: u32, to: u32, hold: u32) -> Option<Way> {
    let mut first = FIRST_BLEND;
    for (a, b, count) in BLENDS {
        if (a, b) == (from, to) || (b, a) == (from, to) {
            return Some(Way {
                first,
                count,
                backwards: a != from,
                hold,
            });
        }
        first += count;
    }
    None
}

/// The two frames that one is between, and how far it is from the first.
fn ends(frame: u32) -> Option<(u32, u32, f32)> {
    let mut first = FIRST_BLEND;
    for (from, to, count) in BLENDS {
        if (first..first + count).contains(&frame) {
            return Some((from, to, (frame - first + 1) as f32 / (count + 1) as f32));
        }
        first += count;
    }
    None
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
        let shown = run(&mut Animator::default(), seen(true, 0.0, 0.0), 130);
        let frames: Vec<u32> = shown.iter().map(|shown| shown.frame).collect();
        assert_eq!(
            [frames[0], frames[5], frames[118], frames[120]],
            [0, 1, 23, 0]
        );
        assert!(shown.iter().all(|shown| shown.event.is_none()));
    }

    #[test]
    fn the_feet_cover_the_ground_they_show() {
        for speed in [1.0_f32, 4.0, 6.4] {
            let mut animator = Animator::default();
            let shown = run(&mut animator, seen(true, speed, 0.0), 600);
            assert!(shown.iter().all(|shown| shown.pose == Pose::Walk));
            // The first ones are on the way from standing.
            let frames = WALK.0..AIR.0;
            assert!(shown[3..].iter().all(|shown| frames.contains(&shown.frame)));
            // One turn of frames every `STRIDE` meters, two feet in each.
            let meters = speed * 10.0;
            let steps = shown
                .iter()
                .filter(|shown| shown.event == Some(Event::Footstep))
                .count() as f32;
            assert!((steps - meters / 0.6).abs() <= 1.0, "{speed}: {steps}");
            // A foot is heard on the frames where it touches.
            for shown in &shown[3..] {
                if shown.event.is_some() {
                    // Running, they are more than one apart.
                    let touching = [24, 25, 32, 33].contains(&shown.frame);
                    assert!(touching, "{}", shown.frame);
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
        assert_eq!((up[0].pose, up[3].frame), (Pose::Rise, AIR.0));
        assert!(up[1..].iter().all(|shown| shown.event.is_none()));
        let down = run(&mut animator, seen(false, 4.0, -6.0), 20);
        assert_eq!((down[0].pose, down[0].frame), (Pose::Fall, AIR.0 + 1));
        assert_eq!(down[19].frame, air_frame(-6.0));
        let land = run(&mut animator, seen(true, 0.0, 0.0), 12);
        assert_eq!(land[0].event, Some(Event::Land));
        assert_eq!((land[0].pose, land[3].frame), (Pose::Land, LAND));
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
        assert!(shown.iter().all(|shown| shown.frame >= PUSH.0));
        assert_eq!(shown[5].frame, PUSH.0);
        assert_ne!(shown[10].frame, shown[30].frame);
    }

    /// The neck, the hands and the feet, with what each may move in one step.
    /// Turning the other way is left out, as it mirrors the picture.
    #[test]
    fn no_pose_jumps_to_another() {
        let mut animator = Animator::default();
        let push = Seen {
            pushing: true,
            ..seen(true, 0.0, 0.0)
        };
        let mut frames = Vec::new();
        for (what, steps) in [
            (seen(true, 0.0, 0.0), 40),
            (seen(true, 4.0, 0.0), 37),
            (seen(true, 0.0, 0.0), 40),
            (seen(true, 4.0, 0.0), 50),
            (seen(false, 4.0, 7.0), 8),
            (seen(false, 4.0, 1.0), 8),
            (seen(false, 4.0, -8.0), 20),
            (seen(true, 4.0, 0.0), 41),
            (push, 47),
            (seen(true, 0.0, 0.0), 30),
            (push, 60),
            (seen(true, 4.0, 0.0), 20),
            (seen(false, 0.0, 7.0), 20),
            (seen(false, 0.0, -8.0), 20),
            (seen(true, 0.0, 0.0), 40),
        ] {
            let shown = run(&mut animator, what, steps);
            frames.extend(shown.iter().map(|shown| shown.frame as usize));
        }
        for pair in frames.windows(2) {
            let [from, to] = [pair[0], pair[1]].map(crate::poses::pose);
            assert!(from.neck().distance(to.neck()) < 0.07, "{pair:?}");
            for (a, b) in [
                (from.near_hand, to.near_hand),
                (from.far_hand, to.far_hand),
                (from.near.at, to.near.at),
                (from.far.at, to.far.at),
            ] {
                assert!(a.distance(b) < 0.23, "{pair:?}: {a} {b}");
            }
        }
    }
}
