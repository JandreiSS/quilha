//! Every material and texture at once, as rays may meet any of them.

use bytemuck::{Pod, Zeroable};

use crate::Gpu;
use crate::material::{Material, MaterialUniform};

/// Textures that the shaders can choose from, if the GPU takes as many.
const MOST_TEXTURES: u32 = 1024;
/// Instead of the place of a texture.
const NO_TEXTURE: u32 = u32::MAX;

/// Matches `RayMaterial` in `rays.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct RayMaterial {
    values: MaterialUniform,
    textures: [u32; 4],
}

pub(crate) fn most_textures(limits: &wgpu::Limits) -> u32 {
    limits
        .max_binding_array_elements_per_shader_stage
        .min(limits.max_binding_array_sampler_elements_per_shader_stage)
        .min(MOST_TEXTURES)
}

/// All of `materials`, and whether some had to go without a texture.
pub(crate) fn buffer(gpu: &Gpu, materials: &[Material]) -> (wgpu::Buffer, bool) {
    let most = most_textures(&gpu.device.limits()) as usize;
    let mut has_excess = false;
    let mut place = |texture: Option<usize>| match texture {
        Some(index) if index < most => index as u32,
        Some(_) => {
            has_excess = true;
            NO_TEXTURE
        }
        None => NO_TEXTURE,
    };
    let contents: Vec<_> = materials
        .iter()
        .map(|material| RayMaterial {
            values: material.values,
            textures: material.textures.map(&mut place),
        })
        .collect();
    let bytes: &[u8] = bytemuck::cast_slice(&contents);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ray materials"),
        size: bytes.len() as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    gpu.queue.write_buffer(&buffer, 0, bytes);
    (buffer, has_excess)
}
