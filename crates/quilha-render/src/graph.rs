//! The passes of a frame and the textures they share.
//!
//! Passes run in the order they are declared. From what each one writes and
//! reads, the graph works out what to clear, what to keep and how each texture
//! is used, so adding a pass never means revisiting the others. Work of other
//! kinds takes its place among them.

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
    /// In the order of the `@location` each one has in the shader.
    pub colors: Vec<ColorOutput>,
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

impl ColorOutput {
    /// Starts black.
    pub fn new(target: TextureId) -> Self {
        Self {
            target,
            resolve: None,
            clear: wgpu::Color::BLACK,
        }
    }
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PassOps {
    /// In the order of [`PassSpec::colors`].
    pub colors: Vec<Ops>,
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
    /// A library refused its part of the frame.
    Refused { pass: &'static str },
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
            Self::Refused { pass } => write!(f, "{pass} could not be recorded"),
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
type Record<'f> = Box<dyn FnOnce(&mut wgpu::CommandEncoder) + 'f>;
type Lend<'f> =
    Box<dyn FnOnce(&mut wgpu::CommandEncoder, &Views) -> Option<wgpu::CommandBuffer> + 'f>;

/// What runs in one place of the order.
enum Step<'f> {
    Pass(PassSpec, Draw<'f>),
    Work(&'static str, Record<'f>),
    Lent(PassSpec, Lend<'f>),
}

impl Step<'_> {
    /// `None` for work, which has nothing to do with the textures of the graph.
    fn spec(&self) -> Option<&PassSpec> {
        match self {
            Self::Pass(spec, _) | Self::Lent(spec, _) => Some(spec),
            Self::Work(..) => None,
        }
    }
}

enum Texture<'f> {
    Temporary(TextureSpec),
    Imported {
        label: &'static str,
        view: &'f wgpu::TextureView,
        is_filled: bool,
    },
}

/// One frame. `'f` is how long the drawing code and imported textures live.
#[derive(Default)]
pub(crate) struct Graph<'f> {
    textures: Vec<Texture<'f>>,
    steps: Vec<Step<'f>>,
}

impl<'f> Graph<'f> {
    pub fn texture(&mut self, spec: TextureSpec) -> TextureId {
        self.add(Texture::Temporary(spec))
    }

    /// A texture that outlives the frame, so what is drawn to it is kept.
    pub fn import(&mut self, label: &'static str, view: &'f wgpu::TextureView) -> TextureId {
        self.add(Texture::Imported {
            label,
            view,
            is_filled: false,
        })
    }

    /// Like [`Graph::import`], but holds what an earlier frame drew, so passes
    /// may read it before any writes it, and none clears it.
    pub fn import_filled(&mut self, label: &'static str, view: &'f wgpu::TextureView) -> TextureId {
        self.add(Texture::Imported {
            label,
            view,
            is_filled: true,
        })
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
        self.steps.push(Step::Pass(spec, Box::new(draw)));
    }

    /// Work that is not a render pass, in its place among them. The graph knows
    /// nothing about what it reads and writes.
    pub fn work(
        &mut self,
        label: &'static str,
        record: impl FnOnce(&mut wgpu::CommandEncoder) + 'f,
    ) {
        self.steps.push(Step::Work(label, Box::new(record)));
    }

    /// A pass that a library records in commands of its own, which go to the queue
    /// right after everything before it. `record` may still add to that. It fills
    /// `target`, and `None` from it means that the frame cannot go on.
    pub fn lend(
        &mut self,
        label: &'static str,
        reads: Vec<TextureId>,
        target: TextureId,
        record: impl FnOnce(&mut wgpu::CommandEncoder, &Views) -> Option<wgpu::CommandBuffer> + 'f,
    ) {
        let spec = PassSpec {
            label,
            colors: vec![ColorOutput::new(target)],
            depth: None,
            reads,
        };
        self.steps.push(Step::Lent(spec, Box::new(record)));
    }

    /// The passes, with their places among the steps.
    fn passes(&self) -> impl DoubleEndedIterator<Item = (usize, &PassSpec)> {
        let steps = self.steps.iter().enumerate();
        steps.filter_map(|(index, step)| Some((index, step.spec()?)))
    }

    fn label(&self, id: TextureId) -> &'static str {
        match self.textures[id.0] {
            Texture::Temporary(spec) => spec.label,
            Texture::Imported { label, .. } => label,
        }
    }

