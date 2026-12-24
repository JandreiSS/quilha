//! The passes of a frame and the textures they share.
//!
//! Passes run in the order they are declared. From what each one writes and
//! reads, the graph works out what to clear, what to keep and how each texture
//! is used, so adding a pass never means revisiting the others.

use std::fmt;
use std::time::Instant;

use crate::Gpu;
use crate::offscreen::extent;
use crate::profiler::Profiler;

/// A texture of one [`Graph`]. Means nothing in another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextureId(usize);

/// A texture that only exists during the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextureSpec {
    pub label: &'static str,
    pub size: (u32, u32),
    pub format: wgpu::TextureFormat,
    pub samples: u32,
}

pub(crate) struct PassSpec {
    pub label: &'static str,
    pub color: Option<ColorOutput>,
    /// Cleared to 0, the farthest depth.
    pub depth: Option<TextureId>,
    /// Textures the shaders sample.
    pub reads: Vec<TextureId>,
}

pub(crate) struct ColorOutput {
    pub target: TextureId,
    /// Receives the average of the samples of `target`.
    pub resolve: Option<TextureId>,
    /// Used only if no earlier pass wrote to `target`.
    pub clear: wgpu::Color,
}

/// What happens to an attachment around a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ops {
    /// Starts empty instead of with what earlier passes drew.
    pub clear: bool,
    /// Someone needs the result later.
    pub keep: bool,
}

impl Ops {
    fn with<V>(self, clear: V) -> wgpu::Operations<V> {
        wgpu::Operations {
            load: if self.clear {
                wgpu::LoadOp::Clear(clear)
            } else {
                wgpu::LoadOp::Load
            },
            store: if self.keep {
                wgpu::StoreOp::Store
            } else {
                wgpu::StoreOp::Discard
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PassOps {
    pub color: Option<Ops>,
    pub depth: Option<Ops>,
}

/// A mistake in how the renderer declared its passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GraphError {
    ReadBeforeWrite {
        pass: &'static str,
        texture: &'static str,
    },
    ReadWhileWritten {
        pass: &'static str,
        texture: &'static str,
    },
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadBeforeWrite { pass, texture } => {
                write!(f, "pass {pass} reads {texture} before any pass writes it")
            }
            Self::ReadWhileWritten { pass, texture } => {
                write!(f, "pass {pass} reads and writes {texture} at once")
            }
        }
    }
}

/// The views of a graph's textures while it runs.
pub(crate) struct Views(Vec<wgpu::TextureView>);

impl Views {
    pub fn get(&self, id: TextureId) -> &wgpu::TextureView {
        &self.0[id.0]
    }
}

type Draw<'f> = Box<dyn FnOnce(&mut wgpu::RenderPass<'_>, &Views) + 'f>;

enum Texture<'f> {
    Temporary(TextureSpec),
    Imported(&'static str, &'f wgpu::TextureView),
}

/// One frame. `'f` is how long the drawing code and imported textures live.
#[derive(Default)]
pub(crate) struct Graph<'f> {
    textures: Vec<Texture<'f>>,
    passes: Vec<(PassSpec, Draw<'f>)>,
}

impl<'f> Graph<'f> {
    pub fn texture(&mut self, spec: TextureSpec) -> TextureId {
        self.add(Texture::Temporary(spec))
    }

    /// A texture that outlives the frame, so what is drawn to it is kept.
    pub fn import(&mut self, label: &'static str, view: &'f wgpu::TextureView) -> TextureId {
        self.add(Texture::Imported(label, view))
    }

    fn add(&mut self, texture: Texture<'f>) -> TextureId {
        self.textures.push(texture);
        TextureId(self.textures.len() - 1)
    }

    pub fn pass(
        &mut self,
        spec: PassSpec,
        draw: impl FnOnce(&mut wgpu::RenderPass<'_>, &Views) + 'f,
    ) {
        self.passes.push((spec, Box::new(draw)));
    }

    fn label(&self, id: TextureId) -> &'static str {
        match self.textures[id.0] {
            Texture::Temporary(spec) => spec.label,
            Texture::Imported(label, _) => label,
        }
    }

