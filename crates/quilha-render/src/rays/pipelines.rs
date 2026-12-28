//! Pipelines that trace rays. Apart from the others, as they are only made when
//! someone asks for them: the shaders do not even compile without rays.

use glam::Mat4;

use super::RayDraw;
use super::geometry::BendTask;
use super::lamps::Header;
use super::materials::{RayMaterial, most_textures};
use super::pixels::PixelPipelines;
use crate::baked::{DISTANCE_FORMAT, IRRADIANCE_FORMAT};
use crate::mesh::{Influence, Vertex};
use crate::pipelines::{HDR_FORMAT, Layouts, TracedMeshes, filling_pipeline};
use crate::shaders::ShaderSources;
use crate::uniforms::GpuLight;

pub(crate) struct RayPipelines {
    /// What bends a mesh: its influences, the joints, the vertices and a
    /// [`BendTask`] at an offset.
    pub bend_inputs: wgpu::BindGroupLayout,
    /// Group 2 of `rays.wgsl`.
    pub world: wgpu::BindGroupLayout,
    /// How many of them `world` takes.
    pub most_textures: u32,
    pub bend: wgpu::ComputePipeline,
    pub probes: ProbePipelines,
    pub pixels: PixelPipelines,
    /// The meshes of the picture, lit by what the rays find.
    pub meshes: TracedMeshes,
}

/// Those of a round of `ray_probes.wgsl`, in the order they run.
pub(crate) struct ProbePipelines {
    pub rays: wgpu::RenderPipeline,
    pub set_light: wgpu::RenderPipeline,
    pub light: wgpu::RenderPipeline,
    pub set_distances: wgpu::RenderPipeline,
    pub distances: wgpu::RenderPipeline,
    /// Group 1 of those that read the rays.
    pub found: wgpu::BindGroupLayout,
    /// Group 1 of those that join the sets.
    pub sets: wgpu::BindGroupLayout,
}

/// What the rays find.
pub(crate) const FOUND_FORMAT: wgpu::TextureFormat = HDR_FORMAT;
/// Averages of any number of pictures.
pub(crate) const SUM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
/// Each set of rays, for both atlases.
pub(crate) const SET_FORMAT: wgpu::TextureFormat = HDR_FORMAT;

impl RayPipelines {
    pub fn new(device: &wgpu::Device, layouts: &Layouts, sources: &ShaderSources) -> Self {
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
        let world = world(device, most_textures);
        Self {
            probes: ProbePipelines::new(device, layouts, &world, sources),
            pixels: PixelPipelines::new(device, layouts, &world, sources),
            meshes: TracedMeshes::new(
                device,
                &layouts.scene_pipeline,
                &sources.traced_scene().compile(device),
                "fs_main",
                HDR_FORMAT,
            ),
            world,
            most_textures,
            bend_inputs,
            bend,
        }
    }
}

impl ProbePipelines {
    fn new(
        device: &wgpu::Device,
        layouts: &Layouts,
        world: &wgpu::BindGroupLayout,
        sources: &ShaderSources,
    ) -> Self {
        let texture = |label, binding, view_dimension| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension,
                        multisampled: false,
                    },
                    count: None,
                }],
            })
        };
        let found = texture("found by rays", 0, wgpu::TextureViewDimension::D2);
        let sets = texture("sets of rays", 1, wgpu::TextureViewDimension::D2Array);
        let shader = sources.ray_probes().compile(device);
        let pipeline = |entry, groups: &[Option<&wgpu::BindGroupLayout>], format| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: groups,
                ..Default::default()
            });
            filling_pipeline(device, &layout, &shader, ("vs_round", entry), &[format])
        };
        let scene = Some(&layouts.scene);
        let of_found = [scene, Some(&found)];
        let of_sets = [scene, Some(&sets)];
        Self {
            rays: pipeline("fs_rays", &[scene, None, Some(world)], FOUND_FORMAT),
            set_light: pipeline("fs_set_light", &of_found, SET_FORMAT),
            light: pipeline("fs_light", &of_sets, IRRADIANCE_FORMAT),
            set_distances: pipeline("fs_set_distances", &of_found, SET_FORMAT),
            distances: pipeline("fs_distances", &of_sets, DISTANCE_FORMAT),
            found,
            sets,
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
        (
            5,
            storage(size_of::<Header>() + size_of::<GpuLight>()),
            None,
        ),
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
