//! Baked light in the GPU, for `baked.wgsl`.
//!
//! The probes of a volume share two textures, each with a square of its own in
//! rows of [`COLUMNS`].

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, UVec3, Vec2, Vec3, Vec4};

use crate::light::{BakedLight, BakedProbe, BakedVolume};
use crate::offscreen::extent;
use crate::pipelines::HDR_FORMAT;
use crate::{Gpu, RenderError};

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
    pub fn new(volume: Option<&Grid>, probes: &[BakedProbe]) -> Self {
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

    pub fn position(&self, probe: u32) -> Vec3 {
        let [x, y, z] = self.counts;
        let cell = UVec3::new(probe % x, probe / x % y, probe / (x * y));
        let place = (cell.as_vec3() + 0.5) / UVec3::new(x, y, z).as_vec3() - 0.5;
        self.transform.transform_point3(place)
    }

    /// The probes right next to one, with the way to each in meters.
    fn around(&self, probe: usize) -> impl Iterator<Item = (usize, Vec3)> {
        let [x, y, z] = self.counts.map(|count| count as usize);
        let right = self.transform.x_axis.truncate() / x as f32;
        let up = self.transform.y_axis.truncate() / y as f32;
        let back = self.transform.z_axis.truncate() / z as f32;
        [(1, x, right), (x, y, up), (x * y, z, back)]
            .into_iter()
            .flat_map(move |(step, count, way)| {
                let place = probe / step % count;
                let before = (place > 0).then(|| (probe - step, -way));
                let after = (place + 1 < count).then(|| (probe + step, way));
                [before, after].into_iter().flatten()
            })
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

    pub fn size(&self) -> wgpu::Extent3d {
        let rows = self.probes.div_ceil(COLUMNS).max(1);
        extent(COLUMNS * self.tile, rows * self.tile)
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

    /// The numbers of the texture, square by square.
    pub fn squares(&self, halves: &[u16]) -> Vec<u16> {
        self.rows().flat_map(|row| &halves[row]).copied().collect()
    }

    fn upload(&self, gpu: &Gpu, label: &str, squares: &[u16]) -> wgpu::Texture {
        let texture = self.create(&gpu.device, label);
        self.write(gpu, &texture, squares);
        texture
    }

    /// Opposite of [`Self::squares`].
    pub fn write(&self, gpu: &Gpu, texture: &wgpu::Texture, squares: &[u16]) {
        let size = self.size();
        let mut halves = vec![0; (size.width * size.height * numbers(self.format)) as usize];
        let length = (self.tile * numbers(self.format)) as usize;
        for (row, values) in self.rows().zip(squares.chunks_exact(length)) {
            halves[row].copy_from_slice(values);
        }
        write_halves(gpu, texture, 0, 0, size, &halves);
    }
}

/// The numbers of all the layers of a mip.
pub(crate) fn read_halves(
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mip: u32,
) -> Result<Vec<u16>, RenderError> {
    let size = wgpu::Extent3d {
        width: texture.width() >> mip,
        height: texture.height() >> mip,
        depth_or_array_layers: texture.depth_or_array_layers(),
    };
    let row = size.width * numbers(texture.format()) * 2;
    let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let rows = size.height * size.depth_or_array_layers;
    let buffer = gpu.checked(|| {
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("baked light"),
            size: u64::from(padded) * u64::from(rows),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                mip_level: mip,
                ..texture.as_image_copy()
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        gpu.queue.submit([encoder.finish()]);
        buffer
    })?;
    gpu.read_buffer(&buffer, |bytes| {
        bytes
            .chunks_exact(padded as usize)
            .flat_map(|padded| bytemuck::pod_collect_to_vec::<u8, u16>(&padded[..row as usize]))
            .collect()
    })
}

/// Which of the probes right next to each one have nothing in between, from the
/// squares of distances.
pub(crate) fn open_neighbors(grid: &Grid, distances: &[u16]) -> Vec<Vec<usize>> {
    /// Around 1 in the open and 0 across a wall. Only things in the way of a
    /// part of the look are in the middle.
    const OPEN: f32 = 0.2;
    let sees = |probe: usize, way: Vec3| {
        let tile = BakedLight::DISTANCE_TILE;
        let texel = square_texel(way, tile) + probe * (tile * tile) as usize;
        let [mean, square] = [0, 1].map(|channel| from_half(distances[texel * 2 + channel]));
        // As `seen_part` of `baked.wgsl`.
        let beyond = way.length() - mean;
        let variance = (square - mean * mean).abs();
        beyond <= 0.0 || variance / (variance + beyond * beyond) > OPEN
    };
    (0..grid.len() as usize)
        .map(|probe| {
            // Whatever is close to one of them is clearer from the other.
            grid.around(probe)
                .filter(|&(other, way)| sees(probe, way) && sees(other, -way))
                .map(|(other, _)| other)
                .collect()
        })
        .collect()
}

/// Corrects the irradiance of a volume, square by square, where the probes alone
/// would show. `open` comes from [`open_neighbors`].
pub(crate) fn smooth_irradiance(grid: &Grid, open: &[Vec<usize>], squares: &mut [u16]) {
    dim_sparks(open, squares);
    fill_hidden(grid, squares);
}

/// Numbers in the square of a probe.
const SQUARE: usize = (BakedLight::IRRADIANCE_TILE.pow(2) * 4) as usize;

/// A probe may be right at a lamp, which would shine on everything around it as
/// far as the next probes. It may not be much brighter than most of those it
/// sees: the ones across a wall say nothing about its room.
fn dim_sparks(open: &[Vec<usize>], squares: &mut [u16]) {
    const MOST: f32 = 3.0;
    let total = |square: &[u16]| {
        let texels = square.as_chunks::<4>().0;
        let light = |[r, g, b, _]: &[u16; 4]| from_half(*r) + from_half(*g) + from_half(*b);
        texels.iter().map(light).sum::<f32>()
    };
    let is_hidden = |square: &[u16]| square[3] == 0;
    let lights: Vec<_> = squares
        .chunks(SQUARE)
        .map(|square| (!is_hidden(square)).then(|| total(square)))
        .collect();
    for (probe, square) in squares.chunks_mut(SQUARE).enumerate() {
        let mut around: Vec<_> = open[probe]
            .iter()
            .filter_map(|&other| lights[other])
            .collect();
        around.sort_by(f32::total_cmp);
        let Some(light) = lights[probe].filter(|_| around.len() >= 3) else {
            continue;
        };
        let most = around[around.len() / 2] * MOST;
        if light > most {
            for texel in square.as_chunks_mut::<4>().0 {
                for value in &mut texel[..3] {
                    *value = to_half(from_half(*value) * most / light);
                }
            }
        }
    }
}

/// Gives the probes inside of things the light of the ones around them, for
/// places where nothing else is near, as under a cupboard. They keep their alpha
/// of 0. Whether they see each other does not matter: from inside of something,
/// no probe does.
fn fill_hidden(grid: &Grid, squares: &mut [u16]) {
    /// Of a probe to the side of a surface, for each part of one in front.
    const SIDE: f32 = 0.05;
    let mut known: Vec<_> = squares
        .chunks(SQUARE)
        .map(|square| square[3] != 0)
        .collect();
    // From the ones around towards the middle.
    loop {
        let mut found = Vec::new();
        for probe in (0..known.len()).filter(|&probe| !known[probe]) {
            let around: Vec<_> = grid
                .around(probe)
                .filter(|&(other, _)| known[other])
                .collect();
            if around.is_empty() {
                continue;
            }
            let texels = (0..SQUARE / 4).flat_map(|texel| {
                let normal = square_direction(texel as u32, BakedLight::IRRADIANCE_TILE);
                // What faces a room is lit by that room, and not by the one on
                // the other side of the wall.
                let (mut sum, mut total) = (Vec3::ZERO, 0.0);
                for &(other, way) in &around {
                    let weight = SIDE + way.normalize_or_zero().dot(normal).max(0.0);
                    let start = other * SQUARE + texel * 4;
                    let light = [0, 1, 2].map(|channel| from_half(squares[start + channel]));
                    sum += Vec3::from_array(light) * weight;
                    total += weight;
                }
                let [r, g, b] = (sum / total).to_array().map(to_half);
                [r, g, b, 0]
            });
            found.push((probe, texels.collect::<Vec<_>>()));
        }
        if found.is_empty() {
            return;
        }
        for (probe, square) in found {
            squares[probe * SQUARE..][..SQUARE].copy_from_slice(&square);
            known[probe] = true;
        }
    }
}

/// The direction of a texel in the square of a probe, as in `probes.wgsl`.
fn square_direction(texel: u32, tile: u32) -> Vec3 {
    let inner = tile as i32 - 2;
    let is_border = |place: i32| place < 0 || place >= inner;
    let (mut x, mut y) = ((texel % tile) as i32 - 1, (texel / tile) as i32 - 1);
    if is_border(x) {
        (x, y) = (x.clamp(0, inner - 1), inner - 1 - y);
    }
    if is_border(y) {
        (x, y) = (inner - 1 - x, y.clamp(0, inner - 1));
    }
    let flat = (Vec2::new(x as f32, y as f32) + 0.5) / inner as f32 * 2.0 - 1.0;
    let z = 1.0 - flat.x.abs() - flat.y.abs();
    (flat - flat.signum() * (-z).max(0.0)).extend(z).normalize()
}

/// Opposite of [`square_direction`], for any direction.
fn square_texel(direction: Vec3, tile: u32) -> usize {
    let inner = tile as f32 - 2.0;
    let mut flat = direction.truncate() / direction.abs().element_sum();
    if direction.z < 0.0 {
        flat = (1.0 - Vec2::new(flat.y, flat.x).abs()) * flat.signum();
    }
    let cell = ((flat * 0.5 + 0.5) * inner).clamp(Vec2::ZERO, Vec2::splat(inner - 1.0));
    ((cell.y as u32 + 1) * tile + cell.x as u32 + 1) as usize
}

/// Only for numbers from zero up.
fn from_half(half: u16) -> f32 {
    f32::from_bits(u32::from(half) << 13) * 2.0_f32.powi(112)
}

/// Rounds down. Only for numbers from zero up to the largest half.
fn to_half(value: f32) -> u16 {
    ((value * 2.0_f32.powi(-112)).to_bits() >> 13) as u16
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

    /// `reflections` must be a cube for each box of the uniform.
    pub fn from_textures(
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
pub(crate) fn reflections(gpu: &Gpu, probes: &[BakedProbe]) -> wgpu::Texture {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_keep_their_value() {
        for half in 0..0x7C00 {
            assert_eq!(to_half(from_half(half)), half);
        }
        assert_eq!((from_half(0x3C00), from_half(0x7BFF)), (1.0, 65504.0));
        assert_eq!(from_half(1), 2.0_f32.powi(-24));
    }

    fn squares(probes: impl IntoIterator<Item = (f32, bool)>) -> Vec<u16> {
        let square = |(light, seen)| [to_half(light), 0, 0, u16::from(seen)].repeat(64);
        probes.into_iter().flat_map(square).collect()
    }

    /// Nothing around any of the probes.
    fn nothing(grid: &Grid) -> Vec<Vec<usize>> {
        let far = [to_half(100.0), to_half(10_000.0)];
        open_neighbors(grid, &far.repeat(grid.len() as usize * 256))
    }

    #[test]
    fn directions_find_their_texel() {
        for tile in [8, 16] {
            for y in 1..tile - 1 {
                for x in 1..tile - 1 {
                    let texel = y * tile + x;
                    let direction = square_direction(texel, tile);
                    assert_eq!(square_texel(direction * 3.0, tile), texel as usize);
                }
            }
        }
    }

    #[test]
    fn hidden_probes_take_the_light_in_front_of_them() {
        // A dark room, a thick wall and a bright room.
        let grid = Grid {
            transform: Mat4::IDENTITY,
            counts: [4, 1, 1],
        };
        let mut wall = squares([(1.0, true), (0.0, false), (0.0, false), (8.0, true)]);
        smooth_irradiance(&grid, &nothing(&grid), &mut wall);
        for (probe, light) in [(0, 1.0), (1, 1.0), (2, 8.0), (3, 8.0)] {
            assert_eq!(from_half(wall[probe * SQUARE]), light);
            assert_eq!(wall[probe * SQUARE + 3] != 0, probe % 3 == 0);
        }

        // As thin as a single probe.
        let grid = Grid {
            counts: [3, 1, 1],
            ..grid
        };
        let mut wall = squares([(1.0, true), (0.0, false), (8.0, true)]);
        smooth_irradiance(&grid, &nothing(&grid), &mut wall);
        for texel in 0..64 {
            let direction = square_direction(texel, 8);
            let light = from_half(wall[SQUARE + texel as usize * 4]);
            if direction.x < -0.5 {
                assert!(light < 2.0, "{direction}: {light}");
            } else if direction.x > 0.5 {
                assert!(light > 7.0, "{direction}: {light}");
            }
        }
    }

    #[test]
    fn a_single_probe_does_not_outshine_the_rest() {
        let grid = Grid {
            transform: Mat4::IDENTITY,
            counts: [3, 3, 1],
        };
        let mut lights = squares((0..9).map(|probe| (if probe == 4 { 100.0 } else { 1.0 }, true)));
        smooth_irradiance(&grid, &nothing(&grid), &mut lights);
        for probe in 0..9 {
            let expected = if probe == 4 { 3.0 } else { 1.0 };
            let light = from_half(lights[probe * SQUARE]);
            assert!((light - expected).abs() < 0.01, "{probe}: {light}");
        }
    }

    #[test]
    fn a_wall_keeps_the_light_of_a_narrow_room() {
        let grid = Grid {
            transform: Mat4::IDENTITY,
            counts: [3, 3, 1],
        };
        // A third of a meter between probes, with a wall in the middle.
        let mut distances = [to_half(100.0), to_half(10_000.0)].repeat(9 * 256);
        let near = [to_half(0.17), to_half(0.029)];
        distances[4 * 512..5 * 512].copy_from_slice(&near.repeat(256));
        let open = open_neighbors(&grid, &distances);
        assert_eq!(open[4], []);
        assert_eq!(open[0], [1, 3]);
        assert_eq!(open[1], [0, 2]);
        let mut lights = squares((0..9).map(|probe| (if probe == 4 { 100.0 } else { 1.0 }, true)));
        let before = lights.clone();
        smooth_irradiance(&grid, &open, &mut lights);
        assert!(lights == before);
    }
}
