use glam::Mat4;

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
/// Normals packed in two numbers, and the roughness.
pub(crate) const NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(crate) const MOTION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// Of the triangle. Scenes are smoothed by joining many pictures.
pub(crate) const SAMPLES: u32 = 4;

/// What shaders receive from the renderer. Buffer sizes are declared, so a
/// shader that expects more data fails when built instead of when drawing.
pub(crate) struct Layouts {
    pub scene: wgpu::BindGroupLayout,
    pub material: wgpu::BindGroupLayout,
    /// What a light sees and the instances.
    pub shadow: wgpu::BindGroupLayout,
    /// The new picture, the history, what tells where to read it, and how.
    pub temporal: wgpu::BindGroupLayout,
    pub tonemap: wgpu::BindGroupLayout,
    pub globals: wgpu::BindGroupLayout,
    empty_pipeline: wgpu::PipelineLayout,
    scene_pipeline: wgpu::PipelineLayout,
    temporal_pipeline: wgpu::PipelineLayout,
    tonemap_pipeline: wgpu::PipelineLayout,
    shadow_pipeline: wgpu::PipelineLayout,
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
        let shadow_maps = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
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
                fragment(7, shadow_maps),
                fragment(8, shadow_maps),
                fragment(
                    9,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                ),
            ],
        });
        let shadow = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow map"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        // One view per light, all in the same buffer.
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(size_of::<Mat4>() as u64),
                    },
                    count: None,
                },
                entry(
                    1,
                    wgpu::BufferBindingType::Storage { read_only: true },
                    size_of::<Instance>(),
                ),
            ],
        });
        let globals = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[entry(
                0,
                wgpu::BufferBindingType::Uniform,
                size_of::<Globals>(),
            )],
        });
        let material = create_material_layout(device);
        let tonemap = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tonemap"),
            entries: &[fragment(0, texture_binding())],
        });
        let temporal = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("temporal"),
            entries: &[
                fragment(0, texture_binding()),
                fragment(1, texture_binding()),
                fragment(
                    2,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                fragment(3, texture_binding()),
                fragment(
                    4,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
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
            shadow_pipeline: pipeline_layout(&[Some(&shadow), Some(&material)]),
            temporal_pipeline: pipeline_layout(&[Some(&globals), Some(&temporal)]),
            tonemap_pipeline: pipeline_layout(&[Some(&tonemap)]),
            environment_pipeline: pipeline_layout(&[Some(&globals)]),
            scene,
            shadow,
            material,
            temporal,
            tonemap,
            globals,
        }
    }
}

/// What a pipeline does with the depth texture of its pass.
#[derive(Clone, Copy)]
struct DepthUse {
    bias: wgpu::DepthBiasState,
    compare: wgpu::CompareFunction,
    write: bool,
}

impl DepthUse {
    /// Keeps what is closest to the camera.
    const CLOSEST: Self = Self {
        bias: wgpu::DepthBiasState {
            constant: 0,
            slope_scale: 0.0,
            clamp: 0.0,
        },
        compare: wgpu::CompareFunction::GreaterEqual,
        write: true,
    };
    /// Draws only what [`DepthUse::CLOSEST`] left.
    const EQUAL: Self = Self {
        compare: wgpu::CompareFunction::Equal,
        write: false,
        ..Self::CLOSEST
    };
}

/// Pushes slopes away from the light by what they change in a texel, so they do
/// not shade themselves. `NORMAL_OFFSET` in `shadows.wgsl` does the rest.
const SHADOW_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: 0,
    slope_scale: -1.5,
    clamp: 0.0,
};

/// How the triangles of a mesh are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Faces {
    /// The transform mirrors the mesh, which reverses its winding.
    pub mirrored: bool,
    pub double_sided: bool,
}

impl Faces {
    fn index(self) -> usize {
        usize::from(self.mirrored) + 2 * usize::from(self.double_sided)
    }
}

