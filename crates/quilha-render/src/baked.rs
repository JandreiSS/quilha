//! Baked light in the GPU, for `baked.wgsl`.
//!
//! The probes of a volume share two textures, each with a square of its own in
//! rows of [`COLUMNS`].

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};

use crate::Gpu;
use crate::light::{BakedLight, BakedProbe, BakedVolume};
use crate::pipelines::HDR_FORMAT;

/// This and the sizes of the squares must match `baked.wgsl`.
const COLUMNS: u32 = 128;
pub(crate) const IRRADIANCE_FORMAT: wgpu::TextureFormat = HDR_FORMAT;
pub(crate) const DISTANCE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
pub(crate) const REFLECTION_FORMAT: wgpu::TextureFormat = HDR_FORMAT;

/// Matches `ReflectionBox` in `baked.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ReflectionBox {
    world_to_box: Mat4,
    position: Vec4,
    size: Vec4,
}

/// Matches `Baked` in `baked.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct BakedUniform {
    world_to_volume: Mat4,
    volume_to_world: Mat4,
    counts: [u32; 4],
    spacing: Vec4,
    box_count: [u32; 4],
    boxes: [ReflectionBox; BakedLight::MAX_REFLECTION_PROBES],
}

impl BakedUniform {
    fn new(volume: Option<&Grid>, probes: &[BakedProbe]) -> Self {
        let mut uniform = Self::zeroed();
        if let Some(grid) = volume {
            uniform.world_to_volume = grid.transform.inverse();
            uniform.volume_to_world = grid.transform;
            let [x, y, z] = grid.counts;
            uniform.counts = [x, y, z, 1];
            uniform.spacing = grid.spacing().extend(0.0);
        }
        uniform.box_count[0] = probes.len() as u32;
        for (slot, probe) in uniform.boxes.iter_mut().zip(probes) {
            *slot = ReflectionBox {
                world_to_box: probe.transform.inverse(),
                position: probe.position.extend(0.0),
                size: box_size(probe.transform).extend(0.0),
            };
        }
        uniform
    }
}

/// Meters along each axis of the box that `transform` makes of the unit cube.
pub(crate) fn box_size(transform: Mat4) -> Vec3 {
    let [x, y, z] = [transform.x_axis, transform.y_axis, transform.z_axis];
    Vec3::new(x.length(), y.length(), z.length())
}

/// Where the probes of a volume are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Grid {
    pub transform: Mat4,
    pub counts: [u32; 3],
}

impl Grid {
    pub fn len(&self) -> u32 {
        self.counts.iter().product()
    }

    /// Meters between probes.
    pub fn spacing(&self) -> Vec3 {
        let [x, y, z] = self.counts.map(|count| count as f32);
        box_size(self.transform) / Vec3::new(x, y, z)
    }
}

/// Squares of `tile` texels, one for each probe, in a single texture.
#[derive(Clone, Copy)]
pub(crate) struct Atlas {
    pub tile: u32,
    pub probes: u32,
    pub format: wgpu::TextureFormat,
}

impl Atlas {
    pub fn irradiance(probes: u32) -> Self {
        Self {
            tile: BakedLight::IRRADIANCE_TILE,
            probes,
            format: IRRADIANCE_FORMAT,
        }
    }

    pub fn distances(probes: u32) -> Self {
        Self {
            tile: BakedLight::DISTANCE_TILE,
            probes,
            format: DISTANCE_FORMAT,
        }
    }

    /// Pixels of the corner of the square of a probe.
    pub fn corner(&self, probe: u32) -> (u32, u32) {
        (probe % COLUMNS * self.tile, probe / COLUMNS * self.tile)
    }

    fn size(&self) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: COLUMNS * self.tile,
            height: self.probes.div_ceil(COLUMNS).max(1) * self.tile,
            depth_or_array_layers: 1,
        }
    }

    pub fn create(&self, device: &wgpu::Device, label: &str) -> wgpu::Texture {
        create_texture(device, label, self.size(), 1, self.format)
    }

    /// Where the rows of every square are among the numbers of the texture,
    /// square by square.
    fn rows(self) -> impl Iterator<Item = Range<usize>> {
        let length = self.tile * numbers(self.format);
        (0..self.probes).flat_map(move |probe| {
            let (x, y) = self.corner(probe);
            (0..self.tile).map(move |row| {
                let start = (y + row) * COLUMNS * length + x * numbers(self.format);
                start as usize..(start + length) as usize
            })
        })
    }

    fn upload(&self, gpu: &Gpu, label: &str, squares: &[u16]) -> wgpu::Texture {
        let texture = self.create(&gpu.device, label);
        let size = self.size();
        let mut halves = vec![0; (size.width * size.height * numbers(self.format)) as usize];
        let length = (self.tile * numbers(self.format)) as usize;
        for (row, values) in self.rows().zip(squares.chunks_exact(length)) {
            halves[row].copy_from_slice(values);
        }
        write_halves(gpu, &texture, 0, 0, size, &halves);
        texture
    }
}

