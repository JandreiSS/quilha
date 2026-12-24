use std::path::PathBuf;

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec3, Vec4};
use image::{Rgba, RgbaImage};

use crate::handle::RendererId;
use crate::material::Material;
use crate::mesh::Mesh;
use crate::offscreen::extent;
use crate::pipelines::{
    DEPTH_FORMAT, Faces, Layouts, Pipelines, SAMPLES, ShaderSources, ShaderWatch,
};
use crate::texture::{MipmapGenerator, Texture};
use crate::{
    Camera, ColorSpace, Gpu, MaterialData, MaterialHandle, MeshData, MeshHandle, MeshInstance,
    Object, Projection, RenderError, Sampling, Scene, Shape, TextureData, TextureHandle, View,
};

const TRIANGLE_BACKGROUND: wgpu::Color = wgpu::Color {
    r: 0.01,
    g: 0.012,
    b: 0.02,
    a: 1.0,
};

// Resources every renderer creates first, in this order.
const CUBE: usize = 0;
const SPHERE: usize = 1;
const PLANE: usize = 2;
const WHITE: usize = 0;
const FLAT_NORMAL: usize = 1;
const PLAIN_MATERIAL: usize = 0;

/// Draws [`View`]s to any target of a given format, on a window or not.
///
/// Meshes, textures and materials added to it live as long as it does.
pub struct Renderer {
    id: RendererId,
    format: wgpu::TextureFormat,
    attachments: Option<Attachments>,
    layouts: Layouts,
    pipelines: Pipelines,
    shader_watch: Option<ShaderWatch>,
    mipmaps: MipmapGenerator,
    globals: wgpu::Buffer,
    instances: InstanceBuffer,
    meshes: Vec<Mesh>,
    textures: Vec<Texture>,
    materials: Vec<Material>,
    /// What the current frame draws, in the order of the instance buffer.
    draws: Vec<Draw>,
    foreign_handle_reported: bool,
    /// How many instances fit in one buffer of this GPU.
    max_instances: usize,
    excess_reported: bool,
}

/// Positions in the renderer's lists.
struct Draw {
    mesh: usize,
    material: usize,
    faces: Faces,
}