    /// Decides the operations of each pass, without touching the GPU. Work has
    /// none.
    pub fn plan(&self) -> Result<Vec<PassOps>, GraphError> {
        let is_filled = |texture: &_| {
            matches!(
                texture,
                Texture::Imported {
                    is_filled: true,
                    ..
                }
            )
        };
        let mut written: Vec<_> = self.textures.iter().map(is_filled).collect();
        let mut plan = Vec::new();
        for (index, pass) in self.passes() {
            for &read in &pass.reads {
                let (label, texture) = (pass.label, self.label(read));
                if writes(pass).any(|id| id == read) {
                    return Err(GraphError::ReadWhileWritten {
                        pass: label,
                        texture,
                    });
                }
                if !written[read.0] {
                    return Err(GraphError::ReadBeforeWrite {
                        pass: label,
                        texture,
                    });
                }
            }
            let ops = |id: TextureId| Ops {
                clear: !written[id.0],
                keep: self.is_needed_after(index, id),
            };
            plan.push(PassOps {
                colors: pass.colors.iter().map(|color| ops(color.target)).collect(),
                depth: pass.depth.map(ops),
            });
            for id in writes(pass) {
                written[id.0] = true;
            }
        }
        Ok(plan)
    }

    fn is_needed_after(&self, step: usize, id: TextureId) -> bool {
        matches!(self.textures[id.0], Texture::Imported { .. })
            || self
                .passes()
                .rev()
                .take_while(|&(later, _)| later > step)
                .any(|(_, pass)| pass.reads.contains(&id) || writes(pass).any(|w| w == id))
    }

    fn usage(&self, id: TextureId) -> wgpu::TextureUsages {
        let read = self.passes().any(|(_, pass)| pass.reads.contains(&id));
        if read {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        }
    }

    /// Records every step, measuring them if there is a `profiler`. Returns the
    /// commands in order, to go to the queue in a single submission.
    pub fn execute(
        self,
        gpu: &Gpu,
        pool: &mut TexturePool,
        mut profiler: Option<&mut Profiler>,
    ) -> Result<Vec<wgpu::CommandBuffer>, GraphError> {
        let new_encoder = || gpu.device.create_command_encoder(&Default::default());
        let mut encoder = new_encoder();
        let mut finished = Vec::new();
        let mut plan = self.plan()?.into_iter();
        let views = self
            .textures
            .iter()
            .enumerate()
            .map(|(index, texture)| match texture {
                Texture::Temporary(spec) => {
                    pool.take(&gpu.device, *spec, self.usage(TextureId(index)))
                }
                Texture::Imported { view, .. } => (*view).clone(),
            });
        let views = Views(views.collect());
        pool.end_frame();

        if let Some(profiler) = &mut profiler {
            profiler.begin(&gpu.device, self.steps.len());
        }
        for step in self.steps {
            let start = profiler.as_ref().map(|_| Instant::now());
            let (pass, draw) = match step {
                Step::Pass(pass, draw) => (pass, draw),
                Step::Work(label, record) => {
                    if let Some(profiler) = &profiler {
                        profiler.start_work(&mut encoder);
                    }
                    record(&mut encoder);
                    if let Some((profiler, start)) = profiler.as_mut().zip(start) {
                        profiler.end_work(&mut encoder, label, start);
                    }
                    continue;
                }
                Step::Lent(PassSpec { label, .. }, record) => {
                    // It has operations too, but the library decides them.
                    plan.next();
                    if let Some(profiler) = &profiler {
                        profiler.start_work(&mut encoder);
                    }
                    let refused = GraphError::Refused { pass: label };
                    let lent = record(&mut encoder, &views).ok_or(refused)?;
                    let before = std::mem::replace(&mut encoder, new_encoder());
                    finished.extend([before.finish(), lent]);
                    if let Some((profiler, start)) = profiler.as_mut().zip(start) {
                        profiler.end_work(&mut encoder, label, start);
                    }
                    continue;
                }
            };
            let Some(ops) = plan.next() else { continue };
            let colors: Vec<_> = pass
                .colors
                .iter()
                .zip(ops.colors)
                .map(|(color, ops)| {
                    Some(wgpu::RenderPassColorAttachment {
                        view: views.get(color.target),
                        depth_slice: None,
                        resolve_target: color.resolve.map(|id| views.get(id)),
                        ops: ops.with(color.clear),
                    })
                })
                .collect();
            let depth = pass.depth.zip(ops.depth).map(|(depth, ops)| {
                wgpu::RenderPassDepthStencilAttachment {
                    view: views.get(depth),
                    depth_ops: Some(ops.with(0.0)),
                    stencil_ops: None,
                }
            });
            let mut recorded = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(pass.label),
                color_attachments: &colors,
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
            profiler.finish(&mut encoder);
        }
        finished.push(encoder.finish());
        Ok(finished)
    }
}

