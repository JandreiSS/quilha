use bytemuck::{Pod, Zeroable};
use glam::Mat4;

use crate::baked::{BakedUniform, DISTANCE_FORMAT, IRRADIANCE_FORMAT, REFLECTION_FORMAT};
use crate::clusters::{CLUSTERS, MAX_LIGHTS, Mask};
use crate::environment::{BRDF_FORMAT, SKY_FORMAT};
use crate::material::create_material_layout;
use crate::mesh::{Influence, Vertex};
use crate::overlay::SHAPE_LAYOUT;
use crate::shaders::ShaderSources;
use crate::sprites::SQUARE_LAYOUT;
use crate::texture::texture_binding;
use crate::uniforms::{Globals, GpuLight, Instance};

pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Holds light of any strength until the tone curve.
pub(crate) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Normals packed in two numbers, and the roughness.
pub(crate) const NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(crate) const MOTION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// Part of the light from around that reaches each pixel.
pub(crate) const OCCLUSION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
/// Of the triangle. Scenes are smoothed by joining many pictures.
pub(crate) const SAMPLES: u32 = 4;

/// What shaders receive from the renderer. Buffer sizes are declared, so a
/// shader that expects more data fails when built instead of when drawing.
pub(crate) struct Layouts {
    pub scene: wgpu::BindGroupLayout,
    pub material: wgpu::BindGroupLayout,
    /// What a light sees and the instances.
    pub shadow: wgpu::BindGroupLayout,
    pub globals: wgpu::BindGroupLayout,
    /// What earlier passes found about the light of each pixel.
    pub found: wgpu::BindGroupLayout,
    empty_pipeline: wgpu::PipelineLayout,
    pub scene_pipeline: wgpu::PipelineLayout,
    prepass_pipeline: wgpu::PipelineLayout,
    /// See [`crate::screen::Screen::pass`].
    occlusion_pipeline: wgpu::PipelineLayout,
    occlusion_blur_pipeline: wgpu::PipelineLayout,
    reflections_pipeline: wgpu::PipelineLayout,
    reflections_blur_pipeline: wgpu::PipelineLayout,
    fog_pipeline: wgpu::PipelineLayout,
    fog_blend_pipeline: wgpu::PipelineLayout,
    temporal_pipeline: wgpu::PipelineLayout,
    bloom_down_pipeline: wgpu::PipelineLayout,
    bloom_up_pipeline: wgpu::PipelineLayout,
    tonemap_pipeline: wgpu::PipelineLayout,
    /// The frames of a sprite image and their sampler.
    pub sprite: wgpu::BindGroupLayout,
    sprites_pipeline: wgpu::PipelineLayout,
    overlay_pipeline: wgpu::PipelineLayout,
    shadow_pipeline: wgpu::PipelineLayout,
    /// A [`ProbeTask`], and the colors and depths of the six sides of a probe.
    pub probe: wgpu::BindGroupLayout,
    probe_pipeline: wgpu::PipelineLayout,
    /// A cube map and its sampler.
    pub picture: wgpu::BindGroupLayout,
    picture_pipeline: wgpu::PipelineLayout,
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
        // What bends meshes: `influences` and `joints` of `common.wgsl`.
        let skins =
            [(14, size_of::<Influence>()), (15, size_of::<Mat4>())].map(|(binding, size)| {
                wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::VERTEX,
                    ..storage(binding, size)
                }
            });
        let shadow_maps = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        };
        let cubes = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::CubeArray,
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
                fragment(10, texture_binding()),
                fragment(11, texture_binding()),
                fragment(12, cubes),
                fragment(
                    13,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<BakedUniform>() as u64),
                    },
                ),
                skins[0],
                skins[1],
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
                skins[0],
                skins[1],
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
        let found = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("found"),
            entries: &[0, 1].map(|binding| fragment(binding, texture_binding())),
        });
        let pipeline_layout = |bind_group_layouts: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                bind_group_layouts,
                ..Default::default()
            })
        };
        // The globals, a sampler and textures.
        let screen_with = |shared, label, textures: &[wgpu::BindingType]| {
            let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
            let entries: Vec<_> = [sampler]
                .iter()
                .chain(textures)
                .zip(0..)
                .map(|(ty, binding)| fragment(binding, *ty))
                .collect();
            let inputs = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            });
            pipeline_layout(&[Some(shared), Some(&inputs)])
        };
        let screen = |label, textures: &[_]| screen_with(&globals, label, textures);
        let color = texture_binding();
        let depth = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let sides = |sample_type| wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        };
        let probe = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("probe"),
            entries: &[
                fragment(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<ProbeTask>() as u64),
                    },
                ),
                fragment(
                    1,
                    sides(wgpu::TextureSampleType::Float { filterable: true }),
                ),
                fragment(2, sides(wgpu::TextureSampleType::Depth)),
            ],
        });
        let sprite = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprite image"),
            entries: &[
                fragment(
                    0,
                    sides(wgpu::TextureSampleType::Float { filterable: true }),
                ),
                fragment(
                    1,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let picture = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("picture"),
            entries: &[
                fragment(
                    3,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::Cube,
                        multisampled: false,
                    },
                ),
                fragment(
                    4,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        Self {
            picture_pipeline: pipeline_layout(&[Some(&picture)]),
            picture,
            probe_pipeline: pipeline_layout(&[Some(&probe)]),
            probe,
            empty_pipeline: pipeline_layout(&[]),
            scene_pipeline: pipeline_layout(&[Some(&scene), Some(&material), Some(&found)]),
            prepass_pipeline: pipeline_layout(&[Some(&scene), Some(&material)]),
            shadow_pipeline: pipeline_layout(&[Some(&shadow), Some(&material)]),
            occlusion_pipeline: screen("occlusion", &[depth, color]),
            occlusion_blur_pipeline: screen("occlusion blur", &[depth, color, color]),
            reflections_pipeline: screen("reflections", &[depth, color, color, color, color]),
            reflections_blur_pipeline: screen("reflections blur", &[depth, color, color]),
            fog_pipeline: screen_with(&scene, "fog", &[depth]),
            fog_blend_pipeline: screen("fog blend", &[depth, color]),
            temporal_pipeline: screen("temporal", &[color, color, depth, color]),
            bloom_down_pipeline: screen("bloom down", &[color]),
            bloom_up_pipeline: screen("bloom up", &[color, color]),
            tonemap_pipeline: screen("tonemap", &[color, color]),
            sprites_pipeline: pipeline_layout(&[Some(&sprite)]),
            sprite,
            overlay_pipeline: screen("overlay", &[color]),
            environment_pipeline: pipeline_layout(&[Some(&globals)]),
            scene,
            shadow,
            material,
            globals,
            found,
        }
    }
}

/// Matches `Task` in `probes.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct ProbeTask {
    /// Meters where the pictures start.
    pub near: f32,
    /// The longest distance to keep.
    pub reach: f32,
    pub padding: [f32; 2],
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
    pub occlusion: wgpu::RenderPipeline,
    pub occlusion_blur: wgpu::RenderPipeline,
    pub reflections: wgpu::RenderPipeline,
    pub reflections_blur: wgpu::RenderPipeline,
    pub fog: wgpu::RenderPipeline,
    pub fog_blend: wgpu::RenderPipeline,
    pub temporal: wgpu::RenderPipeline,
    /// In place of `temporal`, for a picture larger than what is drawn.
    pub upscale: wgpu::RenderPipeline,
    pub bloom_down: wgpu::RenderPipeline,
    pub bloom_up: wgpu::RenderPipeline,
    pub tonemap: wgpu::RenderPipeline,
    pub sprites: wgpu::RenderPipeline,
    pub overlay: wgpu::RenderPipeline,
    pub brdf_table: wgpu::RenderPipeline,
    pub sky_table: wgpu::RenderPipeline,
    /// These two are indexed by [`Faces`].
    meshes: [wgpu::RenderPipeline; 4],
    mesh_prepass: [wgpu::RenderPipeline; 4],
    /// For shadow maps, without and with holes.
    pub shadow: wgpu::RenderPipeline,
    pub shadow_cutout: wgpu::RenderPipeline,
    /// For [`BakePipelines`].
    sources: ShaderSources,
}