impl Renderer {
    /// `format` must be sRGB, because shaders output linear color.
    ///
    /// With `QUILHA_SHADER_DIR`, the shaders come from that folder and follow
    /// its changes.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        let folder = std::env::var_os("QUILHA_SHADER_DIR").filter(|folder| !folder.is_empty());
        Self::with_shader_folder(gpu, format, folder.map(PathBuf::from))
    }

    pub(crate) fn with_shader_folder(
        gpu: &Gpu,
        format: wgpu::TextureFormat,
        shader_folder: Option<PathBuf>,
    ) -> Self {
        let device = &gpu.device;
        let layouts = Layouts::new(device);
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instances = InstanceBuffer::new(device, &layouts.scene, &globals, 64);
        let mipmaps = MipmapGenerator::new(device);

        let meshes = vec![
            Mesh::new(gpu, "cube", &MeshData::cube()),
            Mesh::new(gpu, "sphere", &MeshData::sphere(64, 32)),
            Mesh::new(gpu, "plane", &MeshData::plane()),
        ];
        let texel = |color, color_space| {
            let data = TextureData {
                image: &RgbaImage::from_pixel(1, 1, Rgba(color)),
                color_space,
                sampling: Sampling::default(),
            };
            Texture::new(gpu, &mipmaps, data)
        };
        let textures = vec![
            texel([255; 4], ColorSpace::Srgb),
            texel([128, 128, 255, 255], ColorSpace::Linear),
        ];
        let plain = Material::new(
            gpu,
            &layouts.material,
            &MaterialData::default(),
            [WHITE, WHITE, FLAT_NORMAL, WHITE].map(|index| &textures[index]),
        );

        let mut renderer = Self {
            id: RendererId::new(),
            format,
            attachments: None,
            pipelines: Pipelines::new(device, format, &layouts, &ShaderSources::EMBEDDED),
            layouts,
            shader_watch: shader_folder.map(ShaderWatch::new),
            mipmaps,
            globals,
            instances,
            meshes,
            textures,
            materials: vec![plain],
            draws: Vec::new(),
            foreign_handle_reported: false,
            max_instances: max_instances(&device.limits()),
            excess_reported: false,
        };
        if let Some(watch) = &renderer.shader_watch {
            tracing::info!("watching the shaders in {}", watch.folder().display());
        }
        renderer.reload_shaders(gpu);
        renderer
    }

    /// Sends a mesh to the GPU.
    pub fn add_mesh(&mut self, gpu: &Gpu, data: &MeshData) -> Result<MeshHandle, RenderError> {
        data.validate(gpu.device.limits().max_buffer_size)?;
        self.meshes
            .push(gpu.checked(|| Mesh::new(gpu, "mesh", data))?);
        Ok(MeshHandle(self.id.handle(self.meshes.len() - 1)))
    }

    /// Sends an image to the GPU and creates its mipmaps.
    pub fn add_texture(
        &mut self,
        gpu: &Gpu,
        data: TextureData<'_>,
    ) -> Result<TextureHandle, RenderError> {
        data.validate(gpu.device.limits().max_texture_dimension_2d)?;
        self.textures
            .push(gpu.checked(|| Texture::new(gpu, &self.mipmaps, data))?);
        Ok(TextureHandle(self.id.handle(self.textures.len() - 1)))
    }

    /// Creates a material from textures already added to this renderer.
    pub fn add_material(
        &mut self,
        gpu: &Gpu,
        data: MaterialData,
    ) -> Result<MaterialHandle, RenderError> {
        data.validate()?;
        let mut textures = [WHITE, WHITE, FLAT_NORMAL, WHITE].map(|index| &self.textures[index]);
        for (texture, (slot, handle, needed)) in textures.iter_mut().zip(data.slots()) {
            let Some(handle) = handle else { continue };
            let index = self
                .id
                .index(handle.0)
                .ok_or(RenderError::ForeignTexture(slot))?;
            *texture = &self.textures[index];
            let found = texture.color_space;
            if found != needed {
                return Err(RenderError::WrongColorSpace {
                    slot,
                    needed,
                    found,
                });
            }
        }
        let material =
            gpu.checked(|| Material::new(gpu, &self.layouts.material, &data, textures))?;
        self.materials.push(material);
        Ok(MaterialHandle(self.id.handle(self.materials.len() - 1)))
    }

    /// Rebuilds the pipelines if the shader folder changed. Any problem leaves
    /// the current ones in use.
    fn reload_shaders(&mut self, gpu: &Gpu) {
        let Some(watch) = &mut self.shader_watch else {
            return;
        };
        let Some(sources) = watch.changed() else {
            return;
        };
        let built = sources.and_then(|sources| {
            gpu.checked(|| Pipelines::new(&gpu.device, self.format, &self.layouts, &sources))
                .map_err(|error| error.to_string())
        });
        match built {
            Ok(pipelines) => {
                self.pipelines = pipelines;
                tracing::info!("shaders loaded from {}", watch.folder().display());
            }
            Err(error) => tracing::error!(
                "shaders not loaded, keeping the ones in use. Fix the files in {} and they \
                 will be tried again: {error}",
                watch.folder().display()
            ),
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
        self.reload_shaders(gpu);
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
                    pass.set_pipeline(&self.pipelines.triangle);
                    pass.draw(0..3, 0..1);
                }
                View::Scene(_) => self.draw_scene(&mut pass),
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
        let mut instances = Vec::with_capacity(scene.objects.len() + scene.meshes.len());
        self.draws.clear();
        for object in &scene.objects {
            self.draws.push(Draw {
                mesh: match object.shape {
                    Shape::Cube => CUBE,
                    Shape::Sphere => SPHERE,
                    Shape::Plane => PLANE,
                },
                material: PLAIN_MATERIAL,
                faces: Faces {
                    mirrored: is_mirrored(object.transform),
                    double_sided: false,
                },
            });
            instances.push(Instance::from_object(object));
        }
        for mesh in &scene.meshes {
            if let Some(draw) = self.mesh_draw(mesh) {
                self.draws.push(draw);
                instances.push(Instance::new(mesh.transform, Vec4::ONE, false));
            }
        }
        if instances.len() > self.max_instances {
            if !self.excess_reported {
                self.excess_reported = true;
                tracing::error!(
                    "the scene has {} things to draw, but this GPU takes {} at a time; the rest \
                     is not drawn. Join meshes that always appear together",
                    instances.len(),
                    self.max_instances
                );
            }
            instances.truncate(self.max_instances);
            self.draws.truncate(self.max_instances);
        }
        if instances.len() > self.instances.capacity {
            self.instances = InstanceBuffer::new(
                &gpu.device,
                &self.layouts.scene,
                &self.globals,
                instances.len().next_power_of_two().min(self.max_instances),
            );
        }
        gpu.queue
            .write_buffer(&self.instances.buffer, 0, bytemuck::cast_slice(&instances));
    }

    fn mesh_draw(&mut self, instance: &MeshInstance) -> Option<Draw> {
        let mesh = self.id.index(instance.mesh.0);
        let material = self.id.index(instance.material.0);
        let (Some(mesh), Some(material)) = (mesh, material) else {
            if !self.foreign_handle_reported {
                self.foreign_handle_reported = true;
                tracing::error!(
                    "the scene has meshes or materials made by another renderer, which are not \
                     drawn. Add them to the renderer that draws the scene"
                );
            }
            return None;
        };
        Some(Draw {
            mesh,
            material,
            faces: Faces {
                mirrored: is_mirrored(instance.transform),
                double_sided: self.materials[material].double_sided,
            },
        })
    }

    fn draw_scene(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(0, &self.instances.bind_group, &[]);
        for (draw, instance) in self.draws.iter().zip(0..) {
            let mesh = &self.meshes[draw.mesh];
            pass.set_pipeline(self.pipelines.mesh(draw.faces));
            pass.set_bind_group(1, &self.materials[draw.material].bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, instance..instance + 1);
        }
        pass.set_pipeline(&self.pipelines.sky);
        // The sky shares the layout, so a material must be set even if unused.
        pass.set_bind_group(1, &self.materials[PLAIN_MATERIAL].bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn max_instances(limits: &wgpu::Limits) -> usize {
    let bytes = limits
        .max_buffer_size
        .min(limits.max_storage_buffer_binding_size);
    // Instance indices have 32 bits.
    (bytes / size_of::<Instance>() as u64).min(u64::from(u32::MAX)) as usize
}

/// Turns normals so that they stay perpendicular under non-uniform scale. The
/// length of the result is arbitrary.
///
/// Uses cofactors instead of the inverse, which a mesh flattened by a scale of
/// zero does not have.
fn normal_matrix(transform: Mat4) -> Mat4 {
    // Keeps very small and very large scales away from the limits of f32.
    let normalized = |matrix: Mat3| {
        let largest = matrix.to_cols_array().map(f32::abs);
        let largest = largest.into_iter().fold(0.0, f32::max);
        if largest > 0.0 {
            Mat3::from_cols(
                matrix.x_axis / largest,
                matrix.y_axis / largest,
                matrix.z_axis / largest,
            )
        } else {
            matrix
        }
    };
    let Mat3 {
        x_axis: x,
        y_axis: y,
        z_axis: z,
    } = normalized(Mat3::from_mat4(transform));
    let cofactors = Mat3::from_cols(y.cross(z), z.cross(x), x.cross(y));
    let side = if x.dot(y.cross(z)) < 0.0 { -1.0 } else { 1.0 };
    Mat4::from_mat3(normalized(cofactors) * side)
}

/// Mirroring reverses the winding of triangles.
fn is_mirrored(transform: Mat4) -> bool {
    Mat3::from_mat4(transform).determinant() < 0.0
}

/// Matches `Globals` in `scene.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Globals {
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
        // Leaving the position out keeps the sky steady far from the origin. An
        // orthographic sky would be a single color, since all rays are parallel.
        let sky_camera = Camera {
            position: Vec3::ZERO,
            near: 1.0,
            projection: Projection::Perspective,
            ..scene.camera
        };
        Self {
            view_projection: scene.camera.view_projection(aspect),
            sky_directions: sky_camera.view_projection(aspect).inverse(),
            camera: match scene.camera.projection {
                Projection::Perspective => scene.camera.position.extend(1.0),
                Projection::Orthographic { .. } => (-scene.camera.forward()).extend(0.0),
            },
            to_sun: (-scene.sun.direction).normalize_or(Vec3::Y).extend(0.0),
            sun_color: scene.sun.color.extend(0.0),
            zenith: scene.sky.zenith.extend(0.0),
            horizon: scene.sky.horizon.extend(scene.haze_distance.max(1e-3)),
            ground: scene.sky.ground.extend(0.0),
        }
    }
}

