//! The volume of probes that `ray_probes.wgsl` keeps up to date, a few rays at a
//! time.

use std::ops::Range;

use super::Frame;
use super::pipelines::{FOUND_FORMAT, ProbePipelines, RayPipelines, SET_FORMAT};
use crate::baked::{Atlas, Baked, BakedUniform, Grid, create_texture, reflections};
use crate::graph::Graph;
use crate::offscreen::extent;
use crate::{BakedLight, Gpu};

/// These two must match `ray_probes.wgsl`.
const SETS: u32 = 8;
const SET_RAYS: u32 = 512;
/// Rounds of the first frame of a window or of a shot, for it not to start dark. Light bounces
/// about three times, and the next frames do the rest.
const FIRST_ROUNDS: u32 = 3 * SETS;
/// Rounds of a still picture, which must look the same as if it had been in a
/// window for long.
const STILL_ROUNDS: u32 = 8 * SETS;
/// The most that is sent to the GPU at once: a round of the largest volume. With
/// many lamps it takes 15 ms in a fast GPU, and the system resets one that is busy
/// for 2 seconds.
const MOST_RAYS: u32 = BakedLight::MAX_VOLUME_PROBES * SET_RAYS;

/// What the probes know, for the scene shaders. There are two: each round reads
/// one and fills the other.
struct Side {
    baked: Baked,
    irradiance: wgpu::TextureView,
    distances: wgpu::TextureView,
    /// Group 0 of the scene shaders, with this light instead of the baked one.
    scene: wgpu::BindGroup,
}

pub(super) struct Probes {
    /// `None` without a volume. Nothing has to be found then.
    grid: Option<Grid>,
    sides: [Side; 2],
    /// The bind group that those of the sides were made after.
    made_after: wgpu::BindGroup,
    found: wgpu::TextureView,
    found_input: wgpu::BindGroup,
    /// Light and distances. Each set of rays has a layer of its own.
    sets: [Sets; 2],
    /// Rounds done before this frame, and with it.
    rounds: [u32; 2],
    /// Extra rounds left for the next frames.
    owed: u32,
    /// The camera shot of the last picture.
    shot: Option<u64>,
}

struct Sets {
    layers: Vec<wgpu::TextureView>,
    input: wgpu::BindGroup,
}

