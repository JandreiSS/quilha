mod bake;
#[cfg(test)]
mod ray_tests;

use std::f32::consts::PI;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::{Mat4, Vec3, Vec4};
use image::{Rgba, RgbaImage};

use crate::baked::Baked;
use crate::bloom;
use crate::bounds::{Aabb, visible};
use crate::clusters::{self, CLUSTERS, Clusters, MAX_LIGHTS, Mask};
use crate::environment::Environment;
use crate::fog;
use crate::graph::{ColorOutput, Graph, GraphError, PassSpec, TextureId, TexturePool, TextureSpec};
use crate::handle::{RendererId, Slots};
use crate::material::Material;
use crate::mesh::{Influence, Mesh, Skin};
use crate::occlusion;
use crate::overlay::OverlayPainter;
use crate::pipelines::{
    BakePipelines, DEPTH_FORMAT, Faces, HDR_FORMAT, Layouts, MOTION_FORMAT, NORMAL_FORMAT,
    Pipelines, SAMPLES,
};
use crate::profiler::Profiler;
use crate::rays::pipelines::{RayPipelines, SUM_FORMAT};
use crate::rays::pixels::Seen;
use crate::rays::reference::{self, PathPipelines, Paths, Reference};
use crate::rays::{Frame, Rays, World};
use crate::reflections;
use crate::screen::Screen;
use crate::shaders::{ShaderSources, ShaderWatch};
use crate::shadows::{
    CASCADES, LOCAL_MAPS, MapArray, ShadowMaps, ShadowView, cascades, local_views,
};
use crate::sprites::SpritePainter;
use crate::temporal::{
    Moment, STILL_SAMPLES, Step, TRACED_WARM_UP, Temporal, Viewpoint, WARM_UP, still_samples,
};
use crate::texture::{MipmapGenerator, Texture};
use crate::uniforms::{Globals, GpuLight, Instance, is_mirrored};
use crate::upscaler::{self, DlssUpscaler};
use crate::{
    BakedLight, ColorSpace, Effects, FrameTimings, Gpu, Light, LightHandle, Lighting, MaterialData,
    MaterialHandle, MeshData, MeshHandle, MeshInstance, Pose, RenderError, Resolution, Sampling,
    Scene, Shape, Sight, Sky, SpriteImageId, SpriteSheet, TextureData, TextureHandle, Upscaler,
    VertexJoints, View,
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
const CLEAR: usize = 2;
const PLAIN_MATERIAL: usize = 0;
const NO_LIGHT: usize = 0;

/// Draws [`View`]s to any target of a given format, on a window or not.
///
/// Meshes and baked light added to it live as long as it does. Textures and
/// materials, until removed.
pub struct Renderer {
    id: RendererId,
    format: wgpu::TextureFormat,
    pool: TexturePool,
    profiler: Profiler,
    layouts: Layouts,
    pipelines: Pipelines,
    shader_watch: Option<ShaderWatch>,
    mipmaps: MipmapGenerator,
    globals: wgpu::Buffer,
    environment: Environment,
    /// The globals, for passes that draw no mesh.
    globals_bind_group: wgpu::BindGroup,
    temporal: Temporal,
    sprites: SpritePainter,
    overlay: OverlayPainter,
    lights: LightBuffers,
    shadow_maps: ShadowMaps,
    /// A matrix per shadow map, [`SHADOW_VIEW_STRIDE`] bytes apart: those of the
    /// sun and then those of the lamps.
    shadow_views: wgpu::Buffer,
    /// What the sun draws in the current frame.
    cascades: Option<[ShadowView; CASCADES]>,
    /// What each map of the lamps draws in the current frame.
    local_shadows: Vec<ShadowView>,
    instances: InstanceBuffer,
    /// Of the vertices of all the skinned meshes, also in `influence_buffer`.
    influences: Vec<Influence>,
    influence_buffer: wgpu::Buffer,
    meshes: Vec<Mesh>,
    textures: Vec<Texture>,
    materials: Vec<Material>,
    texture_slots: Slots,
    material_slots: Slots,
    /// Changes with `textures` or `materials`, and is never 0.
    revision: u64,
    baked: Vec<Baked>,
    /// The one bound along with the instances.
    baked_in_use: usize,
    /// What the current frame draws, in the order of the instance buffer.
    draws: Vec<Draw>,
    foreign_handle_reported: bool,
    /// How many instances fit in one buffer of this GPU.
    max_instances: usize,
    /// The same for joints, of this frame and the last.
    max_joints: usize,
    pose_reported: bool,
    excess_reported: bool,
    excess_lights_reported: bool,
    excess_shadows_reported: bool,
    /// The one asked for. [`Renderer::traces`] tells whether it is possible.
    lighting: Lighting,
    resolution: Resolution,
    /// The one asked for. `dlss` tells whether it works.
    upscaler: Upscaler,
    /// The one of the last frame.
    upscaler_in_use: Upscaler,
    dlss: DlssUpscaler,
    no_rays_reported: bool,
    /// Only while the light is traced.
    rays: Option<Rays>,
    /// Made the first time that the light is traced, and kept.
    ray_pipelines: Option<RayPipelines>,
    /// The same, for references.
    path_pipelines: Option<PathPipelines>,
    /// Only while drawing one.
    reference: Option<Reference>,
    /// The shaders that trace do not work in this GPU.
    rays_failed: bool,
    /// Whether the current frame traces rays.
    is_traced: bool,
}

/// Place of a picture among the ones that make a still one. A frame of a window
/// is both the first and the last.
#[derive(Clone, Copy)]
struct Order {
    is_first: bool,
    is_last: bool,
    /// Only of a reference.
    paths: Option<Paths>,
}

/// Pictures of a still one that the GPU gets before it has to finish them, so that
/// they do not pile up in the driver.
const AT_ONCE: usize = 16;

/// What to draw a picture for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// A window.
    Frame,
    /// [`Renderer::render_still`]
    Still,
    /// [`Renderer::render_reference`], with this many samples.
    Reference(u32),
}

/// What the passes that light surfaces read and write.
struct Surfaces<'f> {
    size: (u32, u32),
    effects: Effects,
    /// Group 0 of the scene shaders.
    lit: &'f wgpu::BindGroup,
    depth: TextureId,
    normals: TextureId,
    motion: TextureId,
    /// The last picture.
    history: TextureId,
    /// The picture to draw.
    hdr: TextureId,
}

/// Uniforms read at an offset must start at a multiple of this.
const SHADOW_VIEW_STRIDE: usize = 256;

/// The first two are positions in the renderer's lists.
pub(crate) struct Draw {
    pub mesh: usize,
    pub material: usize,
    pub faces: Faces,
    /// Its material has holes.
    pub has_holes: bool,
    pub transform: Mat4,
    /// Before the transform, but already in its pose.
    pub bounds: Aabb,
    /// For a mesh in a pose: its first influence, and the first joint in this
    /// frame and in the last.
    pub bent: Option<[usize; 3]>,
    pub sight: Sight,
    in_view: bool,
}

fn is_in_view(draw: &Draw) -> bool {
    draw.in_view
}

/// What to send about the things to draw, besides [`Renderer::draws`].
struct Listed {
    instances: Vec<Instance>,
    joints: Vec<Mat4>,
    /// The box around everything.
    casters: Aabb,
}

