//! What [`Lighting::Traced`](crate::Lighting::Traced) needs besides the rest of the
//! renderer. It only exists while in use.

pub(crate) mod geometry;
mod lamps;
pub(crate) mod materials;
pub(crate) mod pipelines;
pub(crate) mod pixels;
mod probes;
pub(crate) mod reference;

use std::ops::Range;

use bytemuck::{Pod, Zeroable};

use crate::baked::{Baked, Grid};
use crate::graph::Graph;
use crate::material::Material;
use crate::mesh::Mesh;
use crate::renderer::Draw;
use crate::texture::Texture;
use crate::{Gpu, Light, LightVolume};
use geometry::Geometry;
use lamps::Lamps;
use pipelines::RayPipelines;
use pixels::{Histories, Seen, Tracer};
use probes::Probes;

/// Matches `RayDraw` in `rays.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct RayDraw {
    first_index: u32,
    first_vertex: u32,
    material: u32,
    flags: u32,
}

/// What the renderer knows about the scene.
#[derive(Clone, Copy)]
pub(crate) struct World<'a> {
    pub meshes: &'a [Mesh],
    pub textures: &'a [Texture],
    pub materials: &'a [Material],
    pub draws: &'a [Draw],
    pub influences: &'a wgpu::Buffer,
    pub joints: &'a wgpu::Buffer,
    pub lights: &'a [Light],
    pub volume: Option<LightVolume>,
}

/// What the renderer is about to draw.
pub(crate) struct Frame<'a> {
    /// Group 0 of the scene shaders, with the baked light.
    pub scene: &'a wgpu::BindGroup,
    /// Of the picture.
    pub size: (u32, u32),
    /// Makes the same group with other light.
    pub bind_scene: &'a dyn Fn(&Baked) -> wgpu::BindGroup,
    /// See [`Renderer::render_still`](crate::Renderer::render_still).
    pub is_still: bool,
    /// See [`Camera::shot`](crate::Camera::shot).
    pub shot: u64,
}

pub(crate) struct Rays {
    geometry: Geometry,
    /// One [`RayDraw`] for each thing.
    draws: wgpu::Buffer,
    materials: Option<wgpu::Buffer>,
    lamps: Lamps,
    /// `None` before the first [`Rays::prepare`].
    probes: Option<Probes>,
    /// `None` until something is drawn with rays of its own.
    histories: Option<Histories>,
    /// How many materials and textures the shaders can see.
    known: [usize; 2],
    /// Group 2 of the shaders that trace rays.
    bind_group: Option<wgpu::BindGroup>,
    excess_reported: bool,
    volume_reported: bool,
}

impl Rays {
    pub fn new(gpu: &Gpu) -> Self {
        Self {
            geometry: Geometry::new(&gpu.device),
            draws: draw_buffer(&gpu.device, 64),
            materials: None,
            lamps: Lamps::new(&gpu.device, 16),
            probes: None,
            histories: None,
            known: [0; 2],
            bind_group: None,
            excess_reported: false,
            volume_reported: false,
        }
    }

