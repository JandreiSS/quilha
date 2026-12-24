mod bake;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use glam::Mat4;
use image::{Rgba, RgbaImage};

use crate::baked::Baked;
use crate::bloom;
use crate::bounds::{Aabb, visible};
use crate::clusters::{self, CLUSTERS, Clusters, MAX_LIGHTS, Mask};
use crate::environment::Environment;
use crate::fog;
use crate::graph::{ColorOutput, Graph, GraphError, PassSpec, TextureId, TexturePool, TextureSpec};
use crate::handle::RendererId;
use crate::material::Material;
use crate::mesh::Mesh;
use crate::occlusion;
use crate::pipelines::{
    BakePipelines, DEPTH_FORMAT, Faces, HDR_FORMAT, Layouts, MOTION_FORMAT, NORMAL_FORMAT,
    Pipelines, SAMPLES,
};
use crate::profiler::Profiler;
use crate::reflections;
use crate::screen::Screen;
use crate::shaders::{ShaderSources, ShaderWatch};
use crate::shadows::{
    CASCADES, LOCAL_MAPS, MapArray, ShadowMaps, ShadowView, cascades, local_views,
};
use crate::temporal::{STILL_SAMPLES, Step, Temporal, Viewpoint, WARM_UP};
use crate::texture::{MipmapGenerator, Texture};
use crate::uniforms::{Globals, GpuLight, Instance, is_mirrored};
use crate::{
    BakedLight, ColorSpace, FrameTimings, Gpu, Light, LightHandle, MaterialData, MaterialHandle,
    MeshData, MeshHandle, MeshInstance, RenderError, Sampling, Scene, Shape, Sky, TextureData,
    TextureHandle, View,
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
/// Meshes, textures, materials and baked light added to it live as long as it
/// does.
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
    meshes: Vec<Mesh>,
    textures: Vec<Texture>,
    materials: Vec<Material>,
    baked: Vec<Baked>,
    /// The one bound along with the instances.
    baked_in_use: usize,
    /// What the current frame draws, in the order of the instance buffer.
    draws: Vec<Draw>,
    foreign_handle_reported: bool,
    /// How many instances fit in one buffer of this GPU.
    max_instances: usize,
    excess_reported: bool,
    excess_lights_reported: bool,
    excess_shadows_reported: bool,
}

/// Place of a picture among the ones that make a still one. A frame of a window
/// is both the first and the last.
#[derive(Clone, Copy)]
struct Order {
    is_first: bool,
    is_last: bool,
}

/// Uniforms read at an offset must start at a multiple of this.
const SHADOW_VIEW_STRIDE: usize = 256;

/// The first two are positions in the renderer's lists.
struct Draw {
    mesh: usize,
    material: usize,
    faces: Faces,
    transform: Mat4,
    in_view: bool,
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
            64,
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
            lights,
            shadow_maps,
            shadow_views,
            cascades: None,
            local_shadows: Vec::new(),
            instances,
            meshes,
            textures,
            materials: vec![plain],
            baked,
            baked_in_use: NO_LIGHT,
            draws: Vec::new(),
            foreign_handle_reported: false,
            max_instances: max_instances(&device.limits()),
            excess_reported: false,
            excess_lights_reported: false,
            excess_shadows_reported: false,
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