/// The joints of all the poses: first those of this frame, then those of the
/// last one, in the same order.
struct Joints {
    all: Vec<Mat4>,
    /// Where each pose starts.
    starts: Vec<usize>,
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
        let globals_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &layouts.globals,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let environment = Environment::new(device);
        let lights = LightBuffers::new(device);
        let shadow_maps = ShadowMaps::new(device);
        let shadow_views = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow views"),
            size: ((CASCADES + LOCAL_MAPS) * SHADOW_VIEW_STRIDE) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let baked = vec![Baked::new(gpu, &BakedLight::default())];
        let influence_buffer = influence_buffer(gpu, &[]);
        let instances = InstanceBuffer::new(
            device,
            &layouts,
            &fixed_inputs(
                &globals,
                &environment,
                &lights,
                &shadow_maps,
                &baked[NO_LIGHT],
            ),
            &shadow_views,
            &influence_buffer,
            [64, 1],
        );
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
            texel([0; 4], ColorSpace::Linear),
        ];
        let plain = Material::new(
            gpu,
            &layouts.material,
            // Shapes bring their own values, which multiply these.
            &MaterialData {
                metallic: 1.0,
                ..Default::default()
            },
            [WHITE, WHITE, FLAT_NORMAL, WHITE].map(|index| &textures[index]),
            [None; 4],
        );

        let mut renderer = Self {
            id: RendererId::new(),
            format,
            pool: TexturePool::default(),
            profiler: Profiler::default(),
            pipelines: Pipelines::new(device, format, &layouts, &ShaderSources::EMBEDDED),
            layouts,
            shader_watch: shader_folder.map(ShaderWatch::new),
            mipmaps,
            globals,
            environment,
            globals_bind_group,
            temporal: Temporal::new(device),
            sprites: SpritePainter::new(device),
            overlay: OverlayPainter::default(),
            lights,
            shadow_maps,
            shadow_views,
            cascades: None,
            local_shadows: Vec::new(),
            instances,
            influences: Vec::new(),
            influence_buffer,
            meshes,
            textures,
            materials: vec![plain],
            texture_slots: Slots::default(),
            material_slots: Slots::default(),
            revision: 1,
            baked,
            baked_in_use: NO_LIGHT,
            draws: Vec::new(),
            foreign_handle_reported: false,
            max_instances: max_in_buffer::<Instance>(&device.limits()),
            max_joints: max_in_buffer::<Mat4>(&device.limits()),
            pose_reported: false,
            excess_reported: false,
            excess_lights_reported: false,
            excess_shadows_reported: false,
            lighting: Lighting::default(),
            resolution: Resolution::default(),
            upscaler: Upscaler::default(),
            upscaler_in_use: Upscaler::default(),
            dlss: DlssUpscaler::default(),
            no_rays_reported: false,
            rays: None,
            ray_pipelines: None,
            path_pipelines: None,
            reference: None,
            rays_failed: false,
            is_traced: false,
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

    /// Sends a mesh that bends with a [`Pose`]. `joints` has one element per
    /// vertex.
    pub fn add_skinned_mesh(
        &mut self,
        gpu: &Gpu,
        data: &MeshData,
        joints: &[VertexJoints],
    ) -> Result<MeshHandle, RenderError> {
        data.validate(gpu.device.limits().max_buffer_size)?;
        let influences = Influence::of(data, joints)?;
        let first = self.influences.len();
        let max = max_in_buffer::<Influence>(&gpu.device.limits());
        if first + influences.len() > max {
            return Err(RenderError::InvalidMesh(format!(
                "with it, skinned meshes would have {} vertices and this GPU takes {max}. Use \
                 fewer or simpler ones",
                first + influences.len()
            )));
        }
        let skin = Skin::new(first, data, &influences);
        self.influences.extend(influences);
        let made = gpu.checked(|| {
            let mesh = Mesh::new(gpu, "skinned mesh", data);
            (mesh, influence_buffer(gpu, &self.influences))
        });
        let (mesh, buffer) = made.inspect_err(|_| self.influences.truncate(first))?;
        self.influence_buffer = buffer;
        // It is bound along with the instances.
        self.instances.capacity = 0;
        self.meshes.push(Mesh {
            skin: Some(skin),
            ..mesh
        });
        Ok(MeshHandle(self.id.handle(self.meshes.len() - 1)))
    }

    /// Sends an image to the GPU and creates its mipmaps.
    pub fn add_texture(
        &mut self,
        gpu: &Gpu,
        data: TextureData<'_>,
    ) -> Result<TextureHandle, RenderError> {
        data.validate(gpu.device.limits().max_texture_dimension_2d)?;
        let texture = gpu.checked(|| Texture::new(gpu, &self.mipmaps, data))?;
        self.revision += 1;
        let slots = &mut self.texture_slots;
        let handle = slots.insert(self.id, &mut self.textures, texture);
        Ok(TextureHandle(handle))
    }

    /// Frees a texture. One that a material still has stays, with an error in the
    /// log: replace or remove the material first. One that is not here does nothing.
    pub fn remove_texture(&mut self, texture: TextureHandle) {
        let Some(index) = self.texture_slots.index(self.id, texture.0) else {
            return;
        };
        let mut used = self.materials.iter().flat_map(|material| material.textures);
        if used.any(|used| used == Some(index)) {
            tracing::error!("a texture was not removed, as a material still has it");
            return;
        }
        let empty = self.textures[WHITE].clone();
        self.texture_slots
            .remove(self.id, &mut self.textures, texture.0, empty);
        self.revision += 1;
    }

    /// Cuts an image into frames and sends it to the GPU, with mipmaps. It takes 4/3
    /// of the memory of the image.
    pub fn add_sprite_image(
        &mut self,
        gpu: &Gpu,
        image: &RgbaImage,
        sheet: SpriteSheet,
    ) -> Result<SpriteImageId, RenderError> {
        let layout = &self.layouts.sprite;
        let index = self.sprites.add(gpu, layout, &self.mipmaps, image, sheet)?;
        Ok(SpriteImageId(self.id.handle(index)))
    }

    /// Frees an image. Sprites that still name it are not drawn, and its id is
    /// never given to another. An id of another renderer does nothing.
    pub fn remove_sprite_image(&mut self, id: SpriteImageId) {
        if let Some(index) = self.id.index(id.0) {
            self.sprites.remove(index);
        }
    }

    /// Creates a material from textures already added to this renderer.
    pub fn add_material(
        &mut self,
        gpu: &Gpu,
        data: MaterialData,
    ) -> Result<MaterialHandle, RenderError> {
        let material = self.make_material(gpu, data)?;
        self.revision += 1;
        let slots = &mut self.material_slots;
        let handle = slots.insert(self.id, &mut self.materials, material);
        Ok(MaterialHandle(handle))
    }

    /// Changes a material for everything that has it. The textures it had stay.
    pub fn replace_material(
        &mut self,
        gpu: &Gpu,
        material: MaterialHandle,
        data: MaterialData,
    ) -> Result<(), RenderError> {
        let index = self.material_slots.index(self.id, material.0);
        let index = index.ok_or(RenderError::ForeignMaterial)?;
        self.materials[index] = self.make_material(gpu, data)?;
        self.revision += 1;
        Ok(())
    }

    /// Frees a material, but not its textures. Meshes that still have it are not
    /// drawn. One that is not here does nothing.
    pub fn remove_material(&mut self, material: MaterialHandle) {
        let empty = self.materials[PLAIN_MATERIAL].clone();
        let slots = &mut self.material_slots;
        if slots.remove(self.id, &mut self.materials, material.0, empty) {
            self.revision += 1;
        }
    }

    /// The mesh that draws a [`Shape`], for a [`MeshInstance`] with a material of
    /// this renderer.
    pub fn shape_mesh(&self, shape: Shape) -> MeshHandle {
        MeshHandle(self.id.handle(shape_index(shape)))
    }

    fn make_material(&self, gpu: &Gpu, data: MaterialData) -> Result<Material, RenderError> {
        data.validate()?;
        let mut textures = [WHITE, WHITE, FLAT_NORMAL, WHITE].map(|index| &self.textures[index]);
        let mut positions = [None; 4];
        let slots = textures.iter_mut().zip(&mut positions).zip(data.slots());
        for ((texture, position), (slot, handle, needed)) in slots {
            let Some(handle) = handle else { continue };
            let index = self
                .texture_slots
                .index(self.id, handle.0)
                .ok_or(RenderError::ForeignTexture(slot))?;
            *texture = &self.textures[index];
            *position = Some(index);
            let found = texture.color_space;
            if found != needed {
                return Err(RenderError::WrongColorSpace {
                    slot,
                    needed,
                    found,
                });
            }
        }
        gpu.checked(|| Material::new(gpu, &self.layouts.material, &data, textures, positions))
    }

    /// Sends baked light to the GPU, for [`Scene::light`].
    pub fn add_light(&mut self, gpu: &Gpu, light: &BakedLight) -> Result<LightHandle, RenderError> {
        light.validate()?;
        self.baked.push(gpu.checked(|| Baked::new(gpu, light))?);
        Ok(LightHandle(self.id.handle(self.baked.len() - 1)))
    }

    /// Chooses where indirect light comes from, starting with the next picture. A
    /// GPU that cannot trace rays goes on as [`Lighting::Baked`] and says why in the
    /// log, once.
    pub fn set_lighting(&mut self, lighting: Lighting) {
        if self.lighting != lighting {
            self.lighting = lighting;
            // What the rays joined goes away along with them.
            self.temporal.doubt();
        }
    }

    /// The last one asked for, even if this GPU cannot do it.
    pub fn lighting(&self) -> Lighting {
        self.lighting
    }

    /// What the next picture is drawn with: [`Lighting::Baked`] where `gpu` cannot
    /// do what was asked for.
    pub fn lighting_in_use(&self, gpu: &Gpu) -> Lighting {
        if gpu.no_ray_tracing().is_some() || self.rays_failed {
            Lighting::Baked
        } else {
            self.lighting
        }
    }

    /// Chooses how many of the pixels are drawn, starting with the next picture. A
    /// reference is always whole, and so are scenes in 2D.
    pub fn set_resolution(&mut self, resolution: Resolution) {
        // The next frame notices, and starts again.
        self.resolution = resolution;
    }

    pub fn resolution(&self) -> Resolution {
        self.resolution
    }

    /// Chooses who joins the pictures so far, starting with the next frame. Without
    /// DLSS it goes on as [`Upscaler::Own`] and says why in the log, once.
    pub fn set_upscaler(&mut self, upscaler: Upscaler) {
        if self.upscaler != upscaler {
            self.upscaler = upscaler;
            // Each has a history that the other knows nothing about.
            self.temporal.cut();
            self.dlss.rest();
        }
    }

    /// The last one asked for, even if it does not work here.
    pub fn upscaler(&self) -> Upscaler {
        self.upscaler
    }

    /// The one that joined the last frame.
    pub fn upscaler_in_use(&self) -> Upscaler {
        self.upscaler_in_use
    }

    /// Whether the next picture traces rays.
    fn traces(&mut self, gpu: &Gpu) -> bool {
        if self.lighting != Lighting::Traced || self.rays_failed {
            return false;
        }
        let Some(reason) = gpu.no_ray_tracing() else {
            return true;
        };
        self.report_no_rays(reason);
        false
    }

    /// Sends the scene to where rays look for it. Returns whether it worked.
    fn prepare_rays(
        &mut self,
        gpu: &Gpu,
        scene: &Scene,
        size: (u32, u32),
        purpose: Purpose,
    ) -> bool {
        let sent = self.send_rays(gpu, scene, size, purpose);
        sent.inspect_err(|error| self.report_no_rays(error)).is_ok()
    }

    /// Like [`Renderer::prepare_rays`], but the error tells what is wrong.
    fn send_rays(
        &mut self,
        gpu: &Gpu,
        scene: &Scene,
        size: (u32, u32),
        purpose: Purpose,
    ) -> Result<(), String> {
        let pipelines = match self.ray_pipelines.take() {
            Some(pipelines) => pipelines,
            None => self
                .make_ray_pipelines(gpu)
                .inspect_err(|_| self.rays_failed = true)?,
        };
        let pipelines = &*self.ray_pipelines.insert(pipelines);
        let world = World {
            meshes: &self.meshes,
            textures: &self.textures,
            materials: &self.materials,
            revision: self.revision,
            draws: &self.draws,
            influences: &self.influence_buffer,
            joints: &self.instances.joints,
            lights: &scene.lights,
            // Paths need no probes.
            volume: match purpose {
                Purpose::Reference(_) => None,
                _ => scene.volume,
            },
        };
        let bind_scene = |baked: &Baked| {
            // `self` is partly borrowed.
            let inputs = fixed_inputs(
                &self.globals,
                &self.environment,
                &self.lights,
                &self.shadow_maps,
                baked,
            );
            self.instances.bind(&gpu.device, &self.layouts, &inputs)
        };
        let frame = Frame {
            scene: &self.instances.bind_group,
            size,
            bind_scene: &bind_scene,
            is_still: purpose != Purpose::Frame,
            shot: scene.camera.shot,
        };
        let rays = self.rays.get_or_insert_with(|| Rays::new(gpu));
        rays.prepare(gpu, pipelines, world, &frame)
    }

    /// Gets ready to draw a reference of this size, after [`Renderer::upload`].
    fn prepare_reference(
        &mut self,
        gpu: &Gpu,
        scene: &Scene,
        size: (u32, u32),
        samples: u32,
    ) -> Result<(), RenderError> {
        let purpose = Purpose::Reference(samples);
        self.send_rays(gpu, scene, size, purpose)
            .map_err(RenderError::NoRayTracing)?;
        if self.path_pipelines.is_none()
            && let Some(rays) = &self.ray_pipelines
        {
            let make = |sources: &ShaderSources| {
                PathPipelines::new(&gpu.device, &self.layouts, &rays.world, sources)
            };
            let made = self.make_pipelines(gpu, make);
            self.path_pipelines = Some(made.map_err(RenderError::NoRayTracing)?);
        }
        let bind_scene = |baked: &Baked| self.bind_scene(gpu, baked);
        self.reference = Some(Reference::new(gpu, size, bind_scene));
        Ok(())
    }

    fn make_ray_pipelines(&self, gpu: &Gpu) -> Result<RayPipelines, String> {
        let make = |sources: &_| RayPipelines::new(&gpu.device, &self.layouts, sources);
        self.make_pipelines(gpu, make)
    }

    /// Group 0 of the scene shaders, with other light.
    fn bind_scene(&self, gpu: &Gpu, baked: &Baked) -> wgpu::BindGroup {
        let inputs = fixed_inputs(
            &self.globals,
            &self.environment,
            &self.lights,
            &self.shadow_maps,
            baked,
        );
        self.instances.bind(&gpu.device, &self.layouts, &inputs)
    }

    /// From the shaders in use or, if those of the folder have a mistake that only
    /// shows here, from the embedded ones.
    fn make_pipelines<T>(
        &self,
        gpu: &Gpu,
        make: impl Fn(&ShaderSources) -> T,
    ) -> Result<T, String> {
        let make = |sources: &ShaderSources| {
            gpu.checked(|| make(sources))
                .map_err(|error| format!("{error}\n{}", sources.line_guide()))
        };
        make(self.pipelines.sources()).or_else(|error| {
            if self.shader_watch.is_none() {
                return Err(error);
            }
            tracing::error!("using the embedded shaders to trace rays: {error}");
            make(&ShaderSources::EMBEDDED)
        })
    }

    fn report_no_rays(&mut self, reason: &str) {
        if !self.no_rays_reported {
            self.no_rays_reported = true;
            tracing::warn!(
                "ray tracing is off: {reason}. The baked light and the reflections of the \
                 picture are used instead"
            );
        }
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
            gpu.checked(|| {
                let pipelines = Pipelines::new(&gpu.device, self.format, &self.layouts, &sources);
                // Only to find mistakes now, and not when a bake starts.
                BakePipelines::new(&gpu.device, &self.layouts, &pipelines);
                // The rest only if in use, as this GPU may not take it.
                let rays = self.ray_pipelines.as_ref();
                let rays = rays.map(|_| RayPipelines::new(&gpu.device, &self.layouts, &sources));
                (pipelines, rays)
            })
            .map_err(|error| format!("{error}\n{}", sources.line_guide()))
        });
        match built {
            Ok((pipelines, rays)) => {
                self.pipelines = pipelines;
                self.ray_pipelines = rays;
                self.path_pipelines = None;
                self.environment.forget();
                tracing::info!("shaders loaded from {}", watch.folder().display());
            }
            Err(error) => tracing::error!(
                "shaders not loaded, keeping the ones in use. Fix the files in {} and they \
                 will be tried again: {error}",
                watch.folder().display()
            ),
        }
    }

    /// Draws `view` to `target`, whose size in pixels is `size`, as the next
    /// frame of a window.
    ///
    /// Call it inside [`OffscreenTarget::draw_with`](crate::OffscreenTarget::draw_with),
    /// [`WindowSurface::draw_with`](crate::WindowSurface::draw_with) or
    /// [`Gpu::checked`], which report what the GPU refuses. If they return an
    /// error, call [`Renderer::discard_frame`].
    pub fn render(
        &mut self,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: (u32, u32),
        view: View<'_>,
    ) -> Result<(), RenderError> {
        self.draw(gpu, target, size, view, Purpose::Frame, None)
    }

    /// Draws `view` as a picture of its own, which does not depend on what was
    /// drawn before. Takes the time of many frames, and waits for the GPU along the
    /// way if it traces rays. The next [`Renderer::render`]
    /// has nothing to go on from: its edges are not smooth yet.
    ///
    /// Call it where [`Renderer::render`] would be called. To get the image too,
    /// use [`OffscreenTarget::capture`](crate::OffscreenTarget::capture).
    pub fn render_still(
        &mut self,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: (u32, u32),
        view: View<'_>,
    ) -> Result<(), RenderError> {
        self.draw(gpu, target, size, view, Purpose::Still, None)
    }

    /// Draws `view` as the average of `samples` pictures whose light is followed as
    /// far as it goes, without smoothing. Slow: it is what the faster ways are
    /// measured against. Waits for the GPU along the way.
    pub fn render_reference(
        &mut self,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: (u32, u32),
        view: View<'_>,
        samples: u32,
    ) -> Result<(), RenderError> {
        if let Some(reason) = gpu.no_ray_tracing() {
            return Err(RenderError::NoRayTracing(reason.to_owned()));
        }
        let purpose = Purpose::Reference(samples);
        let drawn = self.draw(gpu, target, size, view, purpose, None);
        // Large, and of no use to the next frame.
        self.reference = None;
        drawn
    }

    /// Like [`Renderer::render`], but takes the times of each pass. Returns the
    /// CPU time, for [`Renderer::timings`].
    pub(crate) fn render_measured(
        &mut self,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: (u32, u32),
        view: View<'_>,
    ) -> Result<Duration, RenderError> {
        let mut profiler = std::mem::take(&mut self.profiler);
        let start = Instant::now();
        let drawn = self.draw(gpu, target, size, view, Purpose::Frame, Some(&mut profiler));
        let cpu = start.elapsed();
        self.profiler = profiler;
        drawn.map(|()| cpu)
    }

    /// Waits for the last measured frame and returns its times.
    pub(crate) fn timings(&self, gpu: &Gpu, cpu: Duration) -> Result<FrameTimings, RenderError> {
        self.profiler.read(gpu, cpu)
    }

    fn draw(
        &mut self,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: (u32, u32),
        view: View<'_>,
        purpose: Purpose,
        mut profiler: Option<&mut Profiler>,
    ) -> Result<(), RenderError> {
        self.reload_shaders(gpu);
        let is_still = purpose != Purpose::Frame;
        let traces = match purpose {
            Purpose::Reference(_) => true,
            // Nothing in it takes light.
            _ if is_flat(view) => false,
            _ => self.traces(gpu),
        };
        self.is_traced = false;
        let resolution = match purpose {
            Purpose::Reference(_) => Resolution::Native,
            _ => self.resolution,
        };
        let has_dlss = self.upscaler == Upscaler::Dlss
            && purpose == Purpose::Frame
            && matches!(view, View::Scene(scene) if scene.backdrop.is_none())
            && self.dlss.prepare(gpu, size, resolution);
        self.upscaler_in_use = if has_dlss {
            Upscaler::Dlss
        } else {
            Upscaler::Own
        };
        let prepared = match view {
            View::Triangle => {
                self.temporal.cut();
                None
            }
            View::Scene(scene) if scene.backdrop.is_some() => {
                self.temporal.cut();
                self.upload_flat(gpu, scene, &Viewpoint::new(&scene.camera, size));
                let globals = Globals::flat(size);
                gpu.queue
                    .write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
                None
            }
            View::Scene(scene) => {
                let viewpoint = Viewpoint::at(&scene.camera, size, resolution);
                let size = viewpoint.size;
                self.temporal.begin(gpu, &viewpoint, is_still, has_dlss);
                self.upload_flat(gpu, scene, &viewpoint);
                let globals = self.upload(gpu, scene, &viewpoint);
                self.is_traced = match purpose {
                    Purpose::Reference(samples) => {
                        self.prepare_reference(gpu, scene, size, samples)?;
                        true
                    }
                    _ => traces && self.prepare_rays(gpu, scene, size, purpose),
                };
                Some((globals, viewpoint))
            }
        };
        if !traces {
            self.rays = None;
        }
        let drawn = prepared
            .as_ref()
            .map_or(size, |(_, viewpoint)| viewpoint.size);
        let pictures = pictures_of(view, purpose, size, self.is_traced, resolution);
        for (index, &(step, mut order)) in pictures.iter().enumerate() {
            let mut moment = None;
            if let Some((globals, viewpoint)) = &prepared {
                let now = self.temporal.moment(step, viewpoint);
                let globals = globals.at(&now);
                let globals = match order.paths {
                    Some(paths) => globals.with(paths),
                    None if now.is_still => globals.after(index as u32),
                    None => globals.after(now.count),
                };
                moment = Some(now);
                // Reaches the GPU along with the next submission.
                gpu.queue
                    .write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
            }
            if let View::Scene(scene) = view
                && order.is_first
                && purpose == Purpose::Still
                && self.is_traced
            {
                self.find_still_light(gpu, &scene.sky)?;
                order.is_first = false;
            }
            // Out of `self` while the passes borrow it.
            let mut pool = std::mem::take(&mut self.pool);
            let mut dlss = std::mem::take(&mut self.dlss);
            let lent = moment.filter(|_| has_dlss).map(|now| (&mut dlss, now));
            let recorded = self
                .passes(gpu, target, [drawn, size], view, order, lent)
                .execute(gpu, &mut pool, profiler.as_deref_mut());
            self.pool = pool;
            self.dlss = dlss;
            if has_dlss && matches!(recorded, Err(GraphError::Refused { .. })) {
                // Nothing went to the queue, not even what the rays count on. DLSS is
                // over, so this happens once.
                self.discard_frame();
                return self.draw(gpu, target, size, view, purpose, profiler);
            }
            let commands =
                recorded.map_err(|error: GraphError| RenderError::Passes(error.to_string()))?;
            gpu.queue.submit(commands);
            if let View::Scene(scene) = view
                && prepared.is_some()
            {
                self.environment.set_drawn(&scene.sky);
            }
            if let Some(reference) = &mut self.reference {
                reference.advance();
                // Thousands of them at once would be too much for the driver.
                gpu.wait()?;
            } else if purpose == Purpose::Still && (index + 1) % AT_ONCE == 0 {
                gpu.wait()?;
            }
            if let Some((_, viewpoint)) = &prepared
                && order.paths.is_none_or(|paths| paths.is_last)
            {
                self.temporal.advance(step, viewpoint);
                if let Some(rays) = &mut self.rays {
                    rays.advance();
                }
            }
        }
        Ok(())
    }

    /// Finds the light of a still picture before its first pass. The probes take many
    /// rounds, which all at once could keep the GPU for longer than the system
    /// lets it.
    fn find_still_light(&self, gpu: &Gpu, sky: &Sky) -> Result<(), RenderError> {
        let Some((rays, pipelines)) = self.traced() else {
            return Ok(());
        };
        let mut first = Graph::default();
        self.light_passes(&mut first, sky);
        rays.build(&mut first, pipelines);
        let parts = rays.probe_parts().into_iter().map(|part| {
            let mut graph = Graph::default();
            rays.find_light(&mut graph, pipelines, part);
            graph
        });
        for graph in std::iter::once(first).chain(parts) {
            // They write to no texture of the pool, which stays as it is.
            let commands = graph
                .execute(gpu, &mut TexturePool::default(), None)
                .map_err(|error| RenderError::Passes(error.to_string()))?;
            gpu.queue.submit(commands);
            gpu.wait()?;
        }
        Ok(())
    }

    /// Makes again, in the next frame, what one that failed may have left broken.
    /// Meshes, textures, materials and light stay.
    ///
    /// Whoever calls [`Renderer::render`] calls this when the frame fails. The
    /// methods that take a renderer, such as
    /// [`OffscreenTarget::frame`](crate::OffscreenTarget::frame), already do.
    pub fn discard_frame(&mut self) {
        self.pool = TexturePool::default();
        self.rays = None;
        self.environment.forget();
        self.shadow_maps.forget();
        self.temporal.forget();
        self.sprites.forget();
        self.overlay.forget();
        // They are bound along with the instances.
        self.instances.capacity = 0;
    }

    /// Everything a picture draws, from the first pass to `target`. The sizes are of
    /// what is drawn in 3D and of the final picture. With `dlss`, it joins the
    /// pictures.
    fn passes<'f>(
        &'f self,
        gpu: &'f Gpu,
        target: &'f wgpu::TextureView,
        [size, output]: [(u32, u32); 2],
        view: View<'_>,
        order: Order,
        dlss: Option<(&'f mut DlssUpscaler, Moment)>,
    ) -> Graph<'f> {
        let mut graph = Graph::default();
        let target = graph.import("target", target);
        match view {
            View::Triangle => {
                let color = graph.texture(TextureSpec {
                    label: "triangle",
                    size,
                    format: self.format,
                    samples: SAMPLES,
                });
                graph.pass(
                    PassSpec {
                        label: "triangle",
                        colors: vec![ColorOutput {
                            target: color,
                            resolve: Some(target),
                            clear: TRIANGLE_BACKGROUND,
                        }],
                        depth: None,
                        reads: Vec::new(),
                    },
                    |pass, _| {
                        pass.set_pipeline(&self.pipelines.triangle);
                        pass.draw(0..3, 0..1);
                    },
                );
            }
            View::Scene(Scene {
                backdrop: Some(color),
                ..
            }) => {
                self.sprite_pass(&mut graph, target, *color);
                self.overlay_pass(&mut graph, self.screen(gpu), target);
            }
            View::Scene(scene) => {
                // Nothing moves between the pictures of a still one, so its
                // later ones find the light ready.
                let reads = if order.is_first {
                    self.light_passes(&mut graph, &scene.sky)
                } else {
                    Vec::new()
                };
                let traced = self.traced();
                if order.is_first
                    && let Some((rays, pipelines)) = traced
                {
                    rays.build(&mut graph, pipelines);
                    for part in rays.probe_parts() {
                        rays.find_light(&mut graph, pipelines, part);
                    }
                }
                // The rest of the scene, with the light of the rays or the baked one.
                let lit = traced.and_then(|(rays, _)| rays.scene());
                let lit = self
                    .reference
                    .as_ref()
                    .map_or(lit, |made| Some(&made.scene));
                let lit = lit.unwrap_or(&self.instances.bind_group);
                let [depth, normals, motion, hdr] = [
                    ("depth", DEPTH_FORMAT),
                    ("normals", NORMAL_FORMAT),
                    ("motion", MOTION_FORMAT),
                    ("hdr", HDR_FORMAT),
                ]
                .map(|(label, format)| {
                    graph.texture(TextureSpec {
                        label,
                        size,
                        format,
                        samples: 1,
                    })
                });
                graph.pass(
                    PassSpec {
                        label: "prepass",
                        colors: [normals, motion].map(ColorOutput::new).into(),
                        depth: Some(depth),
                        reads: Vec::new(),
                    },
                    move |pass, _| {
                        let pipelines = &self.pipelines;
                        let mesh = |faces| pipelines.mesh_prepass(faces);
                        pass.set_bind_group(0, &self.instances.bind_group, &[]);
                        self.draw_scene(pass, is_in_view, mesh, &pipelines.sky_prepass);
                    },
                );
                let screen = self.screen(gpu);
                let pipelines = &self.pipelines;
                let [history, joined] = self.temporal.textures();
                let history = graph.import_filled("history", history);
                let joined = graph.import("joined", joined);
                let surfaces = Surfaces {
                    size,
                    effects: scene.effects,
                    lit,
                    depth,
                    normals,
                    motion,
                    history,
                    hdr,
                };
                if let Some(paths) = order.paths {
                    self.path_passes(&mut graph, screen, reads, &surfaces, paths);
                    if !paths.is_last {
                        return graph;
                    }
                } else {
                    self.surface_passes(&mut graph, screen, reads, &surfaces);
                }
                if scene.fog.is_some_and(|fog| fog.density > 0.0) {
                    fog::passes(&mut graph, screen, lit, pipelines, size, [depth, hdr]);
                }
                let inputs = [hdr, history, depth, motion];
                if let Some((dlss, moment)) = dlss {
                    let reads = vec![hdr, depth, motion];
                    graph.lend("dlss", reads, joined, move |before, views| {
                        let textures = upscaler::Textures {
                            color: views.get(hdr),
                            depth: views.get(depth),
                            motion: views.get(motion),
                            output: views.get(joined),
                        };
                        dlss.record(gpu, &textures, &moment, before)
                    });
                } else if size == output {
                    let temporal = &pipelines.temporal;
                    screen.pass(&mut graph, "temporal", temporal, &inputs, joined);
                } else {
                    screen.pass(&mut graph, "upscale", &pipelines.upscale, &inputs, joined);
                }
                let has_bloom = order.is_last && scene.effects.bloom > 0.0;
                let mut spread = None;
                // The next picture reflects this one.
                if has_bloom || scene.effects.reflections {
                    let pyramid = self.temporal.pyramid();
                    let levels = bloom::halve(&mut graph, screen, pipelines, joined, pyramid);
                    if has_bloom {
                        spread = bloom::join(&mut graph, screen, pipelines, &levels, output);
                    }
                }
                if order.is_last {
                    // Without bloom, its part is 0 and any picture will do.
                    let inputs = [joined, spread.unwrap_or(joined)];
                    screen.pass(&mut graph, "tonemap", &pipelines.tonemap, &inputs, target);
                    if !self.sprites.is_empty() {
                        self.sprite_pass(&mut graph, target, Vec3::ZERO);
                    }
                    self.overlay_pass(&mut graph, screen, target);
                }
            }
        }
        graph
    }

    fn screen<'f>(&'f self, gpu: &'f Gpu) -> Screen<'f> {
        Screen {
            gpu,
            globals: &self.globals_bind_group,
            sampler: self.environment.sampler(),
        }
    }

    /// `backdrop` is what is behind if no pass drew before.
    fn sprite_pass<'f>(&'f self, graph: &mut Graph<'f>, target: TextureId, backdrop: Vec3) {
        let [r, g, b] = backdrop.to_array().map(|channel| match channel {
            // The GPU could make anything of it.
            channel if channel.is_nan() => 0.0,
            channel => f64::from(channel.clamp(0.0, 1.0)),
        });
        let spec = PassSpec {
            label: "sprites",
            colors: vec![ColorOutput {
                target,
                resolve: None,
                clear: wgpu::Color { r, g, b, a: 1.0 },
            }],
            depth: None,
            reads: Vec::new(),
        };
        graph.pass(spec, |pass, _| {
            self.sprites.draw(pass, &self.pipelines.sprites);
        });
    }

    /// Only if there is something in it.
    fn overlay_pass<'f>(&'f self, graph: &mut Graph<'f>, screen: Screen<'f>, target: TextureId) {
        let Some((letters, shapes, count)) = self.overlay.prepared() else {
            return;
        };
        let label = "overlay";
        let spec = PassSpec {
            label,
            colors: vec![ColorOutput::new(target)],
            depth: None,
            reads: Vec::new(),
        };
        graph.pass(spec, move |pass, _| {
            screen.bind(pass, label, &self.pipelines.overlay, &[letters]);
            pass.set_vertex_buffer(0, shapes.slice(..));
            pass.draw(0..4, 0..count);
        });
    }

    /// Lights the surfaces that the prepass left, and draws the sky.
    fn surface_passes<'f>(
        &'f self,
        graph: &mut Graph<'f>,
        screen: Screen<'f>,
        mut reads: Vec<TextureId>,
        surfaces: &Surfaces<'f>,
    ) {
        let &Surfaces {
            size,
            effects,
            lit,
            depth,
            normals,
            motion,
            history,
            hdr,
        } = surfaces;
        let traced = self.traced();
        let pipelines = &self.pipelines;
        let tracer = traced.and_then(|(rays, pipelines)| {
            let seen = Seen {
                gpu: screen.gpu,
                sampler: screen.sampler,
                scene: lit,
                size,
                depth,
                normals,
                motion,
            };
            rays.tracer(pipelines, seen)
        });
        // Rays also find what is near, and how bright it is.
        let occlusion = effects.ambient_occlusion.then(|| match tracer {
            Some(tracer) => tracer.diffuse(graph),
            None => occlusion::passes(graph, screen, pipelines, size, [depth, normals]),
        });
        reads.extend(occlusion);
        let reflections = effects.reflections.then(|| {
            if let Some(tracer) = tracer {
                return tracer.mirror(graph);
            }
            let pyramid = self.temporal.whole_pyramid();
            let inputs = reflections::Inputs {
                depth,
                normals,
                motion,
                history,
                pyramid: graph.import_filled("last pyramid", pyramid),
            };
            reflections::passes(graph, screen, pipelines, size, inputs)
        });
        reads.extend(reflections);
        graph.pass(
            PassSpec {
                label: "scene",
                colors: vec![ColorOutput::new(hdr)],
                depth: Some(depth),
                reads,
            },
            move |pass, views| {
                let found = |id: Option<TextureId>, nothing: usize| {
                    let view = id.map_or(&self.textures[nothing].view, |id| views.get(id));
                    wgpu::BindingResource::TextureView(view)
                };
                let nothing = if tracer.is_some() { CLEAR } else { WHITE };
                let found = [found(occlusion, nothing), found(reflections, CLEAR)];
                let device = &screen.gpu.device;
                let found = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("found"),
                    layout: &self.layouts.found,
                    entries: &[0, 1].map(|index| wgpu::BindGroupEntry {
                        binding: index as u32,
                        resource: found[index].clone(),
                    }),
                });
                pass.set_bind_group(0, lit, &[]);
                pass.set_bind_group(2, &found, &[]);
                let mesh = |faces| match traced {
                    Some((_, pipelines)) => pipelines.meshes.get(faces),
                    None => pipelines.mesh(faces),
                };
                self.draw_scene(pass, is_in_view, mesh, &pipelines.sky);
            },
        );
    }

    /// In place of [`Renderer::surface_passes`], some of the paths of a reference.
    /// The last ones leave the picture.
    fn path_passes<'f>(
        &'f self,
        graph: &mut Graph<'f>,
        screen: Screen<'f>,
        reads: Vec<TextureId>,
        surfaces: &Surfaces<'f>,
        paths: Paths,
    ) {
        let (Some(reference), Some(pipelines), Some(world)) = (
            &self.reference,
            &self.path_pipelines,
            self.rays.as_ref().and_then(Rays::bind_group),
        ) else {
            return;
        };
        let &Surfaces {
            size, depth, hdr, ..
        } = surfaces;
        let picture = graph.texture(TextureSpec {
            label: "paths",
            size,
            format: SUM_FORMAT,
            samples: 1,
        });
        graph.pass(
            PassSpec {
                label: "paths",
                colors: vec![ColorOutput::new(picture)],
                depth: Some(depth),
                reads,
            },
            move |pass, _| {
                pass.set_bind_group(0, &reference.scene, &[]);
                pass.set_bind_group(2, world, &[]);
                let mesh = |faces| pipelines.meshes.get(faces);
                self.draw_scene(pass, is_in_view, mesh, &pipelines.sky);
            },
        );
        let textures = [depth, picture, hdr];
        reference.join(graph, screen.gpu, pipelines, world, textures, paths.is_last);
    }

    /// What traces the rays of the current frame, if it does.
    fn traced(&self) -> Option<(&Rays, &RayPipelines)> {
        let rays = self.rays.as_ref().filter(|_| self.is_traced);
        rays.zip(self.ray_pipelines.as_ref())
    }

    /// Adds the passes that find what the sky and the lights give, before any
    /// surface receives it, and returns what they write.
    fn light_passes<'f>(&'f self, graph: &mut Graph<'f>, sky: &Sky) -> Vec<TextureId> {
        let globals = &self.globals_bind_group;
        let mut written = self
            .environment
            .passes(graph, &self.pipelines, globals, sky);
        let mut shadows = |label, maps: &'f MapArray, first: usize, views: &'f [ShadowView]| {
            for (index, (view, layer)) in views.iter().zip(&maps.layers).enumerate() {
                let map = graph.import(label, layer);
                written.push(map);
                let spec = PassSpec {
                    label,
                    colors: Vec::new(),
                    depth: Some(map),
                    reads: Vec::new(),
                };
                graph.pass(spec, move |pass, _| {
                    self.draw_shadows(pass, view, first + index);
                });
            }
        };
        let ShadowMaps { sun, local, .. } = &self.shadow_maps;
        if let (Some(cascades), Some(sun)) = (&self.cascades, sun) {
            shadows("sun shadows", sun, 0, cascades);
        }
        if let Some(local) = local {
            shadows("local shadows", local, CASCADES, &self.local_shadows);
        }
        written
    }

    /// Sends what goes over the finished picture.
    fn upload_flat(&mut self, gpu: &Gpu, scene: &Scene, viewpoint: &Viewpoint) {
        let mut has_foreign = false;
        let index = |image: SpriteImageId| {
            let index = self.id.index(image.0);
            has_foreign |= index.is_none();
            index
        };
        let matrix = &viewpoint.view_projection;
        self.sprites.prepare(gpu, &scene.sprites, matrix, index);
        if has_foreign {
            self.report_foreign_handle();
        }
        self.overlay.prepare(gpu, &scene.overlay, viewpoint.output);
    }

    /// Sends everything about the 3D scene but the globals, which it returns.
    fn upload(&mut self, gpu: &Gpu, scene: &Scene, viewpoint: &Viewpoint) -> Globals {
        let aspect = viewpoint.aspect();
        let clusters = clusters::assign(&scene.camera, aspect, &scene.lights);
        self.upload_lamps(gpu, &scene.lights, &clusters);
        let listed = self.list_draws(scene);
        for draw in &mut self.draws {
            let matrix = viewpoint.view_projection * draw.transform;
            draw.in_view = draw.sight != Sight::Others && visible(&matrix, &draw.bounds);
        }
        self.cascades = cascades(&scene.camera, aspect, &scene.sun, &listed.casters);
        let baked = self.baked_index(scene.light);
        self.upload_draws(gpu, &listed, baked);
        Globals::new(
            scene,
            viewpoint,
            &clusters,
            self.cascades.as_ref(),
            &self.local_shadows,
        )
    }

    /// Sends the lamps of the clusters and chooses which have shadows.
    fn upload_lamps(&mut self, gpu: &Gpu, all: &[Light], clusters: &Clusters) {
        if clusters.overflow && !self.excess_lights_reported {
            self.excess_lights_reported = true;
            tracing::error!(
                "more than {MAX_LIGHTS} lights are in view; the last ones of the scene are not \
                 drawn. Remove some or shorten their range"
            );
        }
        self.local_shadows.clear();
        let mut lights = Vec::with_capacity(clusters.lights.len());
        let mut without_shadows = 0;
        for light in clusters.lights.iter().map(|&index| &all[index]) {
            let mut shadow = None;
            if light.shadows {
                let views = local_views(light);
                let first = self.local_shadows.len();
                if first + views.len() <= LOCAL_MAPS {
                    shadow = views.first().map(|view| (first, view.texel));
                    self.local_shadows.extend(views);
                } else {
                    without_shadows += 1;
                }
            }
            lights.push(GpuLight::new(light, shadow));
        }
        if without_shadows > 0 && !self.excess_shadows_reported {
            self.excess_shadows_reported = true;
            tracing::warn!(
                "{without_shadows} of the lights in view shine without shadows: there are \
                 {LOCAL_MAPS} shadow maps, a spot takes 1 and a point light 6. Turn off the \
                 shadows of the least important ones or make them spots"
            );
        }
        let write = |buffer, data| gpu.queue.write_buffer(buffer, 0, data);
        write(&self.lights.lights, bytemuck::cast_slice(&lights));
        write(&self.lights.masks, bytemuck::cast_slice(&clusters.masks));
    }

    /// Fills [`Renderer::draws`] with what the scene has.
    fn list_draws(&mut self, scene: &Scene) -> Listed {
        let joints = self.list_joints(&scene.poses);
        let mut instances = Vec::with_capacity(scene.objects.len() + scene.meshes.len());
        self.draws.clear();
        for object in &scene.objects {
            let mesh = shape_index(object.shape);
            self.draws.push(Draw {
                mesh,
                material: PLAIN_MATERIAL,
                faces: Faces {
                    mirrored: is_mirrored(object.transform),
                    double_sided: false,
                },
                has_holes: false,
                transform: object.transform,
                bounds: self.meshes[mesh].bounds,
                bent: None,
                sight: object.sight,
                in_view: false,
            });
            let previous = self
                .temporal
                .previous_transform(object.key, object.transform);
            instances.push(Instance::from_object(object, previous));
        }
        for mesh in &scene.meshes {
            let Some(mut draw) = self.mesh_draw(mesh) else {
                continue;
            };
            let previous = self.temporal.previous_transform(mesh.key, mesh.transform);
            let mut instance = Instance::from_mesh(mesh.transform, previous);
            if let Some(size) = self.materials[draw.material].size {
                // A skeleton may bring a scale of its own, as from centimeters.
                let pose = mesh.pose.and_then(|index| scene.poses.get(index));
                let pose = pose.filter(|_| self.meshes[draw.mesh].skin.is_some());
                let first = pose.and_then(|pose| pose.joints.first());
                let whole = first.map_or(mesh.transform, |joint| mesh.transform * *joint);
                instance = instance.tiled(self.tiling(draw.mesh, &whole, size));
            }
            if let Some((bounds, first)) = self.bend(scene, mesh, draw.mesh, &joints) {
                draw.bounds = bounds;
                draw.bent = Some(first);
                instance = instance.bent(first);
            }
            self.draws.push(draw);
            instances.push(instance);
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
        let mut casters = Aabb::EMPTY;
        for draw in &self.draws {
            let around = draw.bounds.transformed(&draw.transform);
            if around.is_finite() {
                casters = casters.join(&around);
            }
        }
        Listed {
            instances,
            joints: joints.all,
            casters,
        }
    }

    fn list_joints(&mut self, poses: &[Pose]) -> Joints {
        let (mut all, mut last, mut starts) = (Vec::new(), Vec::new(), Vec::new());
        for pose in poses {
            if 2 * (all.len() + pose.joints.len()) > self.max_joints {
                self.report_pose(format_args!(
                    "the poses of the scene have more joints than the {} this GPU takes",
                    self.max_joints / 2
                ));
                break;
            }
            starts.push(all.len());
            all.extend_from_slice(&pose.joints);
            last.extend_from_slice(self.temporal.previous_pose(pose));
        }
        all.append(&mut last);
        Joints { all, starts }
    }

    /// The box around a mesh in the pose of `instance`, and what
    /// [`Instance::bent`] needs. `None` if it does not bend.
    fn bend(
        &mut self,
        scene: &Scene,
        instance: &MeshInstance,
        mesh: usize,
        joints: &Joints,
    ) -> Option<(Aabb, [usize; 3])> {
        let skin = self.meshes[mesh].skin.as_ref()?;
        let index = instance.pose?;
        let needed = skin.joint_count();
        let pose = scene.poses.get(index);
        let found = pose.map_or(0, |pose| pose.joints.len());
        let (Some(pose), Some(&start)) =
            (pose.filter(|_| found >= needed), joints.starts.get(index))
        else {
            self.report_pose(format_args!(
                "a mesh needs {needed} joints and pose {index} of the scene has {found}"
            ));
            return None;
        };
        let last = start + joints.all.len() / 2;
        Some((skin.posed_bounds(&pose.joints), [skin.first, start, last]))
    }

    fn report_pose(&mut self, problem: std::fmt::Arguments<'_>) {
        if !self.pose_reported {
            self.pose_reported = true;
            tracing::error!(
                "{problem}; what is left without a pose is drawn as modeled. Give each skinned \
                 mesh a pose with all of its joints"
            );
        }
    }

    /// Sends what the draws and the shadow maps need, and binds it along with the
    /// baked light at this position.
    fn upload_draws(&mut self, gpu: &Gpu, listed: &Listed, baked: usize) {
        let views = self.cascades.iter().flatten().zip(0..);
        let local_views = self.local_shadows.iter().zip(CASCADES..);
        for (view, index) in views.chain(local_views) {
            gpu.queue.write_buffer(
                &self.shadow_views,
                (index * SHADOW_VIEW_STRIDE) as u64,
                bytemuck::bytes_of(&view.view_projection),
            );
        }
        let has_new_maps = self.shadow_maps.prepare(
            &gpu.device,
            self.cascades.is_some(),
            !self.local_shadows.is_empty(),
        );
        let has_new_light = baked != self.baked_in_use;
        self.baked_in_use = baked;
        let needed = listed.instances.len().max(1);
        let needed_joints = listed.joints.len().max(1);
        if has_new_maps
            || has_new_light
            || needed > self.instances.capacity
            || needed_joints > self.instances.joint_capacity
        {
            let grown = |needed: usize, capacity: usize, max: usize| {
                needed.max(capacity).next_power_of_two().min(max)
            };
            self.instances = InstanceBuffer::new(
                &gpu.device,
                &self.layouts,
                &fixed_inputs(
                    &self.globals,
                    &self.environment,
                    &self.lights,
                    &self.shadow_maps,
                    &self.baked[self.baked_in_use],
                ),
                &self.shadow_views,
                &self.influence_buffer,
                [
                    grown(needed, self.instances.capacity, self.max_instances),
                    grown(
                        needed_joints,
                        self.instances.joint_capacity,
                        self.max_joints,
                    ),
                ],
            );
        }
        let write = |buffer, data| gpu.queue.write_buffer(buffer, 0, data);
        write(
            &self.instances.buffer,
            bytemuck::cast_slice(&listed.instances),
        );
        write(&self.instances.joints, bytemuck::cast_slice(&listed.joints));
    }

    fn baked_index(&mut self, light: Option<LightHandle>) -> usize {
        let Some(light) = light else { return NO_LIGHT };
        self.id.index(light.0).unwrap_or_else(|| {
            self.report_foreign_handle();
            NO_LIGHT
        })
    }

    fn report_foreign_handle(&mut self) {
        if !self.foreign_handle_reported {
            self.foreign_handle_reported = true;
            tracing::error!(
                "the scene has meshes, materials, sprite images or baked light made by another \
                 renderer, which are left out. Add them to the renderer that draws the scene"
            );
        }
    }

    /// What `surface_uv` of `common.wgsl` needs for textures of `size` meters.
    fn tiling(&self, mesh: usize, transform: &Mat4, size: f32) -> Vec4 {
        let sides = [transform.x_axis, transform.y_axis, transform.z_axis];
        let scale = Vec3::from_array(sides.map(|side| side.truncate().length()));
        let mean = (scale.x * scale.y * scale.z).cbrt();
        let times = match mesh {
            CUBE | PLANE => (scale / size).extend(1.0),
            SPHERE => {
                // Whole turns, or the ends would not meet.
                let around = PI * mean / size;
                Vec4::new(around.round().max(1.0), around / 2.0, 0.0, 0.0)
            }
            _ => match self.meshes[mesh].texture_side {
                0.0 => Vec4::new(1.0, 1.0, 0.0, 0.0),
                side => Vec4::new(side * mean / size, side * mean / size, 0.0, 0.0),
            },
        };
        if times.is_finite() { times } else { Vec4::ZERO }
    }

    fn mesh_draw(&mut self, instance: &MeshInstance) -> Option<Draw> {
        let mesh = self.id.index(instance.mesh.0);
        let material = self.material_slots.index(self.id, instance.material.0);
        let (Some(mesh), Some(material)) = (mesh, material) else {
            // One that was removed is no mistake.
            if mesh.is_none() || !self.id.made(instance.material.0) {
                self.report_foreign_handle();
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
            has_holes: self.materials[material].has_holes,
            transform: instance.transform,
            bounds: self.meshes[mesh].bounds,
            bent: None,
            sight: instance.sight,
            in_view: false,
        })
    }

    /// Draws what is visible with one pipeline for each kind of mesh, and the
    /// sky behind it. Group 0 must already be set.
    fn draw_scene<'p>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        is_visible: impl Fn(&Draw) -> bool,
        mesh_pipeline: impl Fn(Faces) -> &'p wgpu::RenderPipeline,
        sky_pipeline: &wgpu::RenderPipeline,
    ) {
        for (draw, instance) in self.draws.iter().zip(0..) {
            if !is_visible(draw) {
                continue;
            }
            let mesh = &self.meshes[draw.mesh];
            pass.set_pipeline(mesh_pipeline(draw.faces));
            pass.set_bind_group(1, &self.materials[draw.material].bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, instance..instance + 1);
        }
        pass.set_pipeline(sky_pipeline);
        // The sky shares the layout, so a material must be set even if unused.
        pass.set_bind_group(1, &self.materials[PLAIN_MATERIAL].bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Draws what blocks the light of a shadow map, whose matrix is at `index` of
    /// the buffer.
    fn draw_shadows(&self, pass: &mut wgpu::RenderPass<'_>, view: &ShadowView, index: usize) {
        let offset = (index * SHADOW_VIEW_STRIDE) as u32;
        pass.set_bind_group(0, &self.instances.shadow_bind_group, &[offset]);
        for (draw, instance) in self.draws.iter().zip(0..) {
            if draw.sight == Sight::Camera
                || !visible(&(view.view_projection * draw.transform), &draw.bounds)
            {
                continue;
            }
            let mesh = &self.meshes[draw.mesh];
            let material = &self.materials[draw.material];
            pass.set_pipeline(if draw.has_holes {
                &self.pipelines.shadow_cutout
            } else {
                &self.pipelines.shadow
            });
            pass.set_bind_group(1, &material.bind_group, &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, instance..instance + 1);
        }
    }
}

fn shape_index(shape: Shape) -> usize {
    match shape {
        Shape::Cube => CUBE,
        Shape::Sphere => SPHERE,
        Shape::Plane => PLANE,
    }
}

/// Whether nothing in 3D is drawn.
fn is_flat(view: View<'_>) -> bool {
    matches!(view, View::Scene(scene) if scene.backdrop.is_some())
}

/// What is drawn, one after the other, for a single picture of `size`.
fn pictures_of(
    view: View<'_>,
    purpose: Purpose,
    size: (u32, u32),
    is_traced: bool,
    resolution: Resolution,
) -> Vec<(Step, Order)> {
    let still = |sample, has_last| Step::Still { sample, has_last };
    let steps: Vec<_> = match (view, purpose) {
        // The pictures of a still one would all be the same.
        _ if is_flat(view) => vec![(Step::Frame, None)],
        (View::Triangle, _) | (_, Purpose::Frame) => vec![(Step::Frame, None)],
        (View::Scene(scene), Purpose::Still) => {
            let effects = scene.effects;
            let warm_up = match is_traced {
                true if effects.ambient_occlusion => TRACED_WARM_UP,
                false if effects.reflections => WARM_UP,
                _ => 0,
            };
            let first = (0..warm_up).map(|picture| (picture, picture > 0));
            let rest = (0..still_samples(resolution)).map(|sample| (sample, warm_up + sample > 0));
            let all = first.chain(rest);
            all.map(|(sample, has_last)| (still(sample, has_last), None))
                .collect()
        }
        (View::Scene(_), Purpose::Reference(samples)) => {
            reference::split(samples, STILL_SAMPLES, size)
                .into_iter()
                .map(|(place, paths)| (still(place, place > 0), Some(paths)))
                .collect()
        }
    };
    let count = steps.len();
    let ordered = steps.into_iter().enumerate().map(|(index, (step, paths))| {
        let order = Order {
            is_first: index == 0,
            is_last: index + 1 == count,
            paths,
        };
        (step, order)
    });
    ordered.collect()
}

/// How many `T` the shaders can read from one buffer.
fn max_in_buffer<T>(limits: &wgpu::Limits) -> usize {
    let bytes = limits
        .max_buffer_size
        .min(limits.max_storage_buffer_binding_size);
    // Indices have 32 bits.
    (bytes / size_of::<T>() as u64).min(u64::from(u32::MAX)) as usize
}

/// Has room for one even if there are none, as an empty buffer cannot be bound.
fn influence_buffer(gpu: &Gpu, influences: &[Influence]) -> wgpu::Buffer {
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("influences"),
        size: (influences.len().max(1) * size_of::<Influence>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    gpu.queue
        .write_buffer(&buffer, 0, bytemuck::cast_slice(influences));
    buffer
}

/// Lamps and the clusters they reach.
struct LightBuffers {
    lights: wgpu::Buffer,
    masks: wgpu::Buffer,
}

impl LightBuffers {
    fn new(device: &wgpu::Device) -> Self {
        let buffer = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            lights: buffer("lights", size_of::<GpuLight>() * MAX_LIGHTS),
            masks: buffer("clusters", size_of::<Mask>() * CLUSTERS),
        }
    }
}

/// What the scene shaders read besides the instances and their joints, whose
/// buffers grow.
fn fixed_inputs<'a>(
    globals: &'a wgpu::Buffer,
    environment: &'a Environment,
    lights: &'a LightBuffers,
    shadow_maps: &'a ShadowMaps,
    baked: &'a Baked,
) -> Vec<wgpu::BindGroupEntry<'a>> {
    let [sky, brdf, sampler] = environment.resources();
    let [sun_shadows, local_shadows] = shadow_maps.views();
    let [irradiance, distances, reflections, baked] = baked.resources();
    [
        (0, globals.as_entire_binding()),
        (2, lights.lights.as_entire_binding()),
        (3, lights.masks.as_entire_binding()),
        (4, sky),
        (5, brdf),
        (6, sampler),
        (7, wgpu::BindingResource::TextureView(sun_shadows)),
        (8, wgpu::BindingResource::TextureView(local_shadows)),
        (9, wgpu::BindingResource::Sampler(&shadow_maps.sampler)),
        (10, irradiance),
        (11, distances),
        (12, reflections),
        (13, baked),
    ]
    .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
    .to_vec()
}

