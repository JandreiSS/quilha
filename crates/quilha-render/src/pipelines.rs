use crate::clusters::{CLUSTERS, MAX_LIGHTS, Mask};
use crate::environment::{BRDF_FORMAT, SKY_FORMAT};
use crate::material::create_material_layout;
use crate::mesh::Vertex;
use crate::shaders::ShaderSources;
use crate::texture::texture_binding;
use crate::uniforms::{Globals, GpuLight, Instance};

pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Holds light of any strength until the tone curve.
pub(crate) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(crate) const SAMPLES: u32 = 4;

/// What shaders receive from the renderer. Buffer sizes are declared, so a
/// shader that expects more data fails when built instead of when drawing.
pub(crate) struct Layouts {
    pub scene: wgpu::BindGroupLayout,
    pub material: wgpu::BindGroupLayout,
    pub tonemap: wgpu::BindGroupLayout,
    /// Globals only.
    pub environment: wgpu::BindGroupLayout,
    empty_pipeline: wgpu::PipelineLayout,
    scene_pipeline: wgpu::PipelineLayout,
    tonemap_pipeline: wgpu::PipelineLayout,
    environment_pipeline: wgpu::PipelineLayout,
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
        let fragment = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let storage = |binding, size: usize| {
            fragment(
                binding,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size as u64),
                },
            )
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
                storage(2, size_of::<GpuLight>() * MAX_LIGHTS),
                storage(3, size_of::<Mask>() * CLUSTERS),
                fragment(4, texture_binding()),
                fragment(5, texture_binding()),
                fragment(
                    6,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let environment = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("environment"),
            entries: &[entry(
                0,
                wgpu::BufferBindingType::Uniform,
                size_of::<Globals>(),
            )],
        });
        let material = create_material_layout(device);
        let tonemap = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tonemap"),
            entries: &[fragment(
                0,
                wgpu::BindingType::Texture {
                    // Multisampled textures are read sample by sample.
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: true,
                },
            )],
        });
        let pipeline_layout = |bind_group_layouts: &[_]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts,
                ..Default::default()
            })
        };
        Self {
            empty_pipeline: pipeline_layout(&[]),
            scene_pipeline: pipeline_layout(&[Some(&scene), Some(&material)]),
            tonemap_pipeline: pipeline_layout(&[Some(&tonemap)]),
            environment_pipeline: pipeline_layout(&[Some(&environment)]),
            scene,
            material,
            tonemap,
            environment,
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
    pub tonemap: wgpu::RenderPipeline,
    pub brdf_table: wgpu::RenderPipeline,
    pub sky_table: wgpu::RenderPipeline,
    /// Indexed by [`Faces`].
    meshes: [wgpu::RenderPipeline; 4],
}

impl Pipelines {
    /// `format` is the one of the final image.
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        layouts: &Layouts,
        sources: &ShaderSources,
    ) -> Self {
        let triangle = sources.triangle().compile(device);
        let scene = sources.scene().compile(device);
        let tonemap = sources.tonemap().compile(device);
        let environment = sources.environment().compile(device);
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
        };
        let mesh = |mirrored, double_sided: bool| {
            PipelineSpec {
                label: "meshes",
                layout: &layouts.scene_pipeline,
                shader: &scene,
                entries: ("vs_main", "fs_main"),
                buffers: &[Some(vertex_layout.clone())],
                primitive: wgpu::PrimitiveState {
                    front_face: if mirrored {
                        wgpu::FrontFace::Cw
                    } else {
                        wgpu::FrontFace::Ccw
                    },
                    cull_mode: (!double_sided).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth: true,
                samples: SAMPLES,
                format: HDR_FORMAT,
            }
            .build(device)
        };
        // Triangles made by the vertex shader alone.
        let generated = PipelineSpec {
            label: "triangle",
            layout: &layouts.empty_pipeline,
            shader: &triangle,
            entries: ("vs_main", "fs_main"),
            buffers: &[],
            primitive: Default::default(),
            depth: false,
            samples: SAMPLES,
            format,
        };
        let table = |label, fragment_entry, format| {
            PipelineSpec {
                label,
                layout: &layouts.environment_pipeline,
                shader: &environment,
                entries: ("vs_main", fragment_entry),
                samples: 1,
                format,
                ..generated
            }
            .build(device)
        };
        Self {
            brdf_table: table("brdf table", "fs_brdf", BRDF_FORMAT),
            sky_table: table("sky light", "fs_sky_light", SKY_FORMAT),
            triangle: generated.build(device),
            sky: PipelineSpec {
                label: "sky",
                layout: &layouts.scene_pipeline,
                shader: &scene,
                entries: ("vs_sky", "fs_sky"),
                depth: true,
                format: HDR_FORMAT,
                ..generated
            }
            .build(device),
            tonemap: PipelineSpec {
                label: "tonemap",
                layout: &layouts.tonemap_pipeline,
                shader: &tonemap,
                samples: 1,
                ..generated
            }
            .build(device),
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

#[derive(Clone, Copy)]
struct PipelineSpec<'a> {
    label: &'a str,
    layout: &'a wgpu::PipelineLayout,
    shader: &'a wgpu::ShaderModule,
    /// Names of the vertex and fragment functions.
    entries: (&'a str, &'a str),
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    primitive: wgpu::PrimitiveState,
    /// Whether the pass has a depth texture.
    depth: bool,
    samples: u32,
    format: wgpu::TextureFormat,
}

impl PipelineSpec<'_> {
    fn build(&self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: Some(self.layout),
            vertex: wgpu::VertexState {
                module: self.shader,
                entry_point: Some(self.entries.0),
                compilation_options: Default::default(),
                buffers: self.buffers,
            },
            primitive: self.primitive,
            depth_stencil: self.depth.then(|| wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: self.shader,
                entry_point: Some(self.entries.1),
                compilation_options: Default::default(),
                targets: &[Some(self.format.into())],
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}