    /// Decides the operations of each pass, without touching the GPU.
    pub fn plan(&self) -> Result<Vec<PassOps>, GraphError> {
        let mut written = vec![false; self.textures.len()];
        let mut plan = Vec::with_capacity(self.passes.len());
        for (index, (pass, _)) in self.passes.iter().enumerate() {
            for &read in &pass.reads {
                let (pass, texture) = (pass.label, self.label(read));
                if self.writes(index).any(|id| id == read) {
                    return Err(GraphError::ReadWhileWritten { pass, texture });
                }
                if !written[read.0] {
                    return Err(GraphError::ReadBeforeWrite { pass, texture });
                }
            }
            let ops = |id: TextureId| Ops {
                clear: !written[id.0],
                keep: self.is_needed_after(index, id),
            };
            plan.push(PassOps {
                color: pass.color.as_ref().map(|color| ops(color.target)),
                depth: pass.depth.map(ops),
            });
            for id in self.writes(index) {
                written[id.0] = true;
            }
        }
        Ok(plan)
    }

    fn writes(&self, pass: usize) -> impl Iterator<Item = TextureId> {
        let (pass, _) = &self.passes[pass];
        let color = pass.color.as_ref();
        [
            color.map(|color| color.target),
            color.and_then(|color| color.resolve),
            pass.depth,
        ]
        .into_iter()
        .flatten()
    }

    fn is_needed_after(&self, pass: usize, id: TextureId) -> bool {
        matches!(self.textures[id.0], Texture::Imported(..))
            || (pass + 1..self.passes.len()).any(|later| {
                self.passes[later].0.reads.contains(&id) || self.writes(later).any(|w| w == id)
            })
    }

    fn usage(&self, id: TextureId) -> wgpu::TextureUsages {
        let read = self.passes.iter().any(|(pass, _)| pass.reads.contains(&id));
        if read {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        }
    }

    /// Records every pass in `encoder`, measuring them if there is a `profiler`.
    pub fn execute(
        self,
        gpu: &Gpu,
        pool: &mut TexturePool,
        mut profiler: Option<&mut Profiler>,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), GraphError> {
        let plan = self.plan()?;
        let views = self
            .textures
            .iter()
            .enumerate()
            .map(|(index, texture)| match texture {
                Texture::Temporary(spec) => {
                    pool.take(&gpu.device, *spec, self.usage(TextureId(index)))
                }
                Texture::Imported(_, view) => (*view).clone(),
            });
        let views = Views(views.collect());
        pool.end_frame();

        if let Some(profiler) = &mut profiler {
            profiler.begin(&gpu.device, self.passes.len());
        }
        for ((pass, draw), ops) in self.passes.into_iter().zip(plan) {
            let start = profiler.as_ref().map(|_| Instant::now());
            let color =
                pass.color
                    .zip(ops.color)
                    .map(|(color, ops)| wgpu::RenderPassColorAttachment {
                        view: views.get(color.target),
                        depth_slice: None,
                        resolve_target: color.resolve.map(|id| views.get(id)),
                        ops: ops.with(color.clear),
                    });
            let depth = pass.depth.zip(ops.depth).map(|(depth, ops)| {
                wgpu::RenderPassDepthStencilAttachment {
                    view: views.get(depth),
                    depth_ops: Some(ops.with(0.0)),
                    stencil_ops: None,
                }
            });
            let mut recorded = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(pass.label),
                color_attachments: color.map(Some).as_slice(),
                depth_stencil_attachment: depth,
                timestamp_writes: profiler.as_ref().and_then(|profiler| profiler.next_pass()),
                ..Default::default()
            });
            draw(&mut recorded, &views);
            drop(recorded);
            if let Some((profiler, start)) = profiler.as_mut().zip(start) {
                profiler.end_pass(pass.label, start);
            }
        }
        if let Some(profiler) = profiler {
            profiler.finish(encoder);
        }
        Ok(())
    }
}

/// Keeps temporary textures from one frame to the next, and only those: what a
/// frame does not use, such as the ones of the previous window size, is freed.
#[derive(Default)]
pub(crate) struct TexturePool {
    entries: Vec<PooledTexture>,
}

struct PooledTexture {
    spec: TextureSpec,
    usage: wgpu::TextureUsages,
    view: wgpu::TextureView,
    in_use: bool,
}

