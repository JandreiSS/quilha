//! All the lamps of the scene. The picture only has those in view, but the light
//! of the others reaches it too.

use bytemuck::{Pod, Zeroable};

use crate::clusters::is_valid;
use crate::uniforms::GpuLight;
use crate::{Gpu, Light};

/// The start of `RayLamps` in `rays.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Header {
    count: [u32; 4],
}

pub(super) struct Lamps {
    pub buffer: wgpu::Buffer,
    capacity: usize,
}

impl Lamps {
    pub fn new(device: &wgpu::Device, capacity: usize) -> Self {
        let size = size_of::<Header>() + capacity * size_of::<GpuLight>();
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ray lamps"),
                size: size as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            capacity,
        }
    }

    /// Returns whether the buffer is another.
    pub fn send(&mut self, gpu: &Gpu, lights: &[Light]) -> bool {
        // Rays need no shadow map, only to know if there are shadows.
        let lamps: Vec<_> = lights
            .iter()
            .filter(|light| is_valid(light))
            .map(|light| GpuLight::new(light, light.shadows.then_some((0, 0.0))))
            .collect();
        let is_new = lamps.len() > self.capacity;
        if is_new {
            *self = Self::new(&gpu.device, lamps.len().next_power_of_two());
        }
        let header = Header {
            count: [lamps.len() as u32, 0, 0, 0],
        };
        let write = |offset, data| gpu.queue.write_buffer(&self.buffer, offset, data);
        write(0, bytemuck::bytes_of(&header));
        write(size_of::<Header>() as u64, bytemuck::cast_slice(&lamps));
        is_new
    }
}
