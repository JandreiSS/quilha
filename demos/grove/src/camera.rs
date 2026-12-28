//! The camera, which follows the walker, and the layers that move with it.

use quilha_engine::glam::Vec2;

/// Meters from the feet of a walker at rest up to the middle of the picture, and
/// from the ground of the start to the camera that the layers were painted for.
pub const REST: f32 = 2.9;
/// The first and the last places of the camera along the level. The art covers a
/// picture of 21:9 at both.
const ENDS: (f32, f32) = (8.0, 46.0);
/// The lowest and the highest.
const HEIGHTS: (f32, f32) = (REST, 6.7);
/// Meters the walker may be to a side of the middle: a picture of 4:3 is 12
/// wide, and it must not leave it, not even at the ends of the level.
const KEEP: f32 = 5.3;
/// How far keeping the walker in may take the camera: farther, a picture of 21:9
/// sees past the ground that was painted.
const ART: (f32, f32) = (6.3, 47.7);
/// Meters the feet may be above the ground the camera is at, before it follows a
/// jump; and below the camera, so that the head stays in the picture.
const LEAP: f32 = 2.5;
const BELOW: f32 = 1.5;
/// Part of the way that is left that the camera goes in one step.
const EASE: Vec2 = Vec2::new(0.12, 0.08);

/// The groups of the scene and how much each goes with the camera: 0 stays in the
/// world, 1 stays in the picture.
pub const GROUPS: [(&str, f32); 6] = [
    ("parallax-sky", 1.0),
    ("parallax-mountains", 0.92),
    ("parallax-hills", 0.82),
    ("parallax-woods", 0.62),
    ("parallax-trees", 0.32),
    ("parallax-front", -0.25),
];

/// Where a group is, with the camera at `camera`.
pub fn parallax(camera: Vec2, factor: f32) -> Vec2 {
    // The sky is the whole picture: it goes up with the camera too.
    if factor == 1.0 {
        return camera;
    }
    Vec2::new(camera.x * factor, (camera.y - REST) * factor)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Follow {
    at: Vec2,
    /// Height of the ground the walker last stood on: a jump does not move the
    /// picture.
    ground: f32,
}

impl Follow {
    /// Already there.
    pub fn new(feet: Vec2) -> Self {
        let mut follow = Self {
            at: Vec2::ZERO,
            ground: feet.y,
        };
        follow.at = follow.target(feet);
        follow.keep(feet);
        follow
    }

    pub fn at(&self) -> Vec2 {
        self.at
    }

    pub fn step(&mut self, feet: Vec2, grounded: bool) {
        if grounded || feet.y < self.ground || feet.y > self.ground + LEAP {
            self.ground = feet.y;
        }
        let target = self.target(feet);
        self.at += (target - self.at) * EASE;
        // Or it would creep for ever.
        let near = (target - self.at).abs().cmplt(Vec2::splat(1e-3));
        self.at = Vec2::select(near, target, self.at);
        self.keep(feet);
    }

    fn target(&self, feet: Vec2) -> Vec2 {
        Vec2::new(
            feet.x.clamp(ENDS.0, ENDS.1),
            (self.ground + REST).clamp(HEIGHTS.0, HEIGHTS.1),
        )
    }

    /// However fast, the walker does not leave the picture.
    fn keep(&mut self, feet: Vec2) {
        let kept = self.at.x.clamp(feet.x - KEEP, feet.x + KEEP);
        self.at.x = kept.clamp(ART.0, ART.1);
        self.at.y = self.at.y.max(feet.y - BELOW);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs along flat ground.
    fn run(follow: &mut Follow, from: f32, speed: f32, steps: usize) -> Vec<(f32, f32)> {
        let mut x = from;
        (0..steps)
            .map(|_| {
                x += speed / 60.0;
                follow.step(Vec2::new(x, 0.0), true);
                (x, follow.at().x)
            })
            .collect()
    }

    #[test]
    fn it_follows_without_going_back_and_forth() {
        let mut follow = Follow::new(Vec2::new(10.0, 0.0));
        assert_eq!(follow.at(), Vec2::new(10.0, REST));
        let seen = run(&mut follow, 10.0, 4.0, 240);
        let moves: Vec<f32> = seen.windows(2).map(|w| w[1].1 - w[0].1).collect();
        assert!(moves.iter().all(|&step| step >= 0.0), "{moves:?}");
        // At a steady walk, the picture moves as evenly as the walker.
        for step in &moves[120..] {
            assert!((step - 4.0 / 60.0).abs() < 1e-4, "{step}");
        }
        let (x, camera) = seen[239];
        assert!(x - camera > 0.3 && x - camera < 0.7, "{}", x - camera);
        // Stopping, it arrives and rests.
        for _ in 0..120 {
            follow.step(Vec2::new(x, 0.0), true);
        }
        assert_eq!(follow.at().x, x);
    }

    #[test]
    fn it_stops_at_the_ends_and_keeps_the_walker_in_a_narrow_picture() {
        // At the start, the first place of the camera, but for who is at the wall.
        assert_eq!(Follow::new(Vec2::new(2.0, 0.0)).at().x, 2.0 + KEEP);
        assert_eq!(Follow::new(Vec2::new(4.0, 0.0)).at().x, ENDS.0);
        assert_eq!(Follow::new(Vec2::new(49.0, 0.0)).at().x, ENDS.1);
        for x in [0.6, 2.0, 8.0, 30.0, 52.0, 53.4] {
            let at = Follow::new(Vec2::new(x, 0.0)).at().x;
            // Half of a picture of 4:3, less half of the walker.
            assert!((x - at).abs() <= 6.0 - 0.28, "{x}: {at}");
        }
        // Never past what was painted.
        assert_eq!(Follow::new(Vec2::new(0.3, 0.0)).at().x, ART.0);
        assert_eq!(Follow::new(Vec2::new(53.9, 2.8)).at().x, ART.1);
        let mut follow = Follow::new(Vec2::new(20.0, 0.0));
        for (x, camera) in run(&mut follow, 20.0, 30.0, 40) {
            assert!(x - camera <= KEEP + 1e-4, "{x}: {camera}");
        }
    }

    #[test]
    fn a_jump_does_not_move_the_picture_but_new_ground_does() {
        let mut follow = Follow::new(Vec2::new(20.0, 0.0));
        for step in 0..30 {
            let height = 1.5 * (step as f32 / 30.0 * std::f32::consts::PI).sin();
            follow.step(Vec2::new(20.0, height), false);
            assert_eq!(follow.at().y, REST);
        }
        for _ in 0..200 {
            follow.step(Vec2::new(20.0, 2.0), true);
        }
        assert_eq!(follow.at().y, 2.0 + REST);
        // Falling, it follows at once, down to the lowest.
        for _ in 0..200 {
            follow.step(Vec2::new(20.0, -3.0), false);
        }
        assert_eq!(follow.at().y, REST);
    }

    #[test]
    fn the_layers_move_as_far_as_they_are() {
        let camera = Vec2::new(20.0, 4.9);
        assert_eq!(parallax(camera, 1.0), camera);
        let near = |a: Vec2, b: Vec2| (a - b).length() < 1e-5;
        assert!(near(parallax(camera, 0.62), Vec2::new(12.4, 1.24)));
        assert!(near(parallax(camera, -0.25), Vec2::new(-5.0, -0.5)));
    }
}
