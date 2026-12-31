//! Materials, and the textures and images they use.

use std::collections::HashMap;
use std::io::Cursor;

use glam::{Vec3, Vec4};
use gltf::json::material::AlphaMode;
use gltf::json::texture::{MagFilter, WrappingMode};
use gltf::json::validation::Checked;
use gltf::json::{Index, Root, texture};
use image::{ImageFormat, ImageReader, Limits, RgbaImage};

use crate::accessor::Buffers;
use crate::error::{Fail, malformed, unsupported};
use crate::{Filter, Material, Model, Texture, Wrap};

const MAX_SIDE: u32 = 16384;

pub(crate) struct Materials {
    /// glTF texture index to model texture index.
    textures: HashMap<usize, usize>,
    /// glTF image index to model image index.
    images: HashMap<usize, usize>,
    pixels_left: u64,
    pub(crate) blend: bool,
    /// A map was left out because of its UV map.
    pub(crate) second_uv: bool,
}

impl Default for Materials {
    fn default() -> Self {
        Self {
            textures: HashMap::new(),
            images: HashMap::new(),
            // 64 textures of 4096x4096, or 4 GiB.
            pixels_left: 1 << 30,
            blend: false,
            second_uv: false,
        }
    }
}

/// The glTF default material.
pub(crate) fn default_material() -> Material {
    Material {
        name: None,
        base_color: Vec4::ONE,
        base_color_texture: None,
        metallic: 1.0,
        roughness: 1.0,
        metallic_roughness_texture: None,
        normal_texture: None,
        normal_scale: 1.0,
        emissive: Vec3::ZERO,
        emissive_texture: None,
        alpha_cutoff: None,
        double_sided: false,
    }
}

fn finite(value: f32) -> Result<f32, Fail> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(malformed("a material has an infinite factor"))
    }
}

/// A factor the specification limits to 0..=1.
fn factor(value: f32) -> Result<f32, Fail> {
    finite(value).map(|v| v.clamp(0.0, 1.0))
}

impl Materials {
    pub(crate) fn load(
        &mut self,
        root: &Root,
        buffers: &mut Buffers,
        material: &gltf::json::Material,
        model: &mut Model,
    ) -> Result<Material, Fail> {
        let pbr = &material.pbr_metallic_roughness;
        // Maps that are not visible yet are not worth refusing the model.
        let mut slot = |info: Option<(Index<texture::Texture>, u32)>, visible: bool| {
            let Some((index, tex_coord)) = info else {
                return Ok(None);
            };
            if tex_coord != 0 && !visible {
                self.second_uv = true;
                return Ok(None);
            }
            if tex_coord != 0 {
                return Err(unsupported(
                    "a texture uses a second UV map; export with one UV map",
                ));
            }
            self.texture(root, buffers, index, model).map(Some)
        };
        let info = |i: &texture::Info| (i.index, i.tex_coord);
        let base_color_texture = slot(pbr.base_color_texture.as_ref().map(info), true)?;
        let metallic_roughness_texture =
            slot(pbr.metallic_roughness_texture.as_ref().map(info), false)?;
        let normal = material.normal_texture.as_ref();
        let normal_texture = slot(normal.map(|n| (n.index, n.tex_coord)), false)?;
        let emissive_texture = slot(material.emissive_texture.as_ref().map(info), true)?;

        let Checked::Valid(alpha_mode) = material.alpha_mode else {
            return Err(malformed("a material has an unknown alphaMode"));
        };
        let alpha_cutoff = match alpha_mode {
            AlphaMode::Mask => Some(finite(material.alpha_cutoff.unwrap_or_default().0)?),
            AlphaMode::Blend => {
                self.blend = true;
                None
            }
            AlphaMode::Opaque => None,
        };
        let [r, g, b, a] = pbr.base_color_factor.0;
        let [er, eg, eb] = material.emissive_factor.0;
        Ok(Material {
            name: material.name.clone(),
            base_color: Vec4::new(factor(r)?, factor(g)?, factor(b)?, factor(a)?),
            base_color_texture,
            metallic: factor(pbr.metallic_factor.0)?,
            roughness: factor(pbr.roughness_factor.0)?,
            metallic_roughness_texture,
            normal_texture,
            normal_scale: normal.map_or(Ok(1.0), |n| finite(n.scale))?,
            emissive: Vec3::new(factor(er)?, factor(eg)?, factor(eb)?),
            emissive_texture,
            alpha_cutoff,
            double_sided: material.double_sided,
        })
    }