    /// Sends baked light to the GPU, for [`Scene::light`].
    pub fn add_light(&mut self, gpu: &Gpu, light: &BakedLight) -> Result<LightHandle, RenderError> {
        light.validate()?;
        self.baked.push(gpu.checked(|| Baked::new(gpu, light))?);
        Ok(LightHandle(self.id.handle(self.baked.len() - 1)))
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
                pipelines
            })
            .map_err(|error| format!("{error}\n{}", sources.line_guide()))
        });
        match built {
            Ok(pipelines) => {
                self.pipelines = pipelines;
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
    pub fn render(
        &mut self,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: (u32, u32),
        view: View<'_>,
    ) -> Result<(), RenderError> {
        self.draw(gpu, target, size, view, false, None)
    }

    /// Draws `view` as a picture of its own, which does not depend on what was
    /// drawn before. Takes the time of many frames.
    pub(crate) fn render_still(
        &mut self,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: (u32, u32),
        view: View<'_>,
    ) -> Result<(), RenderError> {
        self.draw(gpu, target, size, view, true, None)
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
        let drawn = self.draw(gpu, target, size, view, false, Some(&mut profiler));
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
        is_still: bool,
        mut profiler: Option<&mut Profiler>,
    ) -> Result<(), RenderError> {
        self.reload_shaders(gpu);
        let prepared = match view {
            View::Triangle => {
                self.temporal.cut();
                None
            }
            View::Scene(scene) => {
                let viewpoint = Viewpoint::new(&scene.camera, size);
                self.temporal.begin(&gpu.device, &viewpoint, is_still);
                Some((self.upload(gpu, scene, &viewpoint), viewpoint))
            }
        };
        let (warm_up, samples) = match view {
            View::Scene(scene) if is_still && scene.effects.reflections => (WARM_UP, STILL_SAMPLES),
            View::Scene(_) if is_still => (0, STILL_SAMPLES),
            _ => (0, 1),
        };
        let pictures = warm_up + samples;
        for picture in 0..pictures {
            let step = if is_still {
                Step::Still {
                    sample: picture.checked_sub(warm_up).unwrap_or(picture),
                    has_last: picture > 0,
                }
            } else {
                Step::Frame
            };
            if let Some((globals, viewpoint)) = &prepared {
                let globals = globals.at(&self.temporal.moment(step, viewpoint));
                // Reaches the GPU along with the next submission.
                gpu.queue
                    .write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
            }
            let order = Order {
                is_first: picture == 0,
                is_last: picture + 1 == pictures,
            };
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            // Out of `self` while the passes borrow it.
            let mut pool = std::mem::take(&mut self.pool);
            let recorded = self.passes(gpu, target, size, view, order).execute(
                gpu,
                &mut pool,
                profiler.as_deref_mut(),
                &mut encoder,
            );
            self.pool = pool;
            recorded.map_err(|error: GraphError| RenderError::Passes(error.to_string()))?;
            gpu.queue.submit([encoder.finish()]);
            if let View::Scene(scene) = view {
                self.environment.set_drawn(&scene.sky);
            }
            if let Some((_, viewpoint)) = &prepared {
                self.temporal.advance(step, viewpoint);
            }
        }
        Ok(())
    }

    /// Makes again what a frame refused by the GPU may have left broken.
    pub(crate) fn discard_frame(&mut self) {
        self.pool = TexturePool::default();
        self.environment.forget();
        self.shadow_maps.forget();
        self.temporal.forget();
        // They are bound along with the instances.
        self.instances.capacity = 0;
    }

    /// Everything a picture draws, from the first pass to `target`.
    fn passes<'f>(
        &'f self,
        gpu: &'f Gpu,
        target: &'f wgpu::TextureView,
        size: (u32, u32),
        view: View<'_>,
        order: Order,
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
            View::Scene(scene) => {
                // Nothing moves between the pictures of a still one, so its
                // later ones find the light ready.
                let mut reads = if order.is_first {
                    self.light_passes(&mut graph, &scene.sky)
                } else {
                    Vec::new()
                };
                let in_view = |draw: &Draw| draw.in_view;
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
                        self.draw_scene(pass, in_view, mesh, &pipelines.sky_prepass);
                    },
                );
                let screen = Screen {
                    gpu,
                    globals: &self.globals_bind_group,
                    sampler: self.environment.sampler(),
                };
                let pipelines = &self.pipelines;
                let occlusion = scene.effects.ambient_occlusion.then(|| {
                    occlusion::passes(&mut graph, screen, pipelines, size, [depth, normals])
                });
                reads.extend(occlusion);
                let [history, joined] = self.temporal.textures();
                let history = graph.import_filled("history", history);
                let joined = graph.import("joined", joined);
                let reflections = scene.effects.reflections.then(|| {
                    let pyramid = self.temporal.whole_pyramid();
                    let inputs = reflections::Inputs {
                        depth,
                        normals,
                        motion,
                        history,
                        pyramid: graph.import_filled("last pyramid", pyramid),
                    };
                    reflections::passes(&mut graph, screen, pipelines, size, inputs)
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
                        let found = [found(occlusion, WHITE), found(reflections, CLEAR)];
                        let found = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("found"),
                            layout: &self.layouts.found,
                            entries: &[0, 1].map(|index| wgpu::BindGroupEntry {
                                binding: index as u32,
                                resource: found[index].clone(),
                            }),
                        });
                        pass.set_bind_group(0, &self.instances.bind_group, &[]);
                        pass.set_bind_group(2, &found, &[]);
                        let mesh = |faces| pipelines.mesh(faces);
                        self.draw_scene(pass, in_view, mesh, &pipelines.sky);
                    },
                );
                if scene.fog.is_some_and(|fog| fog.density > 0.0) {
                    let lit = &self.instances.bind_group;
                    fog::passes(&mut graph, screen, lit, pipelines, size, [depth, hdr]);
                }
                let inputs = [hdr, history, depth, motion];
                let temporal = &pipelines.temporal;
                screen.pass(&mut graph, "temporal", temporal, &inputs, joined);
                let has_bloom = order.is_last && scene.effects.bloom > 0.0;
                let mut spread = None;
                // The next picture reflects this one.
                if has_bloom || scene.effects.reflections {
                    let pyramid = self.temporal.pyramid();
                    let levels = bloom::halve(&mut graph, screen, pipelines, joined, pyramid);
                    if has_bloom {
                        spread = bloom::join(&mut graph, screen, pipelines, &levels, size);
                    }
                }
                if order.is_last {
                    // Without bloom, its part is 0 and any picture will do.
                    let inputs = [joined, spread.unwrap_or(joined)];
                    screen.pass(&mut graph, "tonemap", &pipelines.tonemap, &inputs, target);
                }
            }
        }
        graph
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

    /// Sends everything about the scene but the globals, which it returns.
    fn upload(&mut self, gpu: &Gpu, scene: &Scene, viewpoint: &Viewpoint) -> Globals {
        let aspect = viewpoint.size.0 as f32 / viewpoint.size.1 as f32;
        let clusters = clusters::assign(&scene.camera, aspect, &scene.lights);
        self.upload_lamps(gpu, &scene.lights, &clusters);
        let (instances, casters) = self.list_draws(scene);
        for draw in &mut self.draws {
            let bounds = self.meshes[draw.mesh].bounds;
            draw.in_view = visible(&(viewpoint.view_projection * draw.transform), &bounds);
        }
        self.cascades = cascades(&scene.camera, aspect, &scene.sun, &casters);
        let baked = self.baked_index(scene.light);
        self.upload_draws(gpu, &instances, baked);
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

    /// Fills [`Renderer::draws`] with what the scene has. Returns what to send
    /// about each, and the box around all of it.
    fn list_draws(&mut self, scene: &Scene) -> (Vec<Instance>, Aabb) {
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
                transform: object.transform,
                in_view: false,
            });
            let previous = self
                .temporal
                .previous_transform(object.key, object.transform);
            instances.push(Instance::from_object(object, previous));
        }
        for mesh in &scene.meshes {
            if let Some(draw) = self.mesh_draw(mesh) {
                self.draws.push(draw);
                let previous = self.temporal.previous_transform(mesh.key, mesh.transform);
                instances.push(Instance::from_mesh(mesh.transform, previous));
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
        let mut casters = Aabb::EMPTY;
        for draw in &self.draws {
            let around = self.meshes[draw.mesh].bounds.transformed(&draw.transform);
            if around.is_finite() {
                casters = casters.join(&around);
            }
        }
        (instances, casters)
    }

    /// Sends what the draws and the shadow maps need, and binds it along with the
    /// baked light at this position.
    fn upload_draws(&mut self, gpu: &Gpu, instances: &[Instance], baked: usize) {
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
        let needed = instances.len().max(1);
        if has_new_maps || has_new_light || needed > self.instances.capacity {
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
                needed
                    .max(self.instances.capacity)
                    .next_power_of_two()
                    .min(self.max_instances),
            );
        }
        gpu.queue
            .write_buffer(&self.instances.buffer, 0, bytemuck::cast_slice(instances));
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
                "the scene has meshes, materials or baked light made by another renderer, which \
                 are left out. Add them to the renderer that draws the scene"
            );
        }
    }

    fn mesh_draw(&mut self, instance: &MeshInstance) -> Option<Draw> {
        let mesh = self.id.index(instance.mesh.0);
        let material = self.id.index(instance.material.0);
        let (Some(mesh), Some(material)) = (mesh, material) else {
            self.report_foreign_handle();
            return None;
        };
        Some(Draw {
            mesh,
            material,
            faces: Faces {
                mirrored: is_mirrored(instance.transform),
                double_sided: self.materials[material].double_sided,
            },
            transform: instance.transform,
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
            let mesh = &self.meshes[draw.mesh];
            if !visible(&(view.view_projection * draw.transform), &mesh.bounds) {
                continue;
            }
            let material = &self.materials[draw.material];
            pass.set_pipeline(if material.has_holes {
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

fn max_instances(limits: &wgpu::Limits) -> usize {
    let bytes = limits
        .max_buffer_size
        .min(limits.max_storage_buffer_binding_size);
    // Instance indices have 32 bits.
    (bytes / size_of::<Instance>() as u64).min(u64::from(u32::MAX)) as usize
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

/// What the scene shaders read besides the instances, whose buffer grows.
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
    bind_group: wgpu::BindGroup,
    shadow_bind_group: wgpu::BindGroup,
    capacity: usize,
}

impl InstanceBuffer {
    fn new(
        device: &wgpu::Device,
        layouts: &Layouts,
        fixed_inputs: &[wgpu::BindGroupEntry<'_>],
        shadow_views: &wgpu::Buffer,
        capacity: usize,
    ) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: (capacity * size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = bind_scene(device, layouts, fixed_inputs, &buffer);
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow map"),
            layout: &layouts.shadow,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: shadow_views,
                        offset: 0,
                        size: wgpu::BufferSize::new(size_of::<Mat4>() as u64),
                    }),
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
            shadow_bind_group,
            capacity,
        }
    }

    /// Like its own bind group, but with other inputs.
    fn bind(
        &self,
        device: &wgpu::Device,
        layouts: &Layouts,
        fixed_inputs: &[wgpu::BindGroupEntry<'_>],
    ) -> wgpu::BindGroup {
        bind_scene(device, layouts, fixed_inputs, &self.buffer)
    }
}

fn bind_scene(
    device: &wgpu::Device,
    layouts: &Layouts,
    fixed_inputs: &[wgpu::BindGroupEntry<'_>],
    instances: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let mut entries = fixed_inputs.to_vec();
    entries.push(wgpu::BindGroupEntry {
        binding: 1,
        resource: instances.as_entire_binding(),
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene"),
        layout: &layouts.scene,
        entries: &entries,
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
                ("bloom.wgsl", BLOOM),
                ("tonemap.wgsl", TONEMAP),
                ("triangle.wgsl", include_str!("shaders/triangle.wgsl")),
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
    const BLOOM: &str = include_str!("shaders/bloom.wgsl");
    const SCENE: &str = include_str!("shaders/scene.wgsl");
    const CAPTURE: &str = include_str!("shaders/capture.wgsl");
    const PROBES: &str = include_str!("shaders/probes.wgsl");
    const TONEMAP: &str = include_str!("shaders/tonemap.wgsl");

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