/// Adds a color to the part of the picture that its alpha leaves.
const OVER: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::SrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::Zero,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

/// The same, for colors that come with how much they hide, 0 for pure light.
const HIDING: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        ..OVER.color
    },
    ..OVER
};

const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<Vertex>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
};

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
        let occlusion = sources.occlusion().compile(device);
        let reflections = sources.reflections().compile(device);
        let fog = sources.fog().compile(device);
        let temporal = sources.temporal().compile(device);
        let bloom = sources.bloom().compile(device);
        let tonemap = sources.tonemap().compile(device);
        let sprites = sources.sprites().compile(device);
        let overlay = sources.overlay().compile(device);
        let environment = sources.environment().compile(device);
        let buffers = [Some(VERTEX_LAYOUT)];
        // Draws surfaces, and what they are like for the effects.
        let lit = (&layouts.scene_pipeline, DepthUse::EQUAL, &[HDR_FORMAT][..]);
        let prepass = (
            &layouts.prepass_pipeline,
            DepthUse::CLOSEST,
            &[NORMAL_FORMAT, MOTION_FORMAT][..],
        );
        let meshes = |label, entry, (layout, depth, formats)| {
            let spec = PipelineSpec {
                label,
                layout,
                shader: &scene,
                entries: ("vs_main", Some(entry)),
                buffers: &buffers,
                primitive: Default::default(),
                depth: Some(depth),
                samples: 1,
                formats,
                blend: None,
            };
            spec.build_for_faces(device)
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
            blend: None,
        };
        let screen = |label, (layout, shader, entry), format: wgpu::TextureFormat| {
            PipelineSpec {
                label,
                layout,
                shader,
                entries: ("vs_main", Some(entry)),
                samples: 1,
                formats: &[format],
                ..generated
            }
            .build(device)
        };
        let table = |label, entry, format| {
            let source = (&layouts.environment_pipeline, &environment, entry);
            screen(label, source, format)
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
                blend: None,
            }
            .build(device)
        };
        let sky = |label, entry, (layout, depth, formats)| {
            PipelineSpec {
                label,
                layout,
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
            occlusion: screen(
                "occlusion",
                (&layouts.occlusion_pipeline, &occlusion, "fs_occlusion"),
                OCCLUSION_FORMAT,
            ),
            occlusion_blur: screen(
                "occlusion blur",
                (&layouts.occlusion_blur_pipeline, &occlusion, "fs_blur"),
                OCCLUSION_FORMAT,
            ),
            reflections: screen(
                "reflections",
                (&layouts.reflections_pipeline, &reflections, "fs_main"),
                HDR_FORMAT,
            ),
            reflections_blur: screen(
                "reflections blur",
                (&layouts.reflections_blur_pipeline, &reflections, "fs_blur"),
                HDR_FORMAT,
            ),
            fog: screen("fog", (&layouts.fog_pipeline, &fog, "fs_fog"), HDR_FORMAT),
            fog_blend: PipelineSpec {
                label: "fog blend",
                layout: &layouts.fog_blend_pipeline,
                shader: &fog,
                entries: ("vs_main", Some("fs_blend")),
                samples: 1,
                formats: &[HDR_FORMAT],
                blend: Some(OVER),
                ..generated
            }
            .build(device),
            temporal: screen(
                "temporal",
                (&layouts.temporal_pipeline, &temporal, "fs_main"),
                HDR_FORMAT,
            ),
            upscale: screen(
                "upscale",
                (&layouts.temporal_pipeline, &temporal, "fs_upscale"),
                HDR_FORMAT,
            ),
            bloom_down: screen(
                "bloom down",
                (&layouts.bloom_down_pipeline, &bloom, "fs_down"),
                HDR_FORMAT,
            ),
            bloom_up: screen(
                "bloom up",
                (&layouts.bloom_up_pipeline, &bloom, "fs_up"),
                HDR_FORMAT,
            ),
            tonemap: screen(
                "tonemap",
                (&layouts.tonemap_pipeline, &tonemap, "fs_main"),
                format,
            ),
            sprites: PipelineSpec {
                label: "sprites",
                layout: &layouts.sprites_pipeline,
                shader: &sprites,
                buffers: &[Some(SQUARE_LAYOUT)],
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                samples: 1,
                blend: Some(HIDING),
                ..generated
            }
            .build(device),
            overlay: PipelineSpec {
                label: "overlay",
                layout: &layouts.overlay_pipeline,
                shader: &overlay,
                buffers: &[Some(SHAPE_LAYOUT)],
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                samples: 1,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                ..generated
            }
            .build(device),
            meshes: meshes("meshes", "fs_main", lit),
            mesh_prepass: meshes("mesh prepass", "fs_prepass", prepass),
            sources: sources.clone(),
        }
    }

    /// What these were made from.
    pub fn sources(&self) -> &ShaderSources {
        &self.sources
    }

    pub fn mesh(&self, faces: Faces) -> &wgpu::RenderPipeline {
        &self.meshes[faces.index()]
    }

    pub fn mesh_prepass(&self, faces: Faces) -> &wgpu::RenderPipeline {
        &self.mesh_prepass[faces.index()]
    }
}