struct InstanceBuffer {
    buffer: wgpu::Buffer,
    /// [`Joints::all`]
    joints: wgpu::Buffer,
    influences: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    shadow_bind_group: wgpu::BindGroup,
    capacity: usize,
    joint_capacity: usize,
}

impl InstanceBuffer {
    fn new(
        device: &wgpu::Device,
        layouts: &Layouts,
        fixed_inputs: &[wgpu::BindGroupEntry<'_>],
        shadow_views: &wgpu::Buffer,
        influences: &wgpu::Buffer,
        [capacity, joint_capacity]: [usize; 2],
    ) -> Self {
        let storage = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let buffer = storage("instances", capacity * size_of::<Instance>());
        let joints = storage("joints", joint_capacity * size_of::<Mat4>());
        let own = own_inputs(&buffer, influences, &joints);
        let bind_group = bind_scene(device, layouts, fixed_inputs, &own);
        let view = wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: shadow_views,
                offset: 0,
                size: wgpu::BufferSize::new(size_of::<Mat4>() as u64),
            }),
        };
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow map"),
            layout: &layouts.shadow,
            entries: &[&[view][..], &own].concat(),
        });
        Self {
            buffer,
            joints,
            influences: influences.clone(),
            bind_group,
            shadow_bind_group,
            capacity,
            joint_capacity,
        }
    }

    /// Like its own bind group, but with other inputs.
    fn bind(
        &self,
        device: &wgpu::Device,
        layouts: &Layouts,
        fixed_inputs: &[wgpu::BindGroupEntry<'_>],
    ) -> wgpu::BindGroup {
        let own = own_inputs(&self.buffer, &self.influences, &self.joints);
        bind_scene(device, layouts, fixed_inputs, &own)
    }
}