impl Probes {
    /// Everything is dark in the beginning.
    pub fn new(
        gpu: &Gpu,
        pipelines: &ProbePipelines,
        grid: Option<Grid>,
        frame: &Frame<'_>,
    ) -> Self {
        let device = &gpu.device;
        let count = grid.as_ref().map_or(0, Grid::len);
        let atlases = [Atlas::irradiance(count), Atlas::distances(count)];
        let sides = [(); 2].map(|()| {
            let irradiance = atlases[0].create(device, "probe light");
            let distances = atlases[1].create(device, "probe distances");
            let uniform = BakedUniform::new(grid.as_ref(), &[]);
            let cubes = reflections(gpu, &[]);
            let baked = Baked::from_textures(gpu, uniform, &irradiance, &distances, &cubes);
            Side {
                scene: (frame.bind_scene)(&baked),
                baked,
                irradiance: irradiance.create_view(&Default::default()),
                distances: distances.create_view(&Default::default()),
            }
        });
        let input = |layout, binding, view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("probes"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                }],
            })
        };
        let size = extent(SET_RAYS, count.max(1));
        let found = create_texture(device, "found by rays", size, 1, FOUND_FORMAT);
        let found = found.create_view(&Default::default());
        let sets = atlases.map(|atlas| {
            let size = wgpu::Extent3d {
                depth_or_array_layers: SETS,
                ..atlas.size()
            };
            let texture = create_texture(device, "sets of rays", size, 1, SET_FORMAT);
            let layer = |layer| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            };
            let all = texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
            Sets {
                layers: (0..SETS).map(layer).collect(),
                input: input(&pipelines.sets, 1, &all),
            }
        });
        Self {
            grid,
            sides,
            made_after: frame.scene.clone(),
            found_input: input(&pipelines.found, 0, &found),
            found,
            sets,
            rounds: [0; 2],
            owed: 0,
            shot: None,
        }
    }

    pub fn grid(&self) -> Option<Grid> {
        self.grid
    }

    #[cfg(test)]
    pub fn done(&self) -> [u32; 2] {
        self.rounds
    }

    /// Chooses how much to do in the next frame.
    pub fn prepare(&mut self, frame: &Frame<'_>) {
        if self.made_after != *frame.scene {
            self.made_after = frame.scene.clone();
            for side in &mut self.sides {
                side.scene = (frame.bind_scene)(&side.baked);
            }
        }
        // A still picture does not depend on what was drawn before.
        let done = if frame.is_still { 0 } else { self.rounds[1] };
        // The size of the picture and where the camera is do not matter to them. In
        // another shot, the scene may be another too.
        let is_new = done == 0 || self.shot != Some(frame.shot);
        self.shot = Some(frame.shot);
        if frame.is_still {
            self.owed = 0;
        } else if is_new {
            self.owed = FIRST_ROUNDS;
        }
        let more = match self.grid {
            None => 0,
            Some(_) if frame.is_still => STILL_ROUNDS,
            Some(grid) => self.owed.clamp(1, most_rounds(&grid)),
        };
        self.owed = self.owed.saturating_sub(more);
        // Only the first rounds and the place among the sets matter.
        let done = if done >= SETS {
            SETS + done % SETS
        } else {
            done
        };
        self.rounds = [done, done + more];
    }

    /// Group 0 of what the frame draws, with all that was found.
    pub fn scene(&self) -> &wgpu::BindGroup {
        &self.sides[(self.rounds[1] % 2) as usize].scene
    }

    /// The rounds of this picture, in the parts to send to the GPU one at a time. A
    /// frame of a window has no more than one.
    pub fn parts(&self) -> impl Iterator<Item = Range<u32>> + use<> {
        let [first, end] = self.rounds;
        let most = self.grid.as_ref().map_or(1, most_rounds);
        (first..end)
            .step_by(most as usize)
            .map(move |start| start..end.min(start + most))
    }

    /// Adds some rounds. `world` is group 2 of `rays.wgsl`.
    pub fn build<'f>(
        &'f self,
        graph: &mut Graph<'f>,
        pipelines: &'f RayPipelines,
        world: &'f wgpu::BindGroup,
        rounds: Range<u32>,
    ) {
        let pipelines = &pipelines.probes;
        for round in rounds {
            let last = &self.sides[(round % 2) as usize].scene;
            let next = &self.sides[((round + 1) % 2) as usize];
            let set = (round % SETS) as usize;
            // See `Round` in the shader.
            let number = if round < SETS {
                round
            } else {
                SETS + round % SETS
            };
            let fill = move |encoder: &mut _, pipeline, inputs: [_; 2], target| {
                fill(encoder, pipeline, last, inputs, target, number);
            };
            graph.work("probe rays", move |encoder| {
                let inputs = [None, Some(world)];
                fill(encoder, &pipelines.rays, inputs, &self.found);
            });
            let [light, distances] = &self.sets;
            for (label, sets, [own, all], target) in [
                (
                    "probe light",
                    light,
                    [&pipelines.set_light, &pipelines.light],
                    &next.irradiance,
                ),
                (
                    "probe distances",
                    distances,
                    [&pipelines.set_distances, &pipelines.distances],
                    &next.distances,
                ),
            ] {
                graph.work(label, move |encoder| {
                    let inputs = [Some(&self.found_input), None];
                    fill(encoder, own, inputs, &sets.layers[set]);
                    fill(encoder, all, [Some(&sets.input), None], target);
                });
            }
        }
    }
}

/// How many rounds the GPU may get at once.
fn most_rounds(grid: &Grid) -> u32 {
    (MOST_RAYS / (grid.len().max(1) * SET_RAYS)).max(1)
}

/// Fills a texture with a pass of its own. `inputs` are groups 1 and 2.
fn fill(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    scene: &wgpu::BindGroup,
    inputs: [Option<&wgpu::BindGroup>; 2],
    target: &wgpu::TextureView,
    round: u32,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("probes"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: Default::default(),
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, scene, &[]);
    for (input, group) in inputs.into_iter().zip(1..) {
        if input.is_some() {
            pass.set_bind_group(group, input, &[]);
        }
    }
    pass.draw(0..3, round..round + 1);
}
