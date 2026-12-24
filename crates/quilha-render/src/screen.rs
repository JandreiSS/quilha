//! Passes that work on whole pictures, pixel by pixel.

use crate::Gpu;
use crate::graph::{ColorOutput, Graph, PassSpec, TextureId};

/// What all of them share.
#[derive(Clone, Copy)]
pub(crate) struct Screen<'f> {
    pub gpu: &'f Gpu,
    pub globals: &'f wgpu::BindGroup,
    /// Linear, and repeats the edges outside the picture.
    pub sampler: &'f wgpu::Sampler,
}

impl<'f> Screen<'f> {
    /// Adds a pass that fills `target`. In the shader, group 1 has the sampler
    /// and then the `inputs`.
    pub fn pass(
        self,
        graph: &mut Graph<'f>,
        label: &'static str,
        pipeline: &'f wgpu::RenderPipeline,
        inputs: &[TextureId],
        target: TextureId,
    ) {
        let reads = inputs.to_vec();
        let spec = PassSpec {
            label,
            colors: vec![ColorOutput::new(target)],
            depth: None,
            reads: reads.clone(),
        };
        graph.pass(spec, move |pass, views| {
            let textures: Vec<_> = reads.iter().map(|&id| views.get(id)).collect();
            self.bind(pass, label, pipeline, &textures);
            pass.draw(0..3, 0..1);
        });
    }

    /// Sets a pipeline and all that it reads.
    pub fn bind(
        self,
        pass: &mut wgpu::RenderPass<'_>,
        label: &str,
        pipeline: &wgpu::RenderPipeline,
        inputs: &[&wgpu::TextureView],
    ) {
        let textures = inputs
            .iter()
            .map(|view| wgpu::BindingResource::TextureView(view));
        let entries: Vec<_> = [wgpu::BindingResource::Sampler(self.sampler)]
            .into_iter()
            .chain(textures)
            .zip(0..)
            .map(|(resource, binding)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        let inputs = self
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &pipeline.get_bind_group_layout(1),
                entries: &entries,
            });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, self.globals, &[]);
        pass.set_bind_group(1, &inputs, &[]);
    }
}