/// What the vertex shaders read of each instance, in the scene and in shadow
/// maps.
fn own_inputs<'a>(
    instances: &'a wgpu::Buffer,
    influences: &'a wgpu::Buffer,
    joints: &'a wgpu::Buffer,
) -> [wgpu::BindGroupEntry<'a>; 3] {
    [(1, instances), (14, influences), (15, joints)].map(|(binding, buffer)| wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    })
}

fn bind_scene(
    device: &wgpu::Device,
    layouts: &Layouts,
    fixed_inputs: &[wgpu::BindGroupEntry<'_>],
    own_inputs: &[wgpu::BindGroupEntry<'_>],
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene"),
        layout: &layouts.scene,
        entries: &[fixed_inputs, own_inputs].concat(),
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use glam::{Mat4, Vec3};

    use super::*;
    use crate::offscreen::extent;
    use crate::{Filter, Object, OffscreenTarget, Projection};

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
            for (name, contents) in [
                ("common.wgsl", COMMON),
                ("sky.wgsl", SKY),
                ("brdf.wgsl", include_str!("shaders/brdf.wgsl")),
                ("environment.wgsl", ENVIRONMENT),
                ("baked.wgsl", BAKED),
                ("lights.wgsl", LIGHTS),
                ("material.wgsl", MATERIAL),
                ("shadows.wgsl", include_str!("shaders/shadows.wgsl")),
                ("shadow_map.wgsl", SHADOW_MAP),
                ("prepass.wgsl", PREPASS),
                ("scene.wgsl", SCENE),
                ("capture.wgsl", CAPTURE),
                ("probes.wgsl", PROBES),
                ("screen.wgsl", include_str!("shaders/screen.wgsl")),
                ("view.wgsl", include_str!("shaders/view.wgsl")),
                ("occlusion.wgsl", OCCLUSION),
                ("reflections.wgsl", REFLECTIONS),
                ("fog.wgsl", FOG),
                ("temporal.wgsl", TEMPORAL),
                ("upscale.wgsl", UPSCALE),
                ("bloom.wgsl", BLOOM),
                ("tonemap.wgsl", TONEMAP),
                ("sprites.wgsl", SPRITES),
                ("overlay.wgsl", OVERLAY),
                ("triangle.wgsl", include_str!("shaders/triangle.wgsl")),
                ("rays_enable.wgsl", include_str!("shaders/rays_enable.wgsl")),
                ("rays.wgsl", include_str!("shaders/rays.wgsl")),
                ("bend.wgsl", include_str!("shaders/bend.wgsl")),
                ("surface.wgsl", include_str!("shaders/surface.wgsl")),
                (
                    "indirect_baked.wgsl",
                    include_str!("shaders/indirect_baked.wgsl"),
                ),
                (
                    "indirect_traced.wgsl",
                    include_str!("shaders/indirect_traced.wgsl"),
                ),
                ("ray_probes.wgsl", include_str!("shaders/ray_probes.wgsl")),
                ("ray_pixels.wgsl", include_str!("shaders/ray_pixels.wgsl")),
                ("ray_diffuse.wgsl", include_str!("shaders/ray_diffuse.wgsl")),
                ("ray_mirror.wgsl", include_str!("shaders/ray_mirror.wgsl")),
                ("paths.wgsl", include_str!("shaders/paths.wgsl")),
                ("path_scene.wgsl", include_str!("shaders/path_scene.wgsl")),
                ("path_sum.wgsl", include_str!("shaders/path_sum.wgsl")),
            ] {
                folder.write(name, contents);
            }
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

    const COMMON: &str = include_str!("shaders/common.wgsl");
    const SKY: &str = include_str!("shaders/sky.wgsl");
    const ENVIRONMENT: &str = include_str!("shaders/environment.wgsl");
    const BAKED: &str = include_str!("shaders/baked.wgsl");
    const LIGHTS: &str = include_str!("shaders/lights.wgsl");
    const MATERIAL: &str = include_str!("shaders/material.wgsl");
    const SHADOW_MAP: &str = include_str!("shaders/shadow_map.wgsl");
    const PREPASS: &str = include_str!("shaders/prepass.wgsl");
    const OCCLUSION: &str = include_str!("shaders/occlusion.wgsl");
    const REFLECTIONS: &str = include_str!("shaders/reflections.wgsl");
    const FOG: &str = include_str!("shaders/fog.wgsl");
    const TEMPORAL: &str = include_str!("shaders/temporal.wgsl");
    const UPSCALE: &str = include_str!("shaders/upscale.wgsl");
    const BLOOM: &str = include_str!("shaders/bloom.wgsl");
    const SCENE: &str = include_str!("shaders/scene.wgsl");
    const CAPTURE: &str = include_str!("shaders/capture.wgsl");
    const PROBES: &str = include_str!("shaders/probes.wgsl");
    const TONEMAP: &str = include_str!("shaders/tonemap.wgsl");
    const SPRITES: &str = include_str!("shaders/sprites.wgsl");
    const OVERLAY: &str = include_str!("shaders/overlay.wgsl");

    /// A shader with a replaced part, which must exist.
    fn edited(shader: &str, from: &str, to: &str) -> String {
        assert!(shader.contains(from), "{from}");
        shader.replace(from, to)
    }

    /// The sky shader with a single color.
    fn sky_of(color: &str) -> String {
        edited(
            SKY,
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
            ..Default::default()
        });
        let mut look = || {
            wait_for_next_look();
            draw(&gpu, &mut renderer, View::Scene(&scene))
        };
        let corner = |image: &RgbaImage| image.get_pixel(1, 1).0;
        let original = look();

        // The tone curve changes the numbers, but not which channel is on.
        folder.write("sky.wgsl", sky_of("1.0, 0.0, 0.0"));
        let red = look();
        let [r, g, b, _] = corner(&red);
        assert!(r > 200 && g < 60 && b < 60, "{r} {g} {b}");
        assert_ne!(corner(&original), corner(&red));

        // Any shader accepted from now on would paint the sky green.
        folder.write("sky.wgsl", sky_of("0.0, 1.0, 0.0"));
        let scene = |from: &str, to: &str| ("scene.wgsl", edited(SCENE, from, to).into_bytes());
        let common = |from: &str, to: &str| ("common.wgsl", edited(COMMON, from, to).into_bytes());
        let material =
            |from: &str, to: &str| ("material.wgsl", edited(MATERIAL, from, to).into_bytes());
        let shadow_map =
            |from: &str, to: &str| ("shadow_map.wgsl", edited(SHADOW_MAP, from, to).into_bytes());
        let tonemap =
            |from: &str, to: &str| ("tonemap.wgsl", edited(TONEMAP, from, to).into_bytes());
        let mut cut_character = SCENE.as_bytes().to_vec();
        cut_character.extend("// \u{e9}".as_bytes().split_last().unwrap().1);
        for (mistake, (file, contents)) in [
            ("empty", ("scene.wgsl", Vec::new())),
            ("empty common", ("common.wgsl", Vec::new())),
            (
                "truncated",
                ("scene.wgsl", SCENE.as_bytes()[..SCENE.len() / 2].to_vec()),
            ),
            ("cut in a character", ("scene.wgsl", cut_character)),
            ("syntax", scene("fn fs_main(", "fn fs_main((")),
            ("type", scene("var color = ", "var color: u32 = ")),
            ("entry point", scene("fn fs_main(", "fn renamed(")),
            ("vertex input", scene("@location(2) uv", "@location(5) uv")),
            (
                "binding",
                material("@group(1) @binding(8)", "@group(1) @binding(9)"),
            ),
            (
                "larger globals",
                common("    ground: vec4f,", "    ground: vec4f, more: vec4f,"),
            ),
            (
                "larger instance",
                common("    options: vec4f,", "    options: vec4f, more: vec4f,"),
            ),
            (
                "larger material",
                material(
                    "    alpha_cutoff: f32,",
                    "    alpha_cutoff: f32, more: vec4f,",
                ),
            ),
            (
                "prepass output",
                (
                    "prepass.wgsl",
                    edited(PREPASS, "motion: vec2f,", "motion: vec2u,").into_bytes(),
                ),
            ),
            (
                "occlusion entry",
                (
                    "occlusion.wgsl",
                    edited(OCCLUSION, "fn fs_blur(", "fn renamed(").into_bytes(),
                ),
            ),
            (
                "reflections entry",
                (
                    "reflections.wgsl",
                    edited(REFLECTIONS, "fn fs_main(", "fn renamed(").into_bytes(),
                ),
            ),
            (
                "fog entry",
                (
                    "fog.wgsl",
                    edited(FOG, "fn fs_blend(", "fn renamed(").into_bytes(),
                ),
            ),
            (
                "temporal entry",
                (
                    "temporal.wgsl",
                    edited(TEMPORAL, "fn fs_main(", "fn renamed(").into_bytes(),
                ),
            ),
            (
                "upscale entry",
                (
                    "upscale.wgsl",
                    edited(UPSCALE, "fn fs_upscale(", "fn renamed(").into_bytes(),
                ),
            ),
            (
                "bloom entry",
                (
                    "bloom.wgsl",
                    edited(BLOOM, "fn fs_up(", "fn renamed(").into_bytes(),
                ),
            ),
            (
                "environment entry",
                (
                    "environment.wgsl",
                    edited(ENVIRONMENT, "fn fs_brdf(", "fn renamed(").into_bytes(),
                ),
            ),
            (
                "capture entry",
                (
                    "capture.wgsl",
                    edited(CAPTURE, "fn fs_capture(", "fn renamed(").into_bytes(),
                ),
            ),
            (
                "probes syntax",
                (
                    "probes.wgsl",
                    edited(PROBES, "fn fs_blur(", "fn fs_blur((").into_bytes(),
                ),
            ),
            (
                "larger light",
                (
                    "lights.wgsl",
                    edited(LIGHTS, "    range: f32,", "    range: f32, more: vec4f,").into_bytes(),
                ),
            ),
            (
                "larger baked light",
                (
                    "baked.wgsl",
                    edited(
                        BAKED,
                        "    box_count: vec4u,",
                        "    box_count: vec4u, more: vec4f,",
                    )
                    .into_bytes(),
                ),
            ),
            (
                "sprites input",
                (
                    "sprites.wgsl",
                    edited(SPRITES, "@location(4) detail", "@location(5) detail").into_bytes(),
                ),
            ),
            (
                "overlay entry",
                (
                    "overlay.wgsl",
                    edited(OVERLAY, "fn fs_main(", "fn renamed(").into_bytes(),
                ),
            ),
            ("shadow entry", shadow_map("fn fs_cutout(", "fn renamed(")),
            (
                "larger light view",
                shadow_map("light_view: mat4x4f", "light_view: array<mat4x4f, 2>"),
            ),
            ("tonemap syntax", tonemap("fn fs_main(", "fn fs_main((")),
            (
                "tonemap input",
                tonemap(
                    "var hdr: texture_2d<f32>",
                    "var hdr: texture_multisampled_2d<f32>",
                ),
            ),
        ] {
            let good = std::fs::read(folder.0.join(file)).unwrap();
            folder.write(file, contents);
            assert!(look() == red, "{mistake}");
            folder.write(file, good);
        }
        std::fs::remove_file(folder.0.join("tonemap.wgsl")).unwrap();
        assert!(look() == red, "missing file");

        folder.write("tonemap.wgsl", TONEMAP);
        let [r, g, b, _] = corner(&look());
        assert!(r < 100 && g > 200 && b < 100, "{r} {g} {b}");

        // The light of the sky follows its shader too.
        let color = "fn sky_color(direction: vec3f) -> vec3f {";
        let dark = format!("{color} if direction.y < 9.0 {{ return vec3f(0.0); }}");
        folder.write("sky.wgsl", edited(SKY, color, &dark));
        let middle = |image: &RgbaImage| image.get_pixel(16, 16).0;
        assert_ne!(middle(&look()), middle(&original));
        folder.write("sky.wgsl", SKY);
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

    /// Resizing a window must not pile up the textures of every size.
    #[test]
    fn temporary_textures_are_reused_and_follow_the_size() {
        let Some(gpu) = open_gpu() else { return };
        let mut renderer = Renderer::with_shader_folder(&gpu, OffscreenTarget::FORMAT, None);
        let scene = Scene::default();
        let mut textures = |side, view| {
            OffscreenTarget::new(&gpu, side, side)
                .unwrap()
                .frame(&gpu, &mut renderer, view)
                .unwrap();
            renderer.pool.views()
        };
        let first = textures(32, View::Scene(&scene));
        // Depth, normals, motion, occlusion before and after its blur, the same
        // of reflections, light, and 4 pictures of bloom.
        assert_eq!(first.len(), 12);
        assert!(textures(32, View::Scene(&scene)) == first);
        for side in 33..40 {
            assert_eq!(textures(side, View::Scene(&scene)).len(), 12);
        }
        assert_eq!(textures(39, View::Triangle).len(), 1);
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
            ..Default::default()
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

    /// The same for joints: the poses that do not fit are left out.
    #[test]
    fn scenes_beyond_the_joint_limit_are_cut() {
        let Some(gpu) = open_gpu() else { return };
        let mut renderer = Renderer::with_shader_folder(&gpu, OffscreenTarget::FORMAT, None);
        let joints = [VertexJoints {
            joints: [1, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        }; 4];
        let mesh = renderer
            .add_skinned_mesh(&gpu, &MeshData::plane(), &joints)
            .unwrap();
        let material = renderer.add_material(&gpu, Default::default()).unwrap();
        renderer.max_joints = 11;
        let moved = |x| Pose {
            key: 0,
            joints: vec![Mat4::from_translation(Vec3::X * x); 2],
        };
        let mut scene = Scene {
            poses: vec![moved(5.0), moved(6.0), moved(7.0)],
            ..Default::default()
        };
        scene.meshes = (0..3)
            .map(|pose| MeshInstance {
                mesh,
                material,
                transform: Mat4::IDENTITY,
                key: 0,
                pose: Some(pose),
                sight: Default::default(),
            })
            .collect();
        draw(&gpu, &mut renderer, View::Scene(&scene));
        let places: Vec<_> = renderer.draws.iter().map(|d| d.bounds.max.x).collect();
        assert_eq!(places, [5.5, 6.5, 0.5]);
        assert_eq!(renderer.instances.joint_capacity, 8);
    }

    #[test]
    fn poses_are_remembered_until_a_cut() {
        let Some(gpu) = open_gpu() else { return };
        let mut temporal = Temporal::new(&gpu.device);
        let camera = crate::Camera::default();
        let pose = |key, x, joints| Pose {
            key,
            joints: vec![Mat4::from_translation(Vec3::X * x); joints],
        };
        let mut last = |pose: &Pose, shot| {
            let camera = crate::Camera { shot, ..camera };
            let viewpoint = Viewpoint::new(&camera, (4, 4));
            temporal.begin(&gpu, &viewpoint, false, false);
            let last = temporal.previous_pose(pose).to_vec();
            temporal.advance(Step::Frame, &viewpoint);
            last
        };
        assert_eq!(last(&pose(1, 1.0, 2), 0), pose(1, 1.0, 2).joints, "new");
        assert_eq!(last(&pose(1, 2.0, 2), 0), pose(1, 1.0, 2).joints);
        assert_eq!(last(&pose(1, 3.0, 2), 0), pose(1, 2.0, 2).joints);
        assert_eq!(last(&pose(1, 4.0, 3), 0), pose(1, 4.0, 3).joints, "size");
        assert_eq!(last(&pose(1, 5.0, 3), 1), pose(1, 5.0, 3).joints, "cut");
        assert_eq!(last(&pose(2, 6.0, 3), 1), pose(2, 6.0, 3).joints, "other");
        assert_eq!(last(&pose(1, 7.0, 3), 1), pose(1, 7.0, 3).joints, "gone");
        assert_eq!(last(&pose(0, 8.0, 3), 1), pose(0, 8.0, 3).joints);
        assert_eq!(last(&pose(0, 9.0, 3), 1), pose(0, 9.0, 3).joints, "no key");
    }

    /// Leaves what a frame makes or fills as a refused one may: textures and
    /// buffers that do not exist, and tables with something else.
    fn break_frame(gpu: &Gpu, renderer: &mut Renderer) {
        let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let nothing = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("refused"),
            size: extent(0, 0),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let nothing = nothing.create_view(&Default::default());
        renderer.pool.replace_views(&nothing);
        renderer.shadow_maps.replace_views(&nothing);
        renderer.temporal.replace_views(&nothing);
        renderer.instances.buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("refused"),
            size: 16,
            usage: wgpu::BufferUsages::empty(),
            mapped_at_creation: false,
        });
        assert!(pollster::block_on(scope.pop()).is_some());

        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        for view in renderer.environment.tables() {
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::GREEN),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        gpu.queue.submit([encoder.finish()]);
    }

    /// The names must not depend on what the GPU can measure.
    #[test]
    fn shaders_that_trace_reload_and_survive_mistakes() {
        let Some(gpu) = ray_tests::open_gpu() else {
            return;
        };
        let scene = Scene {
            objects: vec![Object {
                shape: Shape::Plane,
                transform: Mat4::from_scale(Vec3::splat(20.0)),
                ..Default::default()
            }],
            volume: Some(crate::LightVolume {
                transform: Mat4::from_scale(Vec3::splat(8.0)),
                spacing: 2.0,
            }),
            // The rays of the pixels would only see the sky.
            effects: Effects::NONE,
            ..Default::default()
        };
        let view = View::Scene(&scene);
        let right = include_str!("shaders/ray_probes.wgsl");
        let folder = ShaderFolder::new("rays");
        folder.write("ray_probes.wgsl", "not a shader");
        let mut renderer =
            Renderer::with_shader_folder(&gpu, OffscreenTarget::FORMAT, Some(folder.0.clone()));
        renderer.set_lighting(Lighting::Traced);
        // Nobody knew of the mistake until now.
        let expected = draw(&gpu, &mut renderer, view);
        assert!(renderer.rays.is_some(), "traced with the embedded shaders");

        let red = "return vec4f(9.0, 0.0, 0.0, 1.0);";
        folder.write(
            "ray_probes.wgsl",
            edited(right, "return vec4f(light.rgb, 1.0);", red),
        );
        wait_for_next_look();
        let changed = draw(&gpu, &mut renderer, view);
        assert!(changed != expected);
        folder.write("ray_probes.wgsl", "not a shader");
        wait_for_next_look();
        assert!(draw(&gpu, &mut renderer, view) == changed);
        folder.write("ray_probes.wgsl", right);
        wait_for_next_look();
        assert!(draw(&gpu, &mut renderer, view) == expected);
    }

    #[test]
    fn frames_are_measured_with_and_without_timestamps() {
        let Some(gpu) = open_gpu() else { return };
        let limited = Gpu::headless_with(wgpu::Features::empty()).unwrap();
        let scene = Scene {
            objects: vec![Object {
                shape: Shape::Sphere,
                transform: Mat4::IDENTITY,
                ..Default::default()
            }],
            lights: vec![crate::Light {
                position: Vec3::Y * 3.0,
                color: Vec3::ONE,
                range: 10.0,
                kind: crate::LightKind::Point,
                shadows: true,
            }],
            overlay: crate::Overlay {
                items: vec![crate::OverlayItem::Text {
                    place: Default::default(),
                    size: 300.0,
                    color: glam::Vec4::ONE,
                    text: "ação".into(),
                }],
            },
            ..Default::default()
        };
        for (gpu, can_measure) in [
            (
                &gpu,
                gpu.adapter
                    .features()
                    .contains(wgpu::Features::TIMESTAMP_QUERY),
            ),
            (&limited, false),
        ] {
            let mut renderer = Renderer::with_shader_folder(gpu, OffscreenTarget::FORMAT, None);
            let target = OffscreenTarget::new(gpu, 512, 512).unwrap();
            let picture = |renderer: &mut Renderer| {
                target.capture(gpu, renderer, View::Scene(&scene)).unwrap()
            };
            let expected = picture(&mut renderer);
            assert!(!renderer.profiler.is_ready(), "only made when measuring");

            // The number of passes changes from one frame to the next.
            let names = [
                "sun shadows",
                "local shadows",
                "prepass",
                "occlusion",
                "occlusion blur",
                "reflections",
                "reflections blur",
                "scene",
                "temporal",
                "bloom down",
                "bloom up",
                "tonemap",
                "overlay",
            ];
            for (view, names) in [
                (View::Triangle, &["triangle"][..]),
                (View::Scene(&scene), &names),
                (View::Scene(&scene), &names),
                (View::Triangle, &["triangle"]),
            ] {
                let frame = target.profile(gpu, &mut renderer, view).unwrap();
                let found: Vec<_> = frame.passes.iter().map(|pass| pass.name).collect();
                assert_eq!(found, names);
                let cpu: Duration = frame.passes.iter().map(|pass| pass.cpu).sum();
                assert!(!cpu.is_zero() && cpu <= frame.cpu, "{frame:?}");
                assert_eq!(frame.gpu.is_some(), can_measure);
                let gpu: Option<Duration> = frame.passes.iter().map(|pass| pass.gpu).sum();
                assert_eq!(gpu.is_some(), can_measure);
                if let Some((passes, total)) = gpu.zip(frame.gpu) {
                    assert!(!passes.is_zero() && passes <= total, "{frame:?}");
                    assert!(total < Duration::from_secs(1), "{frame:?}");
                }
            }
            assert!(picture(&mut renderer) == expected);
            // After a failed frame, everything it may have broken is made again.
            break_frame(gpu, &mut renderer);
            renderer.discard_frame();
            assert!(picture(&mut renderer) == expected);
            // Without shadows, no new map causes the rest to be made again.
            let mut plain = scene.clone();
            plain.sun.shadow_distance = 0.0;
            plain.lights.clear();
            let picture = |renderer: &mut Renderer| {
                target.capture(gpu, renderer, View::Scene(&plain)).unwrap()
            };
            let expected = picture(&mut renderer);
            break_frame(gpu, &mut renderer);
            renderer.discard_frame();
            assert!(picture(&mut renderer) == expected);
        }
    }

    #[test]
    fn trying_materials_does_not_fill_the_lists() {
        let Some(gpu) = open_gpu() else { return };
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let image = RgbaImage::from_pixel(4, 4, Rgba([90; 4]));
        let texture = |renderer: &mut Renderer| {
            let data = TextureData {
                image: &image,
                color_space: ColorSpace::Srgb,
                sampling: Sampling::default(),
            };
            renderer.add_texture(&gpu, data).unwrap()
        };
        let with = |texture| MaterialData {
            base_color_texture: Some(texture),
            ..Default::default()
        };
        let first = texture(&mut renderer);
        let material = renderer.add_material(&gpu, with(first)).unwrap();
        let mut current = first;
        for _ in 0..500 {
            let next = texture(&mut renderer);
            renderer
                .replace_material(&gpu, material, with(next))
                .unwrap();
            renderer.remove_texture(current);
            current = next;
        }
        // Those that every renderer has, and the two that take turns.
        assert_eq!((renderer.textures.len(), renderer.materials.len()), (5, 2));

        let revision = renderer.revision;
        // Still in use.
        renderer.remove_texture(current);
        // Already gone.
        renderer.remove_texture(first);
        assert_eq!(renderer.revision, revision);
        renderer.add_material(&gpu, with(current)).unwrap();
        let gone = renderer.add_material(&gpu, with(first));
        assert!(matches!(gone, Err(RenderError::ForeignTexture(_))));
    }

    /// The slots of linear textures do not show their values directly, so this
    /// one goes around the check of [`Renderer::add_material`].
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
                key: 0,
                pose: None,
                sight: Default::default(),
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

    /// What the rays built for the frame that was refused never ran.
    #[cfg(feature = "dlss")]
    #[test]
    fn a_frame_that_dlss_refuses_is_drawn_from_the_start_without_it() {
        let Some(gpu) = open_gpu() else { return };
        if let Some(reason) = gpu.no_dlss() {
            eprintln!("SKIPPED: {reason}");
            return;
        }
        let ball = Object {
            shape: Shape::Sphere,
            transform: Mat4::from_translation(Vec3::NEG_Z * 4.0),
            ..Default::default()
        };
        let scene = Scene {
            objects: vec![ball],
            ..Default::default()
        };
        let target = OffscreenTarget::new(&gpu, 96, 64).unwrap();
        // At the first frame, and with frames before it.
        for before in [0, 2] {
            let [mut own, mut broken] = Upscaler::ALL.map(|upscaler| {
                let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
                renderer.set_lighting(Lighting::Traced);
                renderer.set_resolution(Resolution::Quality);
                renderer.set_upscaler(upscaler);
                renderer
            });
            let frame = |renderer: &mut Renderer| {
                let image = target.frame(&gpu, renderer, View::Scene(&scene));
                image.unwrap()
            };
            for _ in 0..before {
                frame(&mut broken);
                assert_eq!(broken.upscaler_in_use(), Upscaler::Dlss);
            }
            broken.dlss.breaks = true;
            for index in 0..4 {
                let same = frame(&mut own) == frame(&mut broken);
                assert!(same, "frame {index} after {before}");
                assert_eq!(broken.upscaler_in_use(), Upscaler::Own);
            }
        }
    }
}
