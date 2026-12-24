//! How long a frame and its passes take. Costs nothing until a frame is
//! measured.

use std::time::{Duration, Instant};

use crate::{Gpu, RenderError};

/// Time spent on one kind of pass. Passes of the same name are added up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassTiming {
    pub name: &'static str,
    /// Time to record the pass.
    pub cpu: Duration,
    /// Time to run it. `None` if this GPU cannot measure it.
    pub gpu: Option<Duration>,
}

/// Time spent on one frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameTimings {
    /// Time to prepare and submit the frame, without waiting for the GPU.
    pub cpu: Duration,
    /// From the start of the first pass to the end of the last. `None` if this
    /// GPU cannot measure it.
    pub gpu: Option<Duration>,
    /// In the order they first run.
    pub passes: Vec<PassTiming>,
}

/// Measures one frame at a time.
#[derive(Default)]
pub(crate) struct Profiler {
    /// Stays empty without support for timestamps.
    queries: Option<Queries>,
    /// Name and CPU time of each pass, in the order they run.
    passes: Vec<(&'static str, Duration)>,
}

/// A begin and an end timestamp for each pass.
struct Queries {
    set: wgpu::QuerySet,
    /// The GPU writes here first, as it cannot write to a buffer the CPU reads.
    resolved: wgpu::Buffer,
    readback: wgpu::Buffer,
    passes: usize,
}

impl Queries {
    fn new(device: &wgpu::Device, passes: usize) -> Self {
        let buffer = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (passes * 2 * size_of::<u64>()) as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("pass times"),
                ty: wgpu::QueryType::Timestamp,
                count: passes as u32 * 2,
            }),
            resolved: buffer(
                "resolved pass times",
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            ),
            readback: buffer("pass times", wgpu::BufferUsages::MAP_READ),
            passes,
        }
    }
}

impl Profiler {
    /// Forgets the last frame and gets ready for one with this many passes.
    pub fn begin(&mut self, device: &wgpu::Device, passes: usize) {
        self.passes.clear();
        let enough = self.queries.as_ref().is_some_and(|q| q.passes == passes);
        if !enough && device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            self.queries = Some(Queries::new(device, passes));
        }
    }

    /// The timestamps the next pass must write.
    pub fn next_pass(&self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let first = self.passes.len() as u32 * 2;
        self.queries
            .as_ref()
            .map(|queries| wgpu::RenderPassTimestampWrites {
                query_set: &queries.set,
                beginning_of_pass_write_index: Some(first),
                end_of_pass_write_index: Some(first + 1),
            })
    }

    #[cfg(test)]
    pub fn is_ready(&self) -> bool {
        self.queries.is_some()
    }

    /// Ends the pass whose recording started at `start`.
    pub fn end_pass(&mut self, name: &'static str, start: Instant) {
        self.passes.push((name, start.elapsed()));
    }

    /// Goes after the last pass.
    pub fn finish(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(queries) = &self.queries {
            let count = self.passes.len() as u32 * 2;
            encoder.resolve_query_set(&queries.set, 0..count, &queries.resolved, 0);
            encoder.copy_buffer_to_buffer(&queries.resolved, 0, &queries.readback, 0, None);
        }
    }

    /// Waits for the GPU and returns the times of the submitted frame.
    pub fn read(&self, gpu: &Gpu, cpu: Duration) -> Result<FrameTimings, RenderError> {
        let Some(queries) = &self.queries else {
            gpu.wait()?;
            return Ok(summarize(cpu, &self.passes, None));
        };
        let ticks = gpu.read_buffer(&queries.readback, |bytes| {
            // Copied because the mapped memory may not be aligned for u64.
            bytemuck::pod_collect_to_vec::<u8, u64>(bytes)
        })?;
        let period = f64::from(gpu.queue.get_timestamp_period());
        Ok(summarize(cpu, &self.passes, Some((&ticks, period))))
    }
}

/// `ticks` has the begin and the end of each pass, and how many nanoseconds a
/// tick takes.
fn summarize(
    cpu: Duration,
    recorded: &[(&'static str, Duration)],
    ticks: Option<(&[u64], f64)>,
) -> FrameTimings {
    let between = |begin: u64, end: u64, period: f64| {
        // Timestamps may go back when the GPU changes its clock.
        Duration::from_nanos((end.saturating_sub(begin) as f64 * period) as u64)
    };
    let mut passes: Vec<PassTiming> = Vec::new();
    for (index, &(name, cpu)) in recorded.iter().enumerate() {
        let gpu =
            ticks.map(|(ticks, period)| between(ticks[index * 2], ticks[index * 2 + 1], period));
        match passes.iter_mut().find(|pass| pass.name == name) {
            Some(pass) => {
                pass.cpu += cpu;
                pass.gpu = pass.gpu.zip(gpu).map(|(a, b)| a + b);
            }
            None => passes.push(PassTiming { name, cpu, gpu }),
        }
    }
    let gpu = ticks.map(|(ticks, period)| {
        let first = ticks.iter().min().copied().unwrap_or_default();
        let last = ticks.iter().max().copied().unwrap_or_default();
        between(first, last, period)
    });
    FrameTimings { cpu, gpu, passes }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_pass_gets_its_own_times_and_equal_names_are_added() {
        let us = Duration::from_micros;
        let recorded = [("shadows", us(1)), ("scene", us(5)), ("shadows", us(2))];
        // Two microseconds per tick, with a gap before the last pass.
        let ticks = [100, 103, 103, 113, 120, 121];
        let pass = |name, cpu, gpu: Option<u64>| PassTiming {
            name,
            cpu: us(cpu),
            gpu: gpu.map(us),
        };
        let timings = summarize(us(20), &recorded, Some((&ticks, 2000.0)));
        assert_eq!((timings.cpu, timings.gpu), (us(20), Some(us(42))));
        assert_eq!(
            timings.passes,
            [pass("shadows", 3, Some(8)), pass("scene", 5, Some(20)),]
        );

        let timings = summarize(us(20), &recorded, None);
        assert_eq!((timings.cpu, timings.gpu), (us(20), None));
        assert_eq!(
            timings.passes,
            [pass("shadows", 3, None), pass("scene", 5, None)]
        );
    }
}