impl TexturePool {
    fn take(
        &mut self,
        device: &wgpu::Device,
        spec: TextureSpec,
        usage: wgpu::TextureUsages,
    ) -> wgpu::TextureView {
        let free = self
            .entries
            .iter_mut()
            .find(|entry| !entry.in_use && entry.spec == spec && entry.usage == usage);
        if let Some(entry) = free {
            entry.in_use = true;
            return entry.view.clone();
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(spec.label),
            size: extent(spec.size.0, spec.size.1),
            mip_level_count: 1,
            sample_count: spec.samples,
            dimension: wgpu::TextureDimension::D2,
            format: spec.format,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        self.entries.push(PooledTexture {
            spec,
            usage,
            view: view.clone(),
            in_use: true,
        });
        view
    }

    fn end_frame(&mut self) {
        self.entries.retain(|entry| entry.in_use);
        for entry in &mut self.entries {
            entry.in_use = false;
        }
    }

    #[cfg(test)]
    pub fn replace_views(&mut self, view: &wgpu::TextureView) {
        for entry in &mut self.entries {
            entry.view = view.clone();
        }
    }

    #[cfg(test)]
    pub fn views(&self) -> Vec<wgpu::TextureView> {
        self.entries
            .iter()
            .map(|entry| entry.view.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture(graph: &mut Graph<'_>, label: &'static str) -> TextureId {
        graph.texture(TextureSpec {
            label,
            size: (1, 1),
            format: wgpu::TextureFormat::Rgba8Unorm,
            samples: 1,
        })
    }

    fn pass(
        graph: &mut Graph<'_>,
        label: &'static str,
        color: Option<(TextureId, Option<TextureId>)>,
        depth: Option<TextureId>,
        reads: &[TextureId],
    ) {
        let spec = PassSpec {
            label,
            color: color.map(|(target, resolve)| ColorOutput {
                target,
                resolve,
                clear: wgpu::Color::BLACK,
            }),
            depth,
            reads: reads.to_vec(),
        };
        graph.pass(spec, |_, _| {});
    }

    const fn ops(clear: bool, keep: bool) -> Option<Ops> {
        Some(Ops { clear, keep })
    }

    #[test]
    fn plan_clears_first_and_keeps_only_what_is_needed() {
        let mut graph = Graph::default();
        let [color, depth, resolved, last] =
            ["color", "depth", "resolved", "last"].map(|label| texture(&mut graph, label));
        pass(&mut graph, "depth", None, Some(depth), &[]);
        pass(&mut graph, "first", Some((color, None)), Some(depth), &[]);
        pass(
            &mut graph,
            "second",
            Some((color, Some(resolved))),
            None,
            &[],
        );
        pass(&mut graph, "last", Some((last, None)), None, &[resolved]);
        let plan: Vec<_> = graph
            .plan()
            .unwrap()
            .into_iter()
            .map(|pass| (pass.color, pass.depth))
            .collect();
        let expected = [
            (None, ops(true, true)),
            // Color goes on to the next pass; no one uses the depth again.
            (ops(true, true), ops(false, false)),
            // Only its average is read.
            (ops(false, false), None),
            (ops(true, false), None),
        ];
        assert_eq!(plan, expected);

        let sampled = [color, depth, resolved, last].map(|id| {
            graph
                .usage(id)
                .contains(wgpu::TextureUsages::TEXTURE_BINDING)
        });
        assert_eq!(sampled, [false, false, true, false]);
    }

    #[test]
    fn plan_refuses_impossible_reads() {
        let mut graph = Graph::default();
        let [a, b] = ["a", "b"].map(|label| texture(&mut graph, label));
        pass(&mut graph, "reader", Some((b, None)), None, &[a]);
        pass(&mut graph, "writer", Some((a, None)), None, &[]);
        let error = GraphError::ReadBeforeWrite {
            pass: "reader",
            texture: "a",
        };
        assert_eq!(graph.plan(), Err(error));

        let mut graph = Graph::default();
        let a = texture(&mut graph, "a");
        pass(&mut graph, "writer", Some((a, None)), None, &[]);
        pass(&mut graph, "both", Some((a, None)), None, &[a]);
        let error = GraphError::ReadWhileWritten {
            pass: "both",
            texture: "a",
        };
        assert_eq!(graph.plan(), Err(error));
    }
}
