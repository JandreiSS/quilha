use std::time::{Duration, Instant};

/// Step used when running without a window, so results are reproducible.
pub const FIXED_DT: f32 = 1.0 / 60.0;

/// Longest step reported after a stall (debugger, window drag, suspend).
const MAX_DT: Duration = Duration::from_millis(100);

/// Interval between frame rate reports.
const REPORT_INTERVAL: Duration = Duration::from_millis(500);

/// Measures the time between frames and the average frame rate.
#[derive(Debug)]
pub struct FrameClock {
    last: Instant,
    report_start: Instant,
    report_frames: u32,
}

impl FrameClock {
    pub fn new(now: Instant) -> Self {
        Self {
            last: now,
            report_start: now,
            report_frames: 0,
        }
    }

    /// Advances to `now` and returns the step in seconds.
    pub fn tick(&mut self, now: Instant) -> f32 {
        let dt = now.saturating_duration_since(self.last).min(MAX_DT);
        self.last = now;
        self.report_frames += 1;
        dt.as_secs_f32()
    }

    /// Average frames per second, available once per report interval.
    pub fn take_fps(&mut self) -> Option<f32> {
        let elapsed = self.last.saturating_duration_since(self.report_start);
        if elapsed < REPORT_INTERVAL {
            return None;
        }
        let fps = self.report_frames as f32 / elapsed.as_secs_f32();
        self.report_start = self.last;
        self.report_frames = 0;
        Some(fps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_stalls_are_clamped() {
        let start = Instant::now();
        let mut clock = FrameClock::new(start);
        assert_eq!(clock.tick(start + Duration::from_secs(5)), 0.1);
    }

    #[test]
    fn fps_is_averaged_over_the_interval() {
        let start = Instant::now();
        let mut clock = FrameClock::new(start);
        for frame in 1..=49 {
            clock.tick(start + Duration::from_millis(10 * frame));
            assert_eq!(clock.take_fps(), None);
        }
        clock.tick(start + Duration::from_millis(500));
        let fps = clock.take_fps().unwrap();
        assert!((fps - 100.0).abs() < 0.01, "{fps}");
    }
}