fn writes(pass: &PassSpec) -> impl Iterator<Item = TextureId> {
    pass.colors
        .iter()
        .flat_map(|color| [Some(color.target), color.resolve])
        .chain([pass.depth])
        .flatten()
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
        colors: &[(TextureId, Option<TextureId>)],
        depth: Option<TextureId>,
        reads: &[TextureId],
    ) {
        let spec = PassSpec {
            label,
            colors: colors
                .iter()
                .map(|&(target, resolve)| ColorOutput {
                    target,
                    resolve,
                    clear: wgpu::Color::BLACK,
                })
                .collect(),
            depth,
            reads: reads.to_vec(),
        };
        graph.pass(spec, |_, _| {});
    }

    const fn ops(clear: bool, keep: bool) -> Ops {
        Ops { clear, keep }
    }

    #[test]
    fn plan_clears_first_and_keeps_only_what_is_needed() {
        let mut graph = Graph::default();
        let [color, depth, resolved, last, extra] =
            ["color", "depth", "resolved", "last", "extra"].map(|label| texture(&mut graph, label));
        pass(&mut graph, "depth", &[], Some(depth), &[]);
        pass(
            &mut graph,
            "first",
            &[(extra, None), (color, None)],
            Some(depth),
            &[],
        );
        graph.work("between", |_| {});
        pass(&mut graph, "second", &[(color, Some(resolved))], None, &[]);
        pass(&mut graph, "last", &[(last, None)], None, &[resolved]);
        let plan: Vec<_> = graph
            .plan()
            .unwrap()
            .into_iter()
            .map(|pass| (pass.colors, pass.depth))
            .collect();
        let expected = [
            (vec![], Some(ops(true, true))),
            // Color goes on to the next pass; no one uses the others again.
            (
                vec![ops(true, false), ops(true, true)],
                Some(ops(false, false)),
            ),
            // Only its average is read.
            (vec![ops(false, false)], None),
            (vec![ops(true, false)], None),
        ];
        assert_eq!(plan, expected);

        let sampled = [color, depth, resolved, last, extra].map(|id| {
            graph
                .usage(id)
                .contains(wgpu::TextureUsages::TEXTURE_BINDING)
        });
        assert_eq!(sampled, [false, false, true, false, false]);
    }

    /// Needs a view, so it needs a GPU.
    #[test]
    fn filled_textures_are_read_first_and_never_cleared() {
        let gpu = match Gpu::headless() {
            Ok(gpu) => gpu,
            Err(error) if std::env::var("QUILHA_REQUIRE_GPU").is_ok_and(|value| value == "1") => {
                panic!("{error}")
            }
            Err(error) => return eprintln!("SKIPPED: {error}"),
        };
        let spec = TextureSpec {
            label: "history",
            size: (1, 1),
            format: wgpu::TextureFormat::Rgba8Unorm,
            samples: 1,
        };
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let view = TexturePool::default().take(&gpu.device, spec, usage);
        let mut graph = Graph::default();
        let filled = graph.import_filled("history", &view);
        let empty = graph.import("target", &view);
        pass(&mut graph, "reader", &[(empty, None)], None, &[filled]);
        pass(&mut graph, "writer", &[(filled, None)], None, &[]);
        let plan: Vec<_> = graph
            .plan()
            .unwrap()
            .into_iter()
            .map(|pass| pass.colors)
            .collect();
        assert_eq!(plan, [[ops(true, true)], [ops(false, true)]]);
    }

    #[test]
    fn plan_refuses_impossible_reads() {
        let mut graph = Graph::default();
        let [a, b] = ["a", "b"].map(|label| texture(&mut graph, label));
        pass(&mut graph, "reader", &[(b, None)], None, &[a]);
        pass(&mut graph, "writer", &[(a, None)], None, &[]);
        let error = GraphError::ReadBeforeWrite {
            pass: "reader",
            texture: "a",
        };
        assert_eq!(graph.plan(), Err(error));

        let mut graph = Graph::default();
        let a = texture(&mut graph, "a");
        pass(&mut graph, "writer", &[(a, None)], None, &[]);
        pass(&mut graph, "both", &[(a, None)], None, &[a]);
        let error = GraphError::ReadWhileWritten {
            pass: "both",
            texture: "a",
        };
        assert_eq!(graph.plan(), Err(error));
    }
}