/// Of each texel.
fn numbers(format: wgpu::TextureFormat) -> u32 {
    if format == DISTANCE_FORMAT { 2 } else { 4 }
}

pub(crate) fn create_texture(
    device: &wgpu::Device,
    label: &str,
    size: wgpu::Extent3d,
    mip_level_count: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Fills the layers of a mip from `layer` on, as many as `size` has.
fn write_halves(
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mip: u32,
    layer: u32,
    size: wgpu::Extent3d,
    halves: &[u16],
) {
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: mip,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        bytemuck::cast_slice(halves),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * numbers(texture.format()) * 2),
            rows_per_image: Some(size.height),
        },
        size,
    );
}

/// What the scene shaders read of a [`BakedLight`].
pub(crate) struct Baked {
    uniform: wgpu::Buffer,
    irradiance: wgpu::TextureView,
    distances: wgpu::TextureView,
    reflections: wgpu::TextureView,
}

impl Baked {
    /// Sends valid light. An empty one stands for scenes without any.
    pub fn new(gpu: &Gpu, light: &BakedLight) -> Self {
        let empty = (Vec::new(), Vec::new());
        let (grid, irradiance, distances) = match &light.volume {
            Some(BakedVolume {
                transform,
                counts,
                irradiance,
                distances,
            }) => {
                let grid = Grid {
                    transform: *transform,
                    counts: *counts,
                };
                (Some(grid), irradiance, distances)
            }
            None => (None, &empty.0, &empty.1),
        };
        let probes = grid.as_ref().map_or(0, Grid::len);
        let irradiance = Atlas::irradiance(probes).upload(gpu, "irradiance", irradiance);
        let distances = Atlas::distances(probes).upload(gpu, "distances", distances);
        Self::from_textures(
            gpu,
            BakedUniform::new(grid.as_ref(), &light.probes),
            &irradiance,
            &distances,
            &reflections(gpu, &light.probes),
        )
    }

    fn from_textures(
        gpu: &Gpu,
        uniform: BakedUniform,
        irradiance: &wgpu::Texture,
        distances: &wgpu::Texture,
        reflections: &wgpu::Texture,
    ) -> Self {
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("baked light"),
            size: size_of::<BakedUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue
            .write_buffer(&buffer, 0, bytemuck::bytes_of(&uniform));
        Self {
            uniform: buffer,
            irradiance: irradiance.create_view(&Default::default()),
            distances: distances.create_view(&Default::default()),
            reflections: reflections.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::CubeArray),
                ..Default::default()
            }),
        }
    }

    /// Irradiance, distances, reflections and the uniform.
    pub fn resources(&self) -> [wgpu::BindingResource<'_>; 4] {
        [
            wgpu::BindingResource::TextureView(&self.irradiance),
            wgpu::BindingResource::TextureView(&self.distances),
            wgpu::BindingResource::TextureView(&self.reflections),
            self.uniform.as_entire_binding(),
        ]
    }
}

/// A cube map for each probe, or a black texel if there is none.
fn reflections(gpu: &Gpu, probes: &[BakedProbe]) -> wgpu::Texture {
    let (side, mips) = if probes.is_empty() {
        (1, 1)
    } else {
        (BakedLight::PROBE_SIZE, BakedLight::PROBE_MIPS)
    };
    let faces = |side, cubes| wgpu::Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: cubes * 6,
    };
    let size = faces(side, probes.len().max(1) as u32);
    let texture = create_texture(&gpu.device, "reflections", size, mips, REFLECTION_FORMAT);
    for (probe, layer) in probes.iter().zip((0..).step_by(6)) {
        let mut start = 0;
        for mip in 0..mips {
            let size = faces(side >> mip, 1);
            let length = (size.width * size.height * 6 * numbers(REFLECTION_FORMAT)) as usize;
            let halves = &probe.texels[start..start + length];
            write_halves(gpu, &texture, mip, layer, size, halves);
            start += length;
        }
    }
    texture
}
