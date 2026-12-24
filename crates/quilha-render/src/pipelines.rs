use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::material::create_material_layout;
use crate::mesh::Vertex;
use crate::renderer::{Globals, Instance};

pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub(crate) const SAMPLES: u32 = 4;
/// Shortest time between two looks at the shader folder.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// The WGSL files that can be edited while the program runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShaderSources {
    triangle: Cow<'static, str>,
    scene: Cow<'static, str>,
}

impl ShaderSources {
    pub const EMBEDDED: Self = Self {
        triangle: Cow::Borrowed(include_str!("shaders/triangle.wgsl")),
        scene: Cow::Borrowed(include_str!("shaders/scene.wgsl")),
    };

    fn read(folder: &Path) -> Result<Self, String> {
        let file = |name| {
            let path = folder.join(name);
            match std::fs::read_to_string(&path) {
                Ok(text) if text.trim().is_empty() => Err(format!("{} is empty", path.display())),
                Ok(text) => Ok(Cow::Owned(text)),
                Err(error) => Err(format!("could not read {}: {error}", path.display())),
            }
        };
        Ok(Self {
            triangle: file("triangle.wgsl")?,
            scene: file("scene.wgsl")?,
        })
    }
}

/// Notices edits in a folder of shaders. It compares contents, because file
/// times are too coarse and some editors keep them.
pub(crate) struct ShaderWatch {
    folder: PathBuf,
    next_look: Instant,
    /// Result of the last look, valid or not, so each one is tried only once.
    last: Result<ShaderSources, String>,
}

impl ShaderWatch {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            next_look: Instant::now(),
            last: Ok(ShaderSources::EMBEDDED),
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// What the folder has now, if it is different from the last look.
    pub fn changed(&mut self) -> Option<Result<ShaderSources, String>> {
        let now = Instant::now();
        if now < self.next_look {
            return None;
        }
        self.next_look = now + POLL_INTERVAL;
        let current = ShaderSources::read(&self.folder);
        if current == self.last {
            return None;
        }
        self.last = current.clone();
        Some(current)
    }
}

/// What shaders receive from the renderer. Buffer sizes are declared, so a
/// shader that expects more data fails when built instead of when drawing.
pub(crate) struct Layouts {
    pub scene: wgpu::BindGroupLayout,
    pub material: wgpu::BindGroupLayout,
    empty_pipeline: wgpu::PipelineLayout,
    scene_pipeline: wgpu::PipelineLayout,
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty, size: usize| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(size as u64),
            },
            count: None,
        };
        let scene = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform, size_of::<Globals>()),
                entry(
                    1,
                    wgpu::BufferBindingType::Storage { read_only: true },
                    size_of::<Instance>(),
                ),
            ],
        });
        let material = create_material_layout(device);
        let pipeline_layout = |bind_group_layouts: &[_]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts,
                ..Default::default()
            })
        };
        Self {
            empty_pipeline: pipeline_layout(&[]),
            scene_pipeline: pipeline_layout(&[Some(&scene), Some(&material)]),
            scene,
            material,
        }
    }
}

/// How the triangles of a mesh are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Faces {
    /// The transform mirrors the mesh, which reverses its winding.
    pub mirrored: bool,
    pub double_sided: bool,
}

pub(crate) struct Pipelines {
    pub triangle: wgpu::RenderPipeline,
    pub sky: wgpu::RenderPipeline,
    /// Indexed by [`Faces`].
    meshes: [wgpu::RenderPipeline; 4],
}

impl Pipelines {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        layouts: &Layouts,
        sources: &ShaderSources,
    ) -> Self {
        let shader = |label, source: &Cow<'static, str>| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.clone()),
            })
        };
        let triangle = shader("triangle.wgsl", &sources.triangle);
        let scene = shader("scene.wgsl", &sources.scene);
        let one_sided = wgpu::PrimitiveState {
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        };
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
        };
        let mesh = |mirrored, double_sided: bool| {
            create_pipeline(
                device,
                format,
                "meshes",
                &layouts.scene_pipeline,
                &scene,
                ("vs_main", "fs_main"),
                &[Some(vertex_layout.clone())],
                wgpu::PrimitiveState {
                    front_face: if mirrored {
                        wgpu::FrontFace::Cw
                    } else {
                        wgpu::FrontFace::Ccw
                    },
                    cull_mode: (!double_sided).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
            )
        };
        Self {
            triangle: create_pipeline(
                device,
                format,
                "triangle",
                &layouts.empty_pipeline,
                &triangle,
                ("vs_main", "fs_main"),
                &[],
                one_sided,
            ),
            sky: create_pipeline(
                device,
                format,
                "sky",
                &layouts.scene_pipeline,
                &scene,
                ("vs_sky", "fs_sky"),
                &[],
                one_sided,
            ),
            meshes: [
                mesh(false, false),
                mesh(true, false),
                mesh(false, true),
                mesh(true, true),
            ],
        }
    }

    pub fn mesh(&self, faces: Faces) -> &wgpu::RenderPipeline {
        &self.meshes[usize::from(faces.mirrored) + 2 * usize::from(faces.double_sided)]
    }
}

#[expect(clippy::too_many_arguments, reason = "private and called in one place")]
fn create_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    label: &str,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    (vertex_entry, fragment_entry): (&str, &str),
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    primitive: wgpu::PrimitiveState,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex_entry),
            compilation_options: Default::default(),
            buffers,
        },
        primitive,
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: SAMPLES,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}