pub(crate) struct Pipelines {
    pub triangle: wgpu::RenderPipeline,
    pub sky: wgpu::RenderPipeline,
    pub sky_prepass: wgpu::RenderPipeline,
    pub temporal: wgpu::RenderPipeline,
    pub tonemap: wgpu::RenderPipeline,
    pub brdf_table: wgpu::RenderPipeline,
    pub sky_table: wgpu::RenderPipeline,
    /// These two are indexed by [`Faces`].
    meshes: [wgpu::RenderPipeline; 4],
    mesh_prepass: [wgpu::RenderPipeline; 4],
    /// For shadow maps, without and with holes.
    pub shadow: wgpu::RenderPipeline,
    pub shadow_cutout: wgpu::RenderPipeline,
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
        let shadow_map = sources.shadow_map().compile(device);
        let temporal = sources.temporal().compile(device);
        let tonemap = sources.tonemap().compile(device);
        let environment = sources.environment().compile(device);
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
        };
        let buffers = [Some(vertex_layout)];
        // Draws surfaces, and what they are like for the effects.
        let lit = (DepthUse::EQUAL, &[HDR_FORMAT][..]);
        let prepass = (DepthUse::CLOSEST, &[NORMAL_FORMAT, MOTION_FORMAT][..]);
        let mesh = |label, entry, (depth, formats), mirrored, double_sided: bool| {
            PipelineSpec {
                label,
                layout: &layouts.scene_pipeline,
                shader: &scene,
                entries: ("vs_main", Some(entry)),
                buffers: &buffers,
                primitive: wgpu::PrimitiveState {
                    front_face: if mirrored {
                        wgpu::FrontFace::Cw
                    } else {
                        wgpu::FrontFace::Ccw
                    },
                    cull_mode: (!double_sided).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth: Some(depth),
                samples: 1,
                formats,
            }
            .build(device)
        };
        let meshes = |label, entry, output| {
            [(false, false), (true, false), (false, true), (true, true)]
                .map(|(mirrored, double_sided)| mesh(label, entry, output, mirrored, double_sided))
        };
        // Triangles made by the vertex shader alone.
        let generated = PipelineSpec {
            label: "triangle",
            layout: &layouts.empty_pipeline,
            shader: &triangle,
            entries: ("vs_main", Some("fs_main")),
            buffers: &[],
            primitive: Default::default(),
            depth: None,
            samples: SAMPLES,
            formats: &[format],
        };
        let table = |label, fragment_entry, format: wgpu::TextureFormat| {
            PipelineSpec {
                label,
                layout: &layouts.environment_pipeline,
                shader: &environment,
                entries: ("vs_main", Some(fragment_entry)),
                samples: 1,
                formats: &[format],
                ..generated
            }
            .build(device)
        };
        let shadow = |label, fragment_entry| {
            PipelineSpec {
                label,
                layout: &layouts.shadow_pipeline,
                shader: &shadow_map,
                entries: ("vs_main", fragment_entry),
                buffers: &buffers,
                // Both sides of the triangles cast shadows.
                primitive: Default::default(),
                depth: Some(DepthUse {
                    bias: SHADOW_BIAS,
                    ..DepthUse::CLOSEST
                }),
                samples: 1,
                formats: &[],
            }
            .build(device)
        };
        let sky = |label, entry, (depth, formats)| {
            PipelineSpec {
                label,
                layout: &layouts.scene_pipeline,
                shader: &scene,
                entries: ("vs_sky", Some(entry)),
                depth: Some(depth),
                samples: 1,
                formats,
                ..generated
            }
            .build(device)
        };
        Self {
            shadow: shadow("shadows", None),
            shadow_cutout: shadow("shadows with holes", Some("fs_cutout")),
            brdf_table: table("brdf table", "fs_brdf", BRDF_FORMAT),
            sky_table: table("sky light", "fs_sky_light", SKY_FORMAT),
            triangle: generated.build(device),
            sky: sky("sky", "fs_sky", lit),
            sky_prepass: sky("sky prepass", "fs_sky_prepass", prepass),
            temporal: PipelineSpec {
                label: "temporal",
                layout: &layouts.temporal_pipeline,
                shader: &temporal,
                samples: 1,
                formats: &[HDR_FORMAT],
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
            meshes: meshes("meshes", "fs_main", lit),
            mesh_prepass: meshes("mesh prepass", "fs_prepass", prepass),
        }
    }

    pub fn mesh(&self, faces: Faces) -> &wgpu::RenderPipeline {
        &self.meshes[faces.index()]
    }

    pub fn mesh_prepass(&self, faces: Faces) -> &wgpu::RenderPipeline {
        &self.mesh_prepass[faces.index()]
    }
}

#[derive(Clone, Copy)]
struct PipelineSpec<'a> {
    label: &'a str,
    layout: &'a wgpu::PipelineLayout,
    shader: &'a wgpu::ShaderModule,
    /// Names of the vertex and fragment functions.
    entries: (&'a str, Option<&'a str>),
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    primitive: wgpu::PrimitiveState,
    /// `None` without a depth texture.
    depth: Option<DepthUse>,
    samples: u32,
    /// Of each color texture.
    formats: &'a [wgpu::TextureFormat],
}

impl PipelineSpec<'_> {
    fn build(&self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let targets: Vec<_> = self
            .formats
            .iter()
            .map(|&format| Some(format.into()))
            .collect();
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
            depth_stencil: self.depth.map(|depth| wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(depth.write),
                depth_compare: Some(depth.compare),
                stencil: Default::default(),
                bias: depth.bias,
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                ..Default::default()
            },
            fragment: self.entries.1.map(|entry| wgpu::FragmentState {
                module: self.shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}
