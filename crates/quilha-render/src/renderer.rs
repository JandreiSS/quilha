use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::mesh::{MeshData, Vertex};
use crate::offscreen::extent;
use crate::{Camera, Gpu, Object, Scene, Shape, View};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const TRIANGLE_BACKGROUND: wgpu::Color = wgpu::Color {
    r: 0.01,
    g: 0.012,
    b: 0.02,
    a: 1.0,
};

/// Draws [`View`]s to any target of a given format, on a window or not.
pub struct Renderer {
    format: wgpu::TextureFormat,
    attachments: Option<Attachments>,
    triangle: wgpu::RenderPipeline,
    objects: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    globals: wgpu::Buffer,
    instances: InstanceBuffer,
    cube: Mesh,
    sphere: Mesh,
    plane: Mesh,
}

impl Renderer {
    /// `format` must be sRGB, because shaders output linear color.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        let device = &gpu.device;
        let bind_group_layout = create_bind_group_layout(device);
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instances = InstanceBuffer::new(device, &bind_group_layout, &globals, 64);

        let triangle_shader =
            device.create_shader_module(wgpu::include_wgsl!("shaders/triangle.wgsl"));
        let scene_shader = device.create_shader_module(wgpu::include_wgsl!("shaders/scene.wgsl"));
        let empty_layout = create_pipeline_layout(device, &[]);
        let scene_layout = create_pipeline_layout(device, &[Some(&bind_group_layout)]);
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
        };
        let pipeline = |label, layout, shader, entries, buffers| {
            create_pipeline(device, format, label, layout, shader, entries, buffers)
        };

        Self {
            format,
            attachments: None,
            triangle: pipeline(
                "triangle",
                &empty_layout,
                &triangle_shader,
                ("vs_main", "fs_main"),
                &[],
            ),
            objects: pipeline(
                "objects",
                &scene_layout,
                &scene_shader,
                ("vs_main", "fs_main"),
                &[Some(vertex_layout)],
            ),
            sky: pipeline(
                "sky",
                &scene_layout,
                &scene_shader,
                ("vs_sky", "fs_sky"),
                &[],
            ),
            bind_group_layout,
            globals,
            instances,
            cube: Mesh::new(device, "cube", &MeshData::cube()),
            sphere: Mesh::new(device, "sphere", &MeshData::sphere(64, 32)),
            plane: Mesh::new(device, "plane", &MeshData::plane()),
        }
    }

    /// Draws `view` to `target`, whose size in pixels is `size`.
    pub fn render(
        &mut self,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: (u32, u32),
        view: View<'_>,
    ) {
        if let View::Scene(scene) = view {
            self.upload(gpu, scene, size.0 as f32 / size.1 as f32);
        }
        let attachments = match self.attachments.take() {
            Some(attachments) if attachments.size == size => attachments,
            _ => Attachments::new(&gpu.device, self.format, size),
        };

        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &attachments.color,
                    depth_slice: None,
                    resolve_target: Some(target),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(TRIANGLE_BACKGROUND),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &attachments.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            match view {
                View::Triangle => {
                    pass.set_pipeline(&self.triangle);
                    pass.draw(0..3, 0..1);
                }
                View::Scene(scene) => self.draw_scene(&mut pass, scene),
            }
        }
        gpu.queue.submit([encoder.finish()]);
        self.attachments = Some(attachments);
    }

    fn upload(&mut self, gpu: &Gpu, scene: &Scene, aspect: f32) {
        gpu.queue.write_buffer(
            &self.globals,
            0,
            bytemuck::bytes_of(&Globals::new(scene, aspect)),
        );
        if scene.objects.len() > self.instances.capacity {
            self.instances = InstanceBuffer::new(
                &gpu.device,
                &self.bind_group_layout,
                &self.globals,
                scene.objects.len().next_power_of_two(),
            );
        }
        let instances: Vec<_> = scene.objects.iter().map(Instance::new).collect();
        gpu.queue
            .write_buffer(&self.instances.buffer, 0, bytemuck::cast_slice(&instances));
    }

    fn draw_scene(&self, pass: &mut wgpu::RenderPass<'_>, scene: &Scene) {
        pass.set_bind_group(0, &self.instances.bind_group, &[]);
        pass.set_pipeline(&self.objects);
        for (object, instance) in scene.objects.iter().zip(0..) {
            let mesh = match object.shape {
                Shape::Cube => &self.cube,
                Shape::Sphere => &self.sphere,
                Shape::Plane => &self.plane,
            };
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, instance..instance + 1);
        }
        pass.set_pipeline(&self.sky);
        pass.draw(0..3, 0..1);
    }
}

