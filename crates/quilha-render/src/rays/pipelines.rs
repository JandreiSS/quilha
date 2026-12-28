//! Pipelines that trace rays. Apart from the others, as they are only made when
//! someone asks for them: the shaders do not even compile without rays.

use glam::Mat4;

use super::RayDraw;
use super::geometry::BendTask;
use super::materials::{RayMaterial, most_textures};
use crate::mesh::{Influence, Vertex};
use crate::shaders::ShaderSources;

pub(crate) struct RayPipelines {
    /// What bends a mesh: its influences, the joints, the vertices and a
    /// [`BendTask`] at an offset.
    pub bend_inputs: wgpu::BindGroupLayout,
    /// Group 2 of `rays.wgsl`.
    pub world: wgpu::BindGroupLayout,
    /// How many of them `world` takes.
    pub most_textures: u32,
    pub bend: wgpu::ComputePipeline,
}

impl RayPipelines {
    pub fn new(device: &wgpu::Device, sources: &ShaderSources) -> Self {
        let most_textures = most_textures(&device.limits());
        let bend_inputs = bend_inputs(device);
        let bend = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("bend"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    bind_group_layouts: &[Some(&bend_inputs)],
                    ..Default::default()
                }),
            ),
            module: &sources.bend().compile(device),
            entry_point: Some("cs_bend"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            world: world(device, most_textures),
            most_textures,
            bend_inputs,
            bend,
        }
    }
}

fn buffer(ty: wgpu::BufferBindingType, size: usize) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: wgpu::BufferSize::new(size as u64),
    }
}

fn storage(size: usize) -> wgpu::BindingType {
    buffer(wgpu::BufferBindingType::Storage { read_only: true }, size)
}

fn bend_inputs(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let vertices = wgpu::BufferBindingType::Storage { read_only: false };
    let entries = [
        (14, storage(size_of::<Influence>())),
        (15, storage(size_of::<Mat4>())),
        (16, buffer(vertices, size_of::<Vertex>())),
        (
            17,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(size_of::<BendTask>() as u64),
            },
        ),
    ];
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bend"),
        entries: &entries.map(|(binding, ty)| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty,
            count: None,
        }),
    })
}

fn world(device: &wgpu::Device, most_textures: u32) -> wgpu::BindGroupLayout {
    let textures = std::num::NonZeroU32::new(most_textures);
    let entries = [
        (
            0,
            wgpu::BindingType::AccelerationStructure {
                vertex_return: false,
            },
            None,
        ),
        (1, storage(size_of::<Vertex>()), None),
        (2, storage(size_of::<u32>()), None),
        (3, storage(size_of::<RayDraw>()), None),
        (4, storage(size_of::<RayMaterial>()), None),
        (6, crate::texture::texture_binding(), textures),
        (
            7,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            textures,
        ),
    ];
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("rays"),
        entries: &entries.map(|(binding, ty, count)| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count,
        }),
    })
}