/// Only for baking light, so they are made when that starts.
pub(crate) struct BakePipelines {
    pub sky: wgpu::RenderPipeline,
    pub irradiance: wgpu::RenderPipeline,
    pub distances: wgpu::RenderPipeline,
    pub shrink: wgpu::RenderPipeline,
    pub blur: wgpu::RenderPipeline,
    /// Indexed by [`Faces`].
    meshes: [wgpu::RenderPipeline; 4],
}

impl BakePipelines {
    /// From the shaders in use by `pipelines`.
    pub fn new(device: &wgpu::Device, layouts: &Layouts, pipelines: &Pipelines) -> Self {
        let capture = pipelines.sources.capture().compile(device);
        let probes = pipelines.sources.probes().compile(device);
        let buffers = [Some(VERTEX_LAYOUT)];
        let seen = PipelineSpec {
            label: "seen sky",
            layout: &layouts.prepass_pipeline,
            shader: &capture,
            entries: ("vs_sky", Some("fs_sky_capture")),
            buffers: &[],
            primitive: Default::default(),
            depth: Some(DepthUse::CLOSEST),
            samples: 1,
            formats: &[HDR_FORMAT],
            blend: None,
        };
        let mesh = |mirrored: bool, entry| {
            PipelineSpec {
                label: "seen meshes",
                entries: ("vs_main", Some(entry)),
                buffers: &buffers,
                primitive: wgpu::PrimitiveState {
                    // The pictures are mirrored, as those of cube maps are.
                    front_face: if mirrored {
                        wgpu::FrontFace::Ccw
                    } else {
                        wgpu::FrontFace::Cw
                    },
                    // The back of a wall tells that a probe is inside of it.
                    cull_mode: None,
                    ..Default::default()
                },
                ..seen
            }
            .build(device)
        };
        let kept = |label, layout, entries: (_, _), format: wgpu::TextureFormat| {
            PipelineSpec {
                label,
                layout,
                shader: &probes,
                entries: (entries.0, Some(entries.1)),
                buffers: &[],
                primitive: Default::default(),
                depth: None,
                samples: 1,
                formats: &[format],
                blend: None,
            }
            .build(device)
        };
        let probe =
            |label, entry, format| kept(label, &layouts.probe_pipeline, ("vs_main", entry), format);
        let face = |label, entry, format| {
            kept(label, &layouts.picture_pipeline, ("vs_face", entry), format)
        };
        let (single, double) = ("fs_capture", "fs_capture_double");
        Self {
            sky: seen.build(device),
            irradiance: probe("irradiance", "fs_irradiance", IRRADIANCE_FORMAT),
            distances: probe("distances", "fs_distances", DISTANCE_FORMAT),
            shrink: face("shrink", "fs_shrink", HDR_FORMAT),
            blur: face("blur", "fs_blur", REFLECTION_FORMAT),
            meshes: [
                mesh(false, single),
                mesh(true, single),
                mesh(false, double),
                mesh(true, double),
            ],
        }
    }

