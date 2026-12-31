use bytemuck::{Pod, Zeroable};
use glam::{Vec3, Vec4};

use crate::texture::{Texture, texture_binding};
use crate::{ColorSpace, Gpu, RenderError, TextureHandle};

/// Surface of a mesh, following glTF's metallic-roughness model. Textures
/// multiply the value of the same name. Colors are linear RGB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialData {
    /// Color and opacity. Opacity only matters with `alpha_cutoff`.
    pub base_color: Vec4,
    pub base_color_texture: Option<TextureHandle>,
    pub metallic: f32,
    /// 0 is a mirror-like highlight, 1 is fully matte.
    pub roughness: f32,
    /// Roughness in green, metallic in blue.
    pub metallic_roughness_texture: Option<TextureHandle>,
    /// How much the red of `metallic_roughness_texture` holds back the light from
    /// around, from 0 to 1. In glTF that channel may have anything.
    pub occlusion: f32,
    /// Tangent space, with green pointing up in the image, as in glTF.
    pub normal_texture: Option<TextureHandle>,
    pub normal_scale: f32,
    /// Light the surface gives off by itself.
    pub emissive: Vec3,
    pub emissive_texture: Option<TextureHandle>,
    /// Parts with less opacity than this are not drawn. `None` is opaque.
    pub alpha_cutoff: Option<f32>,
    /// Also shows the back of the triangles.
    pub double_sided: bool,
    /// Meters that the textures cover before they repeat, whatever the size of
    /// what has them. `None` lays them as the texture coordinates say.
    pub size: Option<f32>,
}

impl Default for MaterialData {
    fn default() -> Self {
        Self {
            base_color: Vec4::ONE,
            base_color_texture: None,
            metallic: 0.0,
            roughness: 1.0,
            metallic_roughness_texture: None,
            occlusion: 0.0,
            normal_texture: None,
            normal_scale: 1.0,
            emissive: Vec3::ZERO,
            emissive_texture: None,
            alpha_cutoff: None,
            double_sided: false,
            size: None,
        }
    }
}

impl MaterialData {
    pub(crate) fn validate(&self) -> Result<(), RenderError> {
        for (name, finite) in [
            ("base_color", self.base_color.is_finite()),
            ("metallic", self.metallic.is_finite()),
            ("roughness", self.roughness.is_finite()),
            ("occlusion", self.occlusion.is_finite()),
            ("normal_scale", self.normal_scale.is_finite()),
            ("emissive", self.emissive.is_finite()),
            ("alpha_cutoff", self.alpha_cutoff.is_none_or(f32::is_finite)),
            (
                "size",
                self.size.is_none_or(|size| size.is_normal() && size > 0.0),
            ),
        ] {
            if !finite {
                return Err(RenderError::InvalidMaterial(name));
            }
        }
        Ok(())
    }

    /// Texture slots in binding order, with the color space each one needs.
    pub(crate) fn slots(&self) -> [(&'static str, Option<TextureHandle>, ColorSpace); 4] {
        use ColorSpace::{Linear, Srgb};
        [
            ("base_color_texture", self.base_color_texture, Srgb),
            (
                "metallic_roughness_texture",
                self.metallic_roughness_texture,
                Linear,
            ),
            ("normal_texture", self.normal_texture, Linear),
            ("emissive_texture", self.emissive_texture, Srgb),
        ]
    }
}

/// Matches `Material` in `material.wgsl`, and the start of `RayMaterial` in
/// `rays.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct MaterialUniform {
    base_color: Vec4,
    emissive: Vec3,
    metallic: f32,
    roughness: f32,
    normal_scale: f32,
    alpha_cutoff: f32,
    occlusion: f32,
}

#[derive(Clone)]
pub(crate) struct Material {
    pub bind_group: wgpu::BindGroup,
    pub values: MaterialUniform,
    /// Positions in the list of the renderer, in the order of
    /// [`MaterialData::slots`].
    pub textures: [Option<usize>; 4],
    pub double_sided: bool,
    /// Some parts are not drawn.
    pub has_holes: bool,
    /// See [`MaterialData::size`].
    pub size: Option<f32>,
}

impl Material {
    /// `textures` follow the order of [`MaterialData::slots`], as well as the
    /// `positions` of those that the material asks for.
    pub fn new(
        gpu: &Gpu,
        layout: &wgpu::BindGroupLayout,
        data: &MaterialData,
        textures: [&Texture; 4],
        positions: [Option<usize>; 4],
    ) -> Self {
        let uniform = MaterialUniform {
            base_color: data.base_color,
            emissive: data.emissive,
            metallic: data.metallic.clamp(0.0, 1.0),
            roughness: data.roughness.clamp(0.0, 1.0),
            normal_scale: data.normal_scale,
            // Nothing is below the lowest number, so nothing is cut.
            alpha_cutoff: data.alpha_cutoff.unwrap_or(f32::MIN),
            occlusion: data.occlusion.clamp(0.0, 1.0),
        };
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("material"),
            size: size_of::<MaterialUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue
            .write_buffer(&buffer, 0, bytemuck::bytes_of(&uniform));

        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }];
        for (texture, slot) in textures.into_iter().zip(0..) {
            entries.push(wgpu::BindGroupEntry {
                binding: 1 + slot * 2,
                resource: wgpu::BindingResource::TextureView(&texture.view),
            });
            entries.push(wgpu::BindGroupEntry {
                binding: 2 + slot * 2,
                resource: wgpu::BindingResource::Sampler(&texture.sampler),
            });
        }
        Self {
            bind_group: gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("material"),
                layout,
                entries: &entries,
            }),
            values: uniform,
            textures: positions,
            double_sided: data.double_sided,
            has_holes: data.alpha_cutoff.is_some(),
            size: data.size,
        }
    }
}

/// Binding 0 holds the values; each slot then takes a texture and a sampler.
pub(crate) fn create_material_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    let mut entries = vec![entry(
        0,
        wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(size_of::<MaterialUniform>() as u64),
        },
    )];
    for slot in 0..4 {
        entries.push(entry(1 + slot * 2, texture_binding()));
        entries.push(entry(
            2 + slot * 2,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        ));
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("material"),
        entries: &entries,
    })
}