    /// Sends what changed since the last frame. The error tells why the scene is
    /// too large for this GPU.
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        pipelines: &RayPipelines,
        world: World<'_>,
        frame: &Frame<'_>,
    ) -> Result<(), String> {
        let (places, mut is_new) = self.geometry.prepare(
            gpu,
            &pipelines.bend_inputs,
            world.meshes,
            world.draws,
            [world.influences, world.joints],
        )?;
        let draws: Vec<_> = world
            .draws
            .iter()
            .zip(places)
            .map(|(draw, place)| RayDraw {
                first_index: place.index,
                first_vertex: place.vertex,
                material: draw.material as u32,
                flags: u32::from(draw.has_holes) + 2 * u32::from(draw.faces.double_sided),
            })
            .collect();
        let draws: &[u8] = bytemuck::cast_slice(&draws);
        if draws.len() as u64 > self.draws.size() {
            // No larger than the buffer of the instances, which has a limit.
            self.draws = draw_buffer(&gpu.device, world.draws.len().next_power_of_two());
            is_new = true;
        }
        gpu.queue.write_buffer(&self.draws, 0, draws);
        is_new |= self.lamps.send(gpu, world.lights);
        // They are never removed.
        let known = [world.materials.len(), world.textures.len()];
        if known != self.known {
            let (materials, has_excess) = materials::buffer(gpu, world.materials);
            self.materials = Some(materials);
            self.known = known;
            is_new = true;
            if has_excess && !self.excess_reported {
                self.excess_reported = true;
                tracing::warn!(
                    "the scene has {} textures and the traced light sees {}; the materials of the \
                     rest have a single color in it. Use fewer textures",
                    world.textures.len(),
                    pipelines.most_textures
                );
            }
        }
        if let Some(materials) = self.materials.as_ref().filter(|_| is_new) {
            let bound = self.bind(&gpu.device, pipelines, materials, world.textures);
            self.bind_group = Some(bound);
        }
        let grid = self.grid(world.volume);
        let probes = match self.probes.take() {
            Some(probes) if probes.grid() == grid => probes,
            _ => Probes::new(gpu, &pipelines.probes, grid, frame),
        };
        self.probes.insert(probes).prepare(frame);
        if self.histories.as_ref().map(Histories::size) != Some(frame.size) {
            self.histories = Some(Histories::new(gpu, frame.size));
        }
        Ok(())
    }

    fn grid(&mut self, volume: Option<LightVolume>) -> Option<Grid> {
        match volume?.grid() {
            Ok(grid) => Some(grid),
            Err(error) => {
                if !self.volume_reported {
                    self.volume_reported = true;
                    tracing::error!("the light volume is left out: {error}");
                }
                None
            }
        }
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        pipelines: &RayPipelines,
        materials: &wgpu::Buffer,
        textures: &[Texture],
    ) -> wgpu::BindGroup {
        let textures = &textures[..textures.len().min(pipelines.most_textures as usize)];
        let views: Vec<_> = textures.iter().map(|texture| &texture.view).collect();
        let samplers: Vec<_> = textures.iter().map(|texture| &texture.sampler).collect();
        let [top, vertices, indices] = self.geometry.resources();
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rays"),
            layout: &pipelines.world,
            entries: &[
                entry(0, top),
                entry(1, vertices),
                entry(2, indices),
                entry(3, self.draws.as_entire_binding()),
                entry(4, materials.as_entire_binding()),
                entry(5, self.lamps.buffer.as_entire_binding()),
                entry(6, wgpu::BindingResource::TextureViewArray(&views)),
                entry(7, wgpu::BindingResource::SamplerArray(&samplers)),
            ],
        })
    }

    /// Group 2 of the shaders that trace rays. `None` before the first
    /// [`Rays::prepare`].
    pub fn bind_group(&self) -> Option<&wgpu::BindGroup> {
        self.bind_group.as_ref()
    }

    /// Group 0 of the scene shaders, with the light that the rays found.
    pub fn scene(&self) -> Option<&wgpu::BindGroup> {
        self.probes.as_ref().map(Probes::scene)
    }

    /// A picture was drawn.
    pub fn advance(&mut self) {
        if let Some(histories) = &mut self.histories {
            histories.advance();
        }
    }

    /// Rounds of the probes before the current frame, and with it.
    #[cfg(test)]
    pub fn rounds(&self) -> Option<[u32; 2]> {
        self.probes.as_ref().map(Probes::done)
    }

    /// What adds the passes that trace rays from the picture.
    pub fn tracer<'f>(&'f self, pipelines: &'f RayPipelines, seen: Seen<'f>) -> Option<Tracer<'f>> {
        Some(Tracer {
            seen,
            world: self.bind_group.as_ref()?,
            pipelines,
            histories: self.histories.as_ref()?,
        })
    }

    /// Adds what the rays need before the first is traced.
    pub fn build<'f>(&'f self, graph: &mut Graph<'f>, pipelines: &'f RayPipelines) {
        let geometry = &self.geometry;
        if geometry.bends() {
            graph.work("bend meshes", |encoder| {
                geometry.bend(encoder, &pipelines.bend);
            });
        }
        graph.work("structures", |encoder| geometry.build(encoder));
    }

    /// The work that finds the light of the probes, after [`Rays::build`], in parts
    /// to send to the GPU one at a time. A frame of a window has no more than one.
    pub fn probe_parts(&self) -> Vec<Range<u32>> {
        self.probes.iter().flat_map(Probes::parts).collect()
    }

    /// Adds one of [`Rays::probe_parts`].
    pub fn find_light<'f>(
        &'f self,
        graph: &mut Graph<'f>,
        pipelines: &'f RayPipelines,
        part: Range<u32>,
    ) {
        if let Some((probes, world)) = self.probes.as_ref().zip(self.bind_group.as_ref()) {
            probes.build(graph, pipelines, world, part);
        }
    }
}

/// With room for `count` [`RayDraw`]s.
fn draw_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ray draws"),
        size: (count * size_of::<RayDraw>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