    pub fn mesh(&self, faces: Faces) -> &wgpu::RenderPipeline {
        &self.meshes[faces.index()]
    }
}

/// Meshes lit with rays, indexed by [`Faces`]. Like the ones of [`Pipelines`], they
/// go after the prepass.
pub(crate) struct TracedMeshes([wgpu::RenderPipeline; 4]);

impl TracedMeshes {
    pub fn new(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        entry: &str,
        format: wgpu::TextureFormat,
    ) -> Self {
        let spec = PipelineSpec {
            label: "traced meshes",
            layout,
            shader,
            entries: ("vs_main", Some(entry)),
            buffers: &[Some(VERTEX_LAYOUT)],
            primitive: Default::default(),
            depth: Some(DepthUse::EQUAL),
            samples: 1,
            formats: &[format],
            blend: None,
        };
        Self(spec.build_for_faces(device))
    }

    /// The sky behind them.
    pub fn sky(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        PipelineSpec {
            label: "sky among paths",
            layout,
            shader,
            entries: ("vs_sky", Some("fs_sky")),
            buffers: &[],
            primitive: Default::default(),
            depth: Some(DepthUse::EQUAL),
            samples: 1,
            formats: &[format],
            blend: None,
        }
        .build(device)
    }

    pub fn get(&self, faces: Faces) -> &wgpu::RenderPipeline {
        &self.0[faces.index()]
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
    /// `None` replaces what was there.
    blend: Option<wgpu::BlendState>,
}

/// For a pass that fills textures of these `formats`, from the names of the
/// functions of its shader.
pub(crate) fn filling_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    entries: (&str, &str),
    formats: &[wgpu::TextureFormat],
) -> wgpu::RenderPipeline {
    PipelineSpec {
        label: entries.1,
        layout,
        shader,
        entries: (entries.0, Some(entries.1)),
        buffers: &[],
        primitive: Default::default(),
        depth: None,
        samples: 1,
        formats,
        blend: None,
    }
    .build(device)
}

impl PipelineSpec<'_> {
    /// One for each kind of mesh, in the order of [`Faces::index`].
    fn build_for_faces(&self, device: &wgpu::Device) -> [wgpu::RenderPipeline; 4] {
        [(false, false), (true, false), (false, true), (true, true)].map(
            |(mirrored, double_sided)| {
                let primitive = wgpu::PrimitiveState {
                    front_face: if mirrored {
                        wgpu::FrontFace::Cw
                    } else {
                        wgpu::FrontFace::Ccw
                    },
                    cull_mode: (!double_sided).then_some(wgpu::Face::Back),
                    ..Default::default()
                };
                Self { primitive, ..*self }.build(device)
            },
        )
    }

    fn build(&self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let targets: Vec<_> = self
            .formats
            .iter()
            .map(|&format| {
                Some(wgpu::ColorTargetState {
                    format,
                    blend: self.blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })
            })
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
