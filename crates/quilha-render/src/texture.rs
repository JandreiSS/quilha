use image::RgbaImage;

use crate::offscreen::extent;
use crate::{Gpu, RenderError};

/// How the numbers of an image are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSpace {
    /// Colors made to be seen: base color and emissive.
    Srgb,
    /// Plain values: normals, metallic and roughness.
    Linear,
}

/// What appears outside the 0 to 1 range of texture coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Wrap {
    #[default]
    Repeat,
    Mirror,
    /// Stretches the border.
    Clamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    /// Smooth, also between mipmaps and at grazing angles.
    #[default]
    Linear,
    /// Sharp texels, for pixel art.
    Nearest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sampling {
    pub wrap_u: Wrap,
    pub wrap_v: Wrap,
    pub filter: Filter,
}

/// An image to send to the GPU. The first row is the top, at `v = 0`.
#[derive(Debug, Clone, Copy)]
pub struct TextureData<'a> {
    pub image: &'a RgbaImage,
    pub color_space: ColorSpace,
    pub sampling: Sampling,
}

impl TextureData<'_> {
    pub(crate) fn validate(&self, max: u32) -> Result<(), RenderError> {
        let (width, height) = self.image.dimensions();
        if (1..=max).contains(&width) && (1..=max).contains(&height) {
            Ok(())
        } else {
            Err(RenderError::InvalidSize { width, height, max })
        }
    }
}

#[derive(Clone)]
pub(crate) struct Texture {
    pub view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    pub color_space: ColorSpace,
}

impl Texture {
    /// Uploads a valid image and fills its mipmaps.
    pub fn new(gpu: &Gpu, mipmaps: &MipmapGenerator, data: TextureData<'_>) -> Self {
        let (width, height) = data.image.dimensions();
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("texture"),
            size: extent(width, height),
            mip_level_count: width.max(height).ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: format(data.color_space),
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        gpu.queue.write_texture(
            texture.as_image_copy(),
            data.image.as_raw(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: None,
            },
            extent(width, height),
        );
        mipmaps.generate(gpu, &texture, 0, data.color_space);
        Self {
            view: texture.create_view(&Default::default()),
            sampler: create_sampler(&gpu.device, data.sampling),
            color_space: data.color_space,
        }
    }
}

fn format(color_space: ColorSpace) -> wgpu::TextureFormat {
    match color_space {
        ColorSpace::Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
        ColorSpace::Linear => wgpu::TextureFormat::Rgba8Unorm,
    }
}

fn create_sampler(device: &wgpu::Device, sampling: Sampling) -> wgpu::Sampler {
    let wrap = |wrap| match wrap {
        Wrap::Repeat => wgpu::AddressMode::Repeat,
        Wrap::Mirror => wgpu::AddressMode::MirrorRepeat,
        Wrap::Clamp => wgpu::AddressMode::ClampToEdge,
    };
    // Anisotropy is only valid when every filter is linear.
    let (filter, mipmap_filter, anisotropy_clamp) = match sampling.filter {
        Filter::Linear => (wgpu::FilterMode::Linear, wgpu::MipmapFilterMode::Linear, 16),
        Filter::Nearest => (
            wgpu::FilterMode::Nearest,
            wgpu::MipmapFilterMode::Nearest,
            1,
        ),
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("texture"),
        address_mode_u: wrap(sampling.wrap_u),
        address_mode_v: wrap(sampling.wrap_v),
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter,
        anisotropy_clamp,
        ..Default::default()
    })
}

/// Draws each mipmap from the previous one. sRGB views make the GPU average in
/// linear space.
pub(crate) struct MipmapGenerator {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    srgb: wgpu::RenderPipeline,
    linear: wgpu::RenderPipeline,
}

impl MipmapGenerator {
    pub fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mipmap"),
            entries: &[
                entry(0, texture_binding()),
                entry(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/mipmap.wgsl"));
        let pipeline = |color_space| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mipmap"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(format(color_space).into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mipmap"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            srgb: pipeline(ColorSpace::Srgb),
            linear: pipeline(ColorSpace::Linear),
            layout,
            sampler,
        }
    }

    /// Fills the mipmaps of one layer.
    pub fn generate(
        &self,
        gpu: &Gpu,
        texture: &wgpu::Texture,
        layer: u32,
        color_space: ColorSpace,
    ) {
        let level = |base_mip_level| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level,
                mip_level_count: Some(1),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        for target in 1..texture.mip_level_count() {
            let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mipmap"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&level(target - 1)),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mipmap"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &level(target),
                    depth_slice: None,
                    resolve_target: None,
                    ops: Default::default(),
                })],
                ..Default::default()
            });
            pass.set_pipeline(match color_space {
                ColorSpace::Srgb => &self.srgb,
                ColorSpace::Linear => &self.linear,
            });
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

pub(crate) fn texture_binding() -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}