/// Matches `Instance` in `scene.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Instance {
    model: Mat4,
    normal: Mat4,
    color: Vec4,
    options: Vec4,
}

impl Instance {
    fn new(transform: Mat4, color: Vec4, grid: bool) -> Self {
        Self {
            model: transform,
            normal: normal_matrix(transform),
            color,
            options: Vec4::new(f32::from(u8::from(grid)), 0.0, 0.0, 0.0),
        }
    }

    fn from_object(object: &Object) -> Self {
        let material = &object.material;
        let color = material.color.extend(material.roughness.clamp(0.0, 1.0));
        Self::new(object.transform, color, material.grid)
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::*;
    use crate::{Filter, OffscreenTarget};

    /// Returns `None`, with a message, when this computer has no usable GPU.
    fn open_gpu() -> Option<Gpu> {
        let required = std::env::var("QUILHA_REQUIRE_GPU").is_ok_and(|value| value == "1");
        match Gpu::headless() {
            Ok(gpu) => Some(gpu),
            Err(RenderError::NoAdapter { .. }) if !required => {
                eprintln!("SKIPPED: no GPU available");
                None
            }
            Err(error) => panic!("{error}"),
        }
    }

    fn draw(gpu: &Gpu, renderer: &mut Renderer, view: View<'_>) -> RgbaImage {
        OffscreenTarget::new(gpu, 32, 32)
            .unwrap()
            .capture(gpu, renderer, view)
            .unwrap()
    }

    /// A folder of shaders, removed at the end of the test.
    struct ShaderFolder(PathBuf);

    impl ShaderFolder {
        fn new(name: &str) -> Self {
            let name = format!("quilha-{}-{name}", std::process::id());
            let folder = Self(std::env::temp_dir().join(name));
            std::fs::create_dir_all(&folder.0).unwrap();
            folder.write("triangle.wgsl", include_str!("shaders/triangle.wgsl"));
            folder.write("scene.wgsl", SCENE);
            folder
        }

        fn write(&self, name: &str, contents: impl AsRef<[u8]>) {
            std::fs::write(self.0.join(name), contents).unwrap();
        }
    }

    impl Drop for ShaderFolder {
        fn drop(&mut self) {
            // Leaving a temporary folder behind is harmless.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const SCENE: &str = include_str!("shaders/scene.wgsl");

    /// The scene shader with a replaced part, which must exist.
    fn edited(from: &str, to: &str) -> String {
        assert!(SCENE.contains(from), "{from}");
        SCENE.replace(from, to)
    }

    /// The scene shader with a sky of a single color.
    fn with_sky(color: &str) -> String {
        edited(
            "fn fs_sky(in: SkyVaryings) -> @location(0) vec4f {",
            &format!(
                "fn fs_sky(in: SkyVaryings) -> @location(0) vec4f {{ if in.ndc.x < 9.0 {{ \
                 return vec4f({color}, 1.0); }}"
            ),
        )
    }

    fn wait_for_next_look() {
        std::thread::sleep(Duration::from_millis(300));
    }

    #[test]
    fn shaders_reload_and_survive_every_kind_of_mistake() {
        let Some(gpu) = open_gpu() else { return };
        let folder = ShaderFolder::new("reload");
        let mut renderer =
            Renderer::with_shader_folder(&gpu, OffscreenTarget::FORMAT, Some(folder.0.clone()));
        let mut scene = Scene::default();
        scene.objects.push(Object {
            shape: Shape::Cube,
            transform: Mat4::from_translation(Vec3::new(0.0, 1.7, 0.0)),
            material: Default::default(),
        });
        let mut look = || {
            wait_for_next_look();
            draw(&gpu, &mut renderer, View::Scene(&scene))
        };
        let corner = |image: &RgbaImage| image.get_pixel(1, 1).0;
        let original = look();

        folder.write("scene.wgsl", with_sky("1.0, 0.0, 0.0"));
        let red = look();
        assert_eq!(corner(&red), [255, 0, 0, 255]);
        assert_ne!(corner(&original), corner(&red));

        // Each one would also paint the sky green if it were accepted.
        let green = with_sky("0.0, 1.0, 0.0");
        let change = |from: &str, to: &str| {
            assert!(green.contains(from), "{from}");
            green.replace(from, to).into_bytes()
        };
        let mut cut_character = green.clone().into_bytes();
        cut_character.extend("// \u{e9}".as_bytes().split_last().unwrap().1);
        for (name, contents) in [
            ("empty", Vec::new()),
            ("truncated", green.as_bytes()[..green.len() / 2].to_vec()),
            ("cut in a character", cut_character),
            ("syntax", change("fn fs_main(", "fn fs_main((")),
            ("type", change("var albedo = ", "var albedo: u32 = ")),
            ("entry point", change("fn fs_main(", "fn renamed(")),
            ("vertex input", change("@location(2) uv", "@location(5) uv")),
            (
                "binding",
                change("@group(1) @binding(8)", "@group(1) @binding(9)"),
            ),
            (
                "larger globals",
                change("    ground: vec4f,", "    ground: vec4f, more: vec4f,"),
            ),
            (
                "larger instance",
                change("    options: vec4f,", "    options: vec4f, more: vec4f,"),
            ),
            (
                "larger material",
                change(
                    "    alpha_cutoff: f32,",
                    "    alpha_cutoff: f32, more: vec4f,",
                ),
            ),
        ] {
            folder.write("scene.wgsl", contents);
            assert!(look() == red, "{name}");
        }
        std::fs::remove_file(folder.0.join("scene.wgsl")).unwrap();
        assert!(look() == red, "missing file");

        folder.write("scene.wgsl", &green);
        assert_eq!(corner(&look()), [0, 255, 0, 255]);
        folder.write("scene.wgsl", SCENE);
        assert!(look() == original);
    }

    #[test]
    fn missing_shader_folder_uses_the_embedded_shaders() {
        let Some(gpu) = open_gpu() else { return };
        let mut embedded = Renderer::with_shader_folder(&gpu, OffscreenTarget::FORMAT, None);
        let mut lost = Renderer::with_shader_folder(
            &gpu,
            OffscreenTarget::FORMAT,
            Some(Path::new("does").join("not").join("exist")),
        );
        let expected = draw(&gpu, &mut embedded, View::Triangle);
        assert!(draw(&gpu, &mut lost, View::Triangle) == expected);
    }

    #[test]
    fn each_shader_change_is_tried_once_and_not_too_often() {
        let folder = ShaderFolder::new("watch");
        let mut watch = ShaderWatch::new(folder.0.clone());
        assert!(watch.changed().is_none(), "same as the embedded ones");
        folder.write("scene.wgsl", "not a shader");
        assert!(watch.changed().is_none(), "too early");
        wait_for_next_look();
        assert!(matches!(watch.changed(), Some(Ok(_))));
        wait_for_next_look();
        assert!(watch.changed().is_none(), "already tried");
        folder.write("scene.wgsl", "");
        wait_for_next_look();
        assert!(matches!(watch.changed(), Some(Err(_))));
        wait_for_next_look();
        assert!(watch.changed().is_none(), "already reported");
    }

    #[test]
    fn normals_survive_any_scale() {
        let turned = |scale: Vec3, normal| {
            normal_matrix(Mat4::from_scale(scale))
                .transform_vector3(normal)
                .normalize()
        };
        let slope = Vec3::new(1.0, 1.0, 0.0).normalize();
        let expected = Vec3::new(1.0, 0.5, 0.0).normalize();
        for size in [1e-12, 1.0, 1e12] {
            let normal = turned(Vec3::new(1.0, 2.0, 1.0) * size, slope);
            assert!(normal.abs_diff_eq(expected, 1e-5), "{size}: {normal}");
        }
        assert_eq!(turned(Vec3::new(1.0, 1.0, 0.0), Vec3::Z), Vec3::Z);
        assert_eq!(turned(Vec3::new(-1.0, 1.0, 1.0), Vec3::X), Vec3::NEG_X);
    }

    /// In a window nothing catches a GPU error, so the limit must hold before.
    #[test]
    fn scenes_beyond_the_instance_limit_are_cut() {
        let Some(gpu) = open_gpu() else { return };
        let mut renderer = Renderer::with_shader_folder(&gpu, OffscreenTarget::FORMAT, None);
        assert!(renderer.max_instances >= 1 << 19);
        renderer.max_instances = 100;
        let object = Object {
            shape: Shape::Cube,
            transform: Mat4::IDENTITY,
            material: Default::default(),
        };
        let scene = Scene {
            objects: vec![object; 101],
            ..Default::default()
        };
        draw(&gpu, &mut renderer, View::Scene(&scene));
        assert_eq!(
            (renderer.draws.len(), renderer.instances.capacity),
            (100, 100)
        );
    }

    /// The scene shader does not read these maps yet, but M4 will.
    #[test]
    fn data_maps_are_bound_to_their_own_slots() {
        let Some(gpu) = open_gpu() else { return };
        let folder = ShaderFolder::new("maps");
        folder.write(
            "scene.wgsl",
            edited(
                "@fragment\nfn fs_main(",
                "\
@group(1) @binding(3) var roughness_map: texture_2d<f32>;
@group(1) @binding(4) var roughness_sampler: sampler;
@group(1) @binding(5) var normal_map: texture_2d<f32>;
@group(1) @binding(6) var normal_sampler: sampler;
@fragment
fn fs_main(",
            )
            .replace(
                "    let instance = instances[in.instance];",
                "    if in.uv.x < 9.0 {
        return vec4f(textureSample(roughness_map, roughness_sampler, in.uv).r,
            textureSample(normal_map, normal_sampler, in.uv).g, 0.0, 1.0);
    }
    let instance = instances[in.instance];",
            ),
        );
        let mut renderer =
            Renderer::with_shader_folder(&gpu, OffscreenTarget::FORMAT, Some(folder.0.clone()));
        let mut map = |color| {
            let data = TextureData {
                image: &RgbaImage::from_pixel(2, 2, Rgba(color)),
                color_space: ColorSpace::Linear,
                sampling: Sampling::default(),
            };
            Some(renderer.add_texture(&gpu, data).unwrap())
        };
        let data = MaterialData {
            metallic_roughness_texture: map([255, 0, 0, 255]),
            normal_texture: map([0, 255, 0, 255]),
            ..Default::default()
        };
        let material = renderer.add_material(&gpu, data).unwrap();
        let mesh = renderer.add_mesh(&gpu, &MeshData::cube()).unwrap();
        let scene = Scene {
            meshes: vec![MeshInstance {
                mesh,
                material,
                transform: Mat4::from_translation(Vec3::new(0.0, 1.7, 3.0)),
            }],
            ..Default::default()
        };
        let image = draw(&gpu, &mut renderer, View::Scene(&scene));
        assert_eq!(image.get_pixel(16, 16).0, [255, 255, 0, 255]);
    }

    /// No visible slot takes linear textures yet, so this one goes around the
    /// check of [`Renderer::add_material`].
    #[test]
    fn linear_textures_keep_their_values() {
        let Some(gpu) = open_gpu() else { return };
        let mut renderer = Renderer::with_shader_folder(&gpu, OffscreenTarget::FORMAT, None);
        // Averages 128 in every mipmap, which is about 0.5 and not 0.216.
        let image = RgbaImage::from_fn(64, 64, |x, y| {
            let value = if (x + y) % 2 == 0 { 156 } else { 100 };
            Rgba([value, value, value, 255])
        });
        let data = TextureData {
            image: &image,
            color_space: ColorSpace::Linear,
            sampling: Sampling {
                filter: Filter::Linear,
                ..Default::default()
            },
        };
        let texture = renderer.add_texture(&gpu, data).unwrap();
        renderer.textures.last_mut().unwrap().color_space = ColorSpace::Srgb;
        let mesh = renderer.add_mesh(&gpu, &MeshData::plane()).unwrap();
        let mut picture = |emissive, emissive_texture| {
            let data = MaterialData {
                emissive,
                emissive_texture,
                ..Default::default()
            };
            let material = renderer.add_material(&gpu, data).unwrap();
            let mut scene = Scene::default();
            scene.camera.position = Vec3::Y;
            scene.camera = scene.camera.look_at(Vec3::ZERO);
            scene.camera.projection = Projection::Orthographic {
                height: 4.0,
                far: 10.0,
            };
            scene.sky = crate::Sky {
                zenith: Vec3::ZERO,
                horizon: Vec3::ZERO,
                ground: Vec3::ZERO,
            };
            scene.sun.color = Vec3::ZERO;
            scene.meshes.push(MeshInstance {
                mesh,
                material,
                transform: Mat4::IDENTITY,
            });
            draw(&gpu, &mut renderer, View::Scene(&scene))
                .get_pixel(16, 16)
                .0
        };
        let expected = picture(Vec3::splat(128.0 / 255.0), None);
        let actual = picture(Vec3::ONE, Some(texture));
        assert!(expected[0] > 100, "{expected:?}");
        assert!(
            actual[0].abs_diff(expected[0]) <= 2,
            "{actual:?}, {expected:?}"
        );
    }
}