/// Matches `Globals` in `scene.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_projection: Mat4,
    sky_directions: Mat4,
    camera: Vec4,
    to_sun: Vec4,
    sun_color: Vec4,
    zenith: Vec4,
    horizon: Vec4,
    ground: Vec4,
}

impl Globals {
    fn new(scene: &Scene, aspect: f32) -> Self {
        // Leaving the position out keeps the sky steady far from the origin.
        let centered = Camera {
            position: Vec3::ZERO,
            ..scene.camera
        };
        Self {
            view_projection: scene.camera.view_projection(aspect),
            sky_directions: centered.view_projection(aspect).inverse(),
            camera: scene.camera.position.extend(1.0),
            to_sun: (-scene.sun.direction).normalize_or(Vec3::Y).extend(0.0),
            sun_color: scene.sun.color.extend(0.0),
            zenith: scene.sky.zenith.extend(0.0),
            horizon: scene.sky.horizon.extend(0.0),
            ground: scene.sky.ground.extend(0.0),
        }
    }
}

/// Matches `Instance` in `scene.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    model: Mat4,
    normal: Mat4,
    color: Vec4,
    options: Vec4,
}

impl Instance {
    fn new(object: &Object) -> Self {
        let material = &object.material;
        Self {
            model: object.transform,
            // Keeps normals perpendicular under non-uniform scale.
            normal: object.transform.inverse().transpose(),
            color: material.color.extend(material.roughness.clamp(0.0, 1.0)),
            options: Vec4::new(f32::from(u8::from(material.grid)), 0.0, 0.0, 0.0),
        }
    }
}

struct InstanceBuffer {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    capacity: usize,
}

impl InstanceBuffer {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
        capacity: usize,
    ) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: (capacity * size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: buffer.as_entire_binding(),
                },
            ],
        });
        Self {
            buffer,
            bind_group,
            capacity,
        }
    }
}

struct Mesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
}

impl Mesh {
    fn new(device: &wgpu::Device, label: &str, data: &MeshData) -> Self {
        let buffer = |contents, usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        Self {
            vertices: buffer(
                bytemuck::cast_slice(&data.vertices),
                wgpu::BufferUsages::VERTEX,
            ),
            indices: buffer(
                bytemuck::cast_slice(&data.indices),
                wgpu::BufferUsages::INDEX,
            ),
            index_count: data.indices.len() as u32,
        }
    }
}

/// Multisampled color and depth, recreated when the size changes.
struct Attachments {
    size: (u32, u32),
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
}

impl Attachments {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, size: (u32, u32)) -> Self {
        let view = |label, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: extent(size.0, size.1),
                    mip_level_count: 1,
                    sample_count: SAMPLES,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Self {
            size,
            color: view("color", format),
            depth: view("depth", DEPTH_FORMAT),
        }
    }
}

fn create_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("scene"),
        entries: &[
            entry(0, wgpu::BufferBindingType::Uniform),
            entry(1, wgpu::BufferBindingType::Storage { read_only: true }),
        ],
    })
}

fn create_pipeline_layout(
    device: &wgpu::Device,
    bind_group_layouts: &[Option<&wgpu::BindGroupLayout>],
) -> wgpu::PipelineLayout {
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        bind_group_layouts,
        ..Default::default()
    })
}

fn create_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    label: &str,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    (vertex_entry, fragment_entry): (&str, &str),
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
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
        primitive: wgpu::PrimitiveState {
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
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