    fn texture(
        &mut self,
        root: &Root,
        buffers: &mut Buffers,
        index: Index<texture::Texture>,
        model: &mut Model,
    ) -> Result<usize, Fail> {
        if let Some(&loaded) = self.textures.get(&index.value()) {
            return Ok(loaded);
        }
        let texture = root
            .get(index)
            .ok_or_else(|| malformed(format!("texture {index} does not exist")))?;
        if texture.source.value() == u32::MAX as usize {
            return Err(unsupported(format!(
                "texture {index} has no PNG or JPEG image; export with PNG or JPEG textures"
            )));
        }
        let image = self.image(root, buffers, texture.source, model)?;

        let mut result = Texture {
            image,
            wrap_u: Wrap::Repeat,
            wrap_v: Wrap::Repeat,
            filter: Filter::Linear,
        };
        if let Some(sampler) = texture.sampler {
            let sampler = root
                .get(sampler)
                .ok_or_else(|| malformed(format!("sampler {sampler} does not exist")))?;
            result.wrap_u = wrap(sampler.wrap_s)?;
            result.wrap_v = wrap(sampler.wrap_t)?;
            result.filter = match sampler.mag_filter {
                Some(Checked::Valid(MagFilter::Nearest)) => Filter::Nearest,
                Some(Checked::Invalid) => {
                    return Err(malformed("a sampler has an unknown filter"));
                }
                _ => Filter::Linear,
            };
        }
        self.textures.insert(index.value(), model.textures.len());
        model.textures.push(result);
        Ok(model.textures.len() - 1)
    }

    fn image(
        &mut self,
        root: &Root,
        buffers: &mut Buffers,
        index: Index<gltf::json::Image>,
        model: &mut Model,
    ) -> Result<usize, Fail> {
        if let Some(&loaded) = self.images.get(&index.value()) {
            return Ok(loaded);
        }
        let image = root
            .get(index)
            .ok_or_else(|| malformed(format!("image {index} does not exist")))?;
        let owned;
        let bytes: &[u8] = match (image.buffer_view, &image.uri) {
            (Some(view), _) => buffers.view(view)?.0,
            (None, Some(uri)) => {
                owned = buffers.resolver.load(uri)?;
                &owned
            }
            (None, None) => {
                return Err(malformed(format!("image {index} has no data")));
            }
        };
        let decoded = self.decode(bytes, index.value())?;
        self.images.insert(index.value(), model.images.len());
        model.images.push(decoded);
        Ok(model.images.len() - 1)
    }

    pub(crate) fn decode(&mut self, bytes: &[u8], index: usize) -> Result<RgbaImage, Fail> {
        let fail = |cause: &dyn std::fmt::Display| Fail::Image(format!("image {index}: {cause}"));
        let format = match image::guess_format(bytes) {
            Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg)) => format,
            _ => return Err(fail(&"it is neither PNG nor JPEG")),
        };
        let reader = || {
            let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
            let mut limits = Limits::default();
            limits.max_image_width = Some(MAX_SIDE);
            limits.max_image_height = Some(MAX_SIDE);
            reader.limits(limits);
            reader
        };
        // The size is read first so that the decoder never allocates past it.
        let (width, height) = reader().into_dimensions().map_err(|e| fail(&e))?;
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return Err(fail(&format!(
                "{width}x{height} is out of the 1 to {MAX_SIDE} range"
            )));
        }
        self.pixels_left = self
            .pixels_left
            .checked_sub(u64::from(width) * u64::from(height))
            .ok_or_else(|| fail(&"the textures are too large together; make them smaller"))?;
        Ok(reader().decode().map_err(|e| fail(&e))?.into_rgba8())
    }
}

fn wrap(mode: Checked<WrappingMode>) -> Result<Wrap, Fail> {
    match mode {
        Checked::Valid(WrappingMode::Repeat) => Ok(Wrap::Repeat),
        Checked::Valid(WrappingMode::MirroredRepeat) => Ok(Wrap::Mirror),
        Checked::Valid(WrappingMode::ClampToEdge) => Ok(Wrap::Clamp),
        Checked::Invalid => Err(malformed("a sampler has an unknown wrap mode")),
    }
}
