//! Pictures lit by whole paths of light, to measure the faster ways against. See
//! `paths.wgsl`.

use glam::{Mat4, Vec3};

use super::pipelines::SUM_FORMAT;
use crate::Gpu;
use crate::baked::{Atlas, Baked, BakedUniform, Grid, create_texture, reflections};
use crate::graph::{ColorOutput, Graph, PassSpec, TextureId};
use crate::offscreen::extent;
use crate::pipelines::{HDR_FORMAT, Layouts, TracedMeshes, filling_pipeline};
use crate::shaders::ShaderSources;

/// Pixels times paths of a single submission. The driver gives up on those that
/// take seconds, and the rest of the computer waits for each.
const MOST_WORK: u32 = 1 << 24;
const MOST_PATHS: u32 = 64;

/// Apart from [`RayPipelines`](super::pipelines::RayPipelines), as few ever need
/// them.
pub(crate) struct PathPipelines {
    /// The meshes and the sky of a picture.
    pub meshes: TracedMeshes,
    pub sky: wgpu::RenderPipeline,
    add: wgpu::RenderPipeline,
    mean: wgpu::RenderPipeline,
    /// Group 1 of the last two.
    inputs: wgpu::BindGroupLayout,
}

impl PathPipelines {
    /// `world` is group 2 of `rays.wgsl`.
    pub fn new(
        device: &wgpu::Device,
        layouts: &Layouts,
        world: &wgpu::BindGroupLayout,
        sources: &ShaderSources,
    ) -> Self {
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let numbers = wgpu::TextureSampleType::Float { filterable: false };
        let inputs = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("paths"),
            entries: &[
                texture(1, wgpu::TextureSampleType::Depth),
                texture(2, numbers),
                texture(3, numbers),
            ],
        });
        let layout = |groups: [&wgpu::BindGroupLayout; 3]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: &groups.map(Some),
                ..Default::default()
            })
        };
        let scene = sources.path_scene().compile(device);
        let sum = sources.path_sum().compile(device);
        let of_scene = layout([&layouts.scene, &layouts.material, world]);
        let of_sum = layout([&layouts.scene, &inputs, world]);
        let fill =
            |entry, format| filling_pipeline(device, &of_sum, &sum, ("vs_main", entry), &[format]);
        Self {
            meshes: TracedMeshes::new(device, &of_scene, &scene, "fs_paths", SUM_FORMAT),
            sky: TracedMeshes::sky(device, &of_scene, &scene, SUM_FORMAT),
            add: fill("fs_add", SUM_FORMAT),
            mean: fill("fs_mean", HDR_FORMAT),
            inputs,
        }
    }
}

/// How many paths of each pixel one picture follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Paths {
    /// Followed in the pictures before.
    pub before: u32,
    pub count: u32,
    /// As `before`, but only of those with the edges in the same place, which
    /// are the ones joined in a plain average.
    pub joined: u32,
    /// No more go to that average.
    pub is_last: bool,
}

/// Splits `samples` paths evenly among `places` of the edges, and those of each
/// among pictures. With each, its place.
pub(crate) fn split(samples: u32, places: u32, size: (u32, u32)) -> Vec<(u32, Paths)> {
    let samples = samples.max(1);
    let pixels = size.0.saturating_mul(size.1).max(1);
    let most = (MOST_WORK / pixels).clamp(1, MOST_PATHS);
    let mut pictures = Vec::new();
    let mut before = 0;
    for place in 0..places.min(samples) {
        let all = samples / places + u32::from(place < samples % places);
        let mut joined = 0;
        while joined < all {
            let count = most.min(all - joined);
            let paths = Paths {
                before,
                count,
                joined,
                is_last: joined + count == all,
            };
            pictures.push((place, paths));
            before += count;
            joined += count;
        }
    }
    pictures
}

/// What a picture made of many needs from one to the next.
pub(crate) struct Reference {
    /// The average so far and the next, which change places.
    sums: [wgpu::TextureView; 2],
    /// Group 0 of the scene shaders, without any light from around: the paths
    /// bring all of it.
    pub scene: wgpu::BindGroup,
}

impl Reference {
    pub fn new(
        gpu: &Gpu,
        size: (u32, u32),
        bind_scene: impl FnOnce(&Baked) -> wgpu::BindGroup,
    ) -> Self {
        let device = &gpu.device;
        let sum = || {
            let size = extent(size.0, size.1);
            let texture = create_texture(device, "average of paths", size, 1, SUM_FORMAT);
            texture.create_view(&Default::default())
        };
        // A black probe for the whole world.
        let grid = Grid {
            transform: Mat4::from_scale(Vec3::splat(1e6)),
            counts: [1; 3],
        };
        let [irradiance, distances] = [Atlas::irradiance(1), Atlas::distances(1)]
            .map(|atlas| atlas.create(device, "darkness"));
        let uniform = BakedUniform::new(Some(&grid), &[]);
        let cubes = reflections(gpu, &[]);
        let dark = Baked::from_textures(gpu, uniform, &irradiance, &distances, &cubes);
        Self {
            sums: [sum(), sum()],
            scene: bind_scene(&dark),
        }
    }

    /// The next picture is added to the one that this one makes.
    pub fn advance(&mut self) {
        self.sums.swap(0, 1);
    }

    /// Adds to the average what `paths` has and, after the last ones, leaves it in
    /// `picture`. `world` is group 2 of `rays.wgsl`.
    pub fn join<'f>(
        &'f self,
        graph: &mut Graph<'f>,
        gpu: &'f Gpu,
        pipelines: &'f PathPipelines,
        world: &'f wgpu::BindGroup,
        [depth, paths, picture]: [TextureId; 3],
        is_last: bool,
    ) {
        let last = graph.import_filled("last average", &self.sums[0]);
        let next = graph.import("average", &self.sums[1]);
        let mut fill = |label, pipeline: &'f wgpu::RenderPipeline, inputs: [TextureId; 3], to| {
            let spec = PassSpec {
                label,
                colors: vec![ColorOutput::new(to)],
                depth: None,
                reads: inputs.to_vec(),
            };
            graph.pass(spec, move |pass, views| {
                let entries = [0, 1, 2].map(|index| wgpu::BindGroupEntry {
                    binding: index as u32 + 1,
                    resource: wgpu::BindingResource::TextureView(views.get(inputs[index])),
                });
                let inputs = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("paths"),
                    layout: &pipelines.inputs,
                    entries: &entries,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.scene, &[]);
                pass.set_bind_group(1, &inputs, &[]);
                pass.set_bind_group(2, world, &[]);
                pass.draw(0..3, 0..1);
            });
        };
        fill("path sum", &pipelines.add, [depth, paths, last], next);
        if is_last {
            fill("path mean", &pipelines.mean, [depth, paths, next], picture);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_split_evenly() {
        for (samples, size) in [
            (1, (8, 8)),
            (7, (64, 64)),
            (1000, (2560, 1440)),
            (512, (9, 9)),
        ] {
            let pictures = split(samples, 16, size);
            let sum: u32 = pictures.iter().map(|(_, paths)| paths.count).sum();
            assert_eq!(sum, samples);
            let mut before = 0;
            for (_, paths) in &pictures {
                assert_eq!(paths.before, before);
                assert!(paths.count * size.0 * size.1 <= MOST_WORK);
                before += paths.count;
            }
            let ends = pictures.iter().filter(|(_, paths)| paths.is_last).count();
            assert_eq!(ends as u32, samples.min(16));
        }
        assert_eq!(split(0, 16, (4, 4)).len(), 1);
    }
}
