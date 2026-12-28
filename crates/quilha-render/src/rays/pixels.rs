//! Rays that leave the surfaces of the picture itself, a few per pixel, and what
//! joins them over the pixels around and the pictures before.

use super::pipelines::RayPipelines;
use crate::Gpu;
use crate::baked::create_texture;
use crate::graph::{ColorOutput, Graph, PassSpec, TextureId, TextureSpec};
use crate::offscreen::extent;
use crate::pipelines::{HDR_FORMAT, Layouts, filling_pipeline};
use crate::shaders::ShaderSources;
use crate::texture::texture_binding;

const DISTANCE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

/// The pipelines of `ray_mirror.wgsl`.
pub(crate) struct PixelPipelines {
    mirror: wgpu::RenderPipeline,
    mirror_history: wgpu::RenderPipeline,
}

impl PixelPipelines {
    /// `world` is group 2 of `rays.wgsl`.
    pub fn new(
        device: &wgpu::Device,
        layouts: &Layouts,
        world: &wgpu::BindGroupLayout,
        sources: &ShaderSources,
    ) -> Self {
        let depth = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        // Group 1 has a sampler, the depth and then this many pictures.
        let pipeline = |shader: &_, entry, pictures: usize, traces: bool, formats: &[_]| {
            let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
            let pictures = std::iter::repeat_n(texture_binding(), pictures);
            let entries: Vec<_> = [sampler, depth]
                .into_iter()
                .chain(pictures)
                .zip(0..)
                .map(|(ty, binding)| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty,
                    count: None,
                })
                .collect();
            let inputs = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(entry),
                entries: &entries,
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts: &[Some(&layouts.scene), Some(&inputs), traces.then_some(world)],
                ..Default::default()
            });
            filling_pipeline(device, &layout, shader, ("vs_main", entry), formats)
        };
        let mirror = sources.ray_mirror().compile(device);
        Self {
            mirror: pipeline(
                &mirror,
                "fs_mirror",
                1,
                true,
                &[HDR_FORMAT, DISTANCE_FORMAT],
            ),
            mirror_history: pipeline(&mirror, "fs_mirror_history", 5, false, &[HDR_FORMAT]),
        }
    }
}

/// What the passes keep from one picture of this size to the next. Each pair is
/// what the last one left and what the next one makes, which change places.
pub(super) struct Histories {
    size: (u32, u32),
    mirror: [wgpu::TextureView; 2],
}

impl Histories {
    pub fn new(gpu: &Gpu, size: (u32, u32)) -> Self {
        let texture = |label, (width, height)| {
            let size = extent(width, height);
            let texture = create_texture(&gpu.device, label, size, 1, HDR_FORMAT);
            texture.create_view(&Default::default())
        };
        Self {
            size,
            mirror: [(); 2].map(|()| texture("last reflections", size)),
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// A picture was drawn.
    pub fn advance(&mut self) {
        self.mirror.swap(0, 1);
    }
}

/// What all the passes read.
#[derive(Clone, Copy)]
pub(crate) struct Seen<'f> {
    pub gpu: &'f Gpu,
    pub sampler: &'f wgpu::Sampler,
    /// Group 0 of the scene shaders, with the light of the probes.
    pub scene: &'f wgpu::BindGroup,
    pub size: (u32, u32),
    pub depth: TextureId,
    pub normals: TextureId,
    pub motion: TextureId,
}

/// What [`Seen`] goes with in all the passes.
#[derive(Clone, Copy)]
pub(crate) struct Tracer<'f> {
    pub seen: Seen<'f>,
    /// Group 2 of `rays.wgsl`.
    pub world: &'f wgpu::BindGroup,
    pub pipelines: &'f RayPipelines,
    pub(super) histories: &'f Histories,
}

impl<'f> Tracer<'f> {
    fn pass(
        self,
        graph: &mut Graph<'f>,
        label: &'static str,
        pipeline: &'f wgpu::RenderPipeline,
        inputs: &[TextureId],
        targets: &[TextureId],
    ) {
        let reads = [&[self.seen.depth], inputs].concat();
        let spec = PassSpec {
            label,
            colors: targets.iter().copied().map(ColorOutput::new).collect(),
            depth: None,
            reads: reads.clone(),
        };
        graph.pass(spec, move |pass, views| {
            let Seen { gpu, sampler, .. } = self.seen;
            let textures = reads
                .iter()
                .map(|&id| wgpu::BindingResource::TextureView(views.get(id)));
            let entries: Vec<_> = [wgpu::BindingResource::Sampler(sampler)]
                .into_iter()
                .chain(textures)
                .zip(0..)
                .map(|(resource, binding)| wgpu::BindGroupEntry { binding, resource })
                .collect();
            let inputs = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &pipeline.get_bind_group_layout(1),
                entries: &entries,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, self.seen.scene, &[]);
            pass.set_bind_group(1, &inputs, &[]);
            pass.set_bind_group(2, self.world, &[]);
            pass.draw(0..3, 0..1);
        });
    }

    fn texture(
        self,
        graph: &mut Graph<'f>,
        label: &'static str,
        size: (u32, u32),
        format: wgpu::TextureFormat,
    ) -> TextureId {
        graph.texture(TextureSpec {
            label,
            size,
            format,
            samples: 1,
        })
    }

    /// What each pixel reflects, with how much to trust it in alpha. `blur` gets
    /// the reflections of single rays and joins those of the pixels around.
    pub fn mirror(
        self,
        graph: &mut Graph<'f>,
        blur: impl FnOnce(&mut Graph<'f>, TextureId) -> TextureId,
    ) -> TextureId {
        let Seen {
            size,
            normals,
            motion,
            ..
        } = self.seen;
        let pipelines = &self.pipelines.pixels;
        let noisy = self.texture(graph, "noisy reflections", size, HDR_FORMAT);
        let distances = self.texture(graph, "reflection distances", size, DISTANCE_FORMAT);
        let targets = [noisy, distances];
        self.pass(
            graph,
            "mirror rays",
            &pipelines.mirror,
            &[normals],
            &targets,
        );
        let smooth = blur(graph, noisy);
        let [last, next] = &self.histories.mirror;
        let last = graph.import_filled("last reflections", last);
        let next = graph.import("reflections", next);
        let inputs = [normals, motion, smooth, distances, last];
        let history = &pipelines.mirror_history;
        self.pass(graph, "mirror history", history, &inputs, &[next]);
        next
    }
}
