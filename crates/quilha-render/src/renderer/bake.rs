//! Works out the light of a volume. Each probe looks around, with the scene lit
//! by what all the probes found the time before: every round lets the light
//! bounce once more. The pictures for reflections are taken at the end, lit by
//! the last round.

use std::ops::Range;

use glam::{Mat4, Vec3};

use super::*;
use crate::baked::{
    Atlas, BakedUniform, Grid, REFLECTION_FORMAT, create_texture, open_neighbors, read_halves,
    smooth_irradiance,
};
use crate::pipelines::ProbeTask;
use crate::shadows::cascades_around;
use crate::{BakeSettings, BakedProbe, BakedVolume, Camera, Effects, ReflectionProbe, Sun};

/// Pixels in the side of each of the six pictures of a probe.
const LOOK_SIZE: u32 = 64;
/// The same for a reflection probe, enough to blur them without dots, and its
/// mips. Must match `probes.wgsl`.
const PICTURE_SIZE: u32 = 512;
const PICTURE_MIPS: u32 = PICTURE_SIZE.ilog2() + 1;
/// Meters from a probe to the closest thing it sees.
const NEAR: f32 = 0.01;
const ROUNDS: u32 = 8;
/// Probes to send at a time. Drivers give up on work that takes seconds.
const BATCH: u32 = 16;
/// Distances only matter up to the farthest point a probe lights, and a little
/// beyond for the average to be right there.
const REACH: f32 = 1.5;
/// The square of a longer distance does not fit in half floats.
const MAX_REACH: f32 = 255.0;

/// How to turn a camera to each face of a cube map, once the picture is mirrored.
const SIDES: [[f32; 2]; 6] = {
    use std::f32::consts::{FRAC_PI_2, PI};
    [
        [-FRAC_PI_2, 0.0],
        [FRAC_PI_2, 0.0],
        [PI, FRAC_PI_2],
        [PI, -FRAC_PI_2],
        [PI, 0.0],
        [0.0, 0.0],
    ]
};

impl Renderer {
    /// Works out the light of `scene` that `settings` asks for. Takes from
    /// seconds to minutes and always gives the same result on the same GPU.
    ///
    /// Everything in the scene is taken to stand still. Its camera, effects, fog
    /// and own baked light are left out.
    pub fn bake(
        &mut self,
        gpu: &Gpu,
        scene: &Scene,
        settings: &BakeSettings,
    ) -> Result<BakedLight, RenderError> {
        let grid = settings.grid()?;
        self.reload_shaders(gpu);
        let baked = self.bake_scene(gpu, scene, settings, grid);
        if baked.is_err() {
            self.discard_frame();
        }
        baked
    }

    fn bake_scene(
        &mut self,
        gpu: &Gpu,
        scene: &Scene,
        settings: &BakeSettings,
        grid: Option<Grid>,
    ) -> Result<BakedLight, RenderError> {
        let scene = Scene {
            sun: Sun {
                // Reaches everything seen from any probe.
                shadow_distance: 1e6,
                ..scene.sun
            },
            haze_distance: f32::INFINITY,
            effects: Effects::NONE,
            fog: None,
            light: None,
            ..scene.clone()
        };
        let clusters = clusters::everywhere(&scene.lights);
        gpu.checked(|| self.light_once(gpu, &scene, settings, &clusters))??;
        let pipelines =
            gpu.checked(|| BakePipelines::new(&gpu.device, &self.layouts, &self.pipelines))?;
        let studio = Studio {
            gpu,
            renderer: self,
            scene,
            clusters,
            pipelines,
        };
        // Before the slow part.
        studio.check_reflections(&settings.probes)?;
        let volume = grid.map(|grid| studio.volume(grid)).transpose()?;
        let mut light = BakedLight {
            volume,
            probes: Vec::new(),
        };
        if !settings.probes.is_empty() {
            light.probes = studio.reflections(&settings.probes, &light)?;
        }
        light.validate().map_err(|error| {
            RenderError::InvalidBake(match error {
                RenderError::InvalidLight(cause) => format!(
                    "the result is not valid, {cause}. Look for sizes or colors in the scene that \
                     are not finite or are too large"
                ),
                other => other.to_string(),
            })
        })?;
        Ok(light)
    }

    /// Prepares the scene and draws what does not depend on the probes.
    fn light_once(
        &mut self,
        gpu: &Gpu,
        scene: &Scene,
        settings: &BakeSettings,
        clusters: &Clusters,
    ) -> Result<(), RenderError> {
        self.upload_lamps(gpu, &scene.lights, clusters);
        let listed = self.list_draws(scene);
        let boxes = settings.volume.iter().map(|volume| volume.transform);
        let boxes = boxes.chain(settings.probes.iter().map(|probe| probe.transform));
        let unit = Aabb {
            min: Vec3::splat(-0.5),
            max: Vec3::splat(0.5),
        };
        let around = boxes.fold(Aabb::EMPTY, |all, transform| {
            all.join(&unit.transformed(&transform))
        });
        let center = (around.min + around.max) * 0.5;
        let radius = around.min.distance(center);
        self.cascades = cascades_around(center, radius, &scene.sun, &listed.casters);
        self.upload_draws(gpu, &listed, NO_LIGHT);
        // The tables need to know the sky.
        let viewpoint = Viewpoint::new(&scene.camera, (1, 1));
        let globals = self.bake_globals(scene, clusters, &viewpoint);
        gpu.queue
            .write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let mut graph = Graph::default();
        self.light_passes(&mut graph, &scene.sky);
        let mut pool = TexturePool::default();
        graph
            .execute(gpu, &mut pool, None, &mut encoder)
            .map_err(|error| RenderError::Passes(error.to_string()))?;
        gpu.queue.submit([encoder.finish()]);
        self.environment.set_drawn(&scene.sky);
        Ok(())
    }

    fn bake_globals(&self, scene: &Scene, clusters: &Clusters, viewpoint: &Viewpoint) -> Globals {
        Globals::new(
            scene,
            viewpoint,
            clusters,
            self.cascades.as_ref(),
            &self.local_shadows,
        )
    }
}

/// A scene ready to be seen from anywhere.
struct Studio<'a> {
    gpu: &'a Gpu,
    renderer: &'a Renderer,
    scene: Scene,
    clusters: Clusters,
    pipelines: BakePipelines,
}

impl Studio<'_> {
    fn volume(&self, grid: Grid) -> Result<BakedVolume, RenderError> {
        let gpu = self.gpu;
        let count = grid.len();
        let atlas = Atlas::irradiance(count);
        let made = gpu.checked(|| {
            let irradiance = [(); 2].map(|()| atlas.create(&gpu.device, "irradiance"));
            let distances = Atlas::distances(count).create(&gpu.device, "distances");
            let eye = Eye::new(self, LOOK_SIZE, 1);
            // Light found by the round before. The first one finds it dark, not
            // lit by the sky, which would shine through walls forever.
            let inputs = irradiance.each_ref().map(|irradiance| {
                let uniform = BakedUniform::new(Some(&grid), &[]);
                let baked = Baked::from_textures(
                    gpu,
                    uniform,
                    irradiance,
                    &distances,
                    &crate::baked::reflections(gpu, &[]),
                );
                eye.inputs(self, &baked)
            });
            (irradiance, distances, eye, inputs)
        })?;
        let (irradiance, distances, eye, inputs) = made;
        let kept = self.kept_inputs(&eye, (REACH * grid.spacing().length()).min(MAX_REACH));
        let views = irradiance
            .each_ref()
            .map(|texture| texture.create_view(&Default::default()));
        let distance_view = distances.create_view(&Default::default());
        let (mut squares, mut surroundings, mut open) = Default::default();
        for round in 0..ROUNDS {
            let from = (round % 2) as usize;
            for first in (0..count).step_by(BATCH as usize) {
                gpu.checked(|| {
                    for probe in first..count.min(first + BATCH) {
                        let mut encoder = gpu.device.create_command_encoder(&Default::default());
                        eye.look(self, &mut encoder, grid.position(probe), &inputs[from]);
                        let mut keep = |pipeline, atlas: Atlas, view| {
                            keep(&mut encoder, pipeline, &kept, atlas, probe, view);
                        };
                        keep(&self.pipelines.irradiance, atlas, &views[1 - from]);
                        // Things stand still, so once is enough.
                        if round == 0 {
                            let atlas = Atlas::distances(count);
                            keep(&self.pipelines.distances, atlas, &distance_view);
                        }
                        gpu.queue.submit([encoder.finish()]);
                    }
                })?;
                gpu.wait()?;
            }
            // The next round sees what the scene will be drawn with.
            let found = &irradiance[1 - from];
            squares = atlas.squares(&read_halves(gpu, found, 0)?);
            if round == 0 {
                let halves = read_halves(gpu, &distances, 0)?;
                surroundings = Atlas::distances(count).squares(&halves);
                open = open_neighbors(&grid, &surroundings);
            }
            smooth_irradiance(&grid, &open, &mut squares);
            gpu.checked(|| atlas.write(gpu, found, &squares))?;
            tracing::info!("baking the light volume: round {} of {ROUNDS}", round + 1);
        }
        Ok(BakedVolume {
            transform: grid.transform,
            counts: grid.counts,
            irradiance: squares,
            distances: surroundings,
        })
    }

    /// From inside of something solid, a probe would see nothing but black.
    fn check_reflections(&self, probes: &[ReflectionProbe]) -> Result<(), RenderError> {
        let gpu = self.gpu;
        // Found the way the probes of a volume are: the light does not matter.
        let atlas = Atlas::irradiance(1);
        for probe in probes {
            let found = gpu.checked(|| {
                let found = atlas.create(&gpu.device, "found");
                let eye = Eye::new(self, LOOK_SIZE, 1);
                let inputs = eye.inputs(self, &Baked::new(gpu, &BakedLight::default()));
                let kept = self.kept_inputs(&eye, MAX_REACH);
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                eye.look(self, &mut encoder, probe.position, &inputs);
                let target = found.create_view(&Default::default());
                let pipeline = &self.pipelines.irradiance;
                keep(&mut encoder, pipeline, &kept, atlas, 0, &target);
                gpu.queue.submit([encoder.finish()]);
                found
            })?;
            let square = atlas.squares(&read_halves(gpu, &found, 0)?);
            if square[3] == 0 {
                return Err(RenderError::InvalidBake(format!(
                    "the reflection probe at {} is inside of something solid. Change its offset \
                     to take the picture from open air",
                    probe.position
                )));
            }
        }
        Ok(())
    }

    /// What each of the probes sees, with surfaces lit by `light`.
    fn reflections(
        &self,
        probes: &[ReflectionProbe],
        light: &BakedLight,
    ) -> Result<Vec<BakedProbe>, RenderError> {
        let gpu = self.gpu;
        let (eye, inputs, blurred) = gpu.checked(|| {
            let eye = Eye::new(self, PICTURE_SIZE, PICTURE_MIPS);
            let inputs = eye.inputs(self, &Baked::new(gpu, light));
            let size = wgpu::Extent3d {
                width: BakedLight::PROBE_SIZE,
                height: BakedLight::PROBE_SIZE,
                depth_or_array_layers: 6,
            };
            let (mips, format) = (BakedLight::PROBE_MIPS, REFLECTION_FORMAT);
            let blurred = create_texture(&gpu.device, "blurred", size, mips, format);
            (eye, inputs, blurred)
        })?;
        let picture = eye.colors.all.texture();
        let mut baked = Vec::new();
        for (index, probe) in probes.iter().enumerate() {
            gpu.checked(|| {
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                eye.look(self, &mut encoder, probe.position, &inputs);
                for mip in 1..PICTURE_MIPS {
                    let larger = self.picture_input(picture, mip - 1..mip);
                    self.fill_mip(&mut encoder, &self.pipelines.shrink, &larger, picture, mip);
                }
                let whole = self.picture_input(picture, 0..PICTURE_MIPS);
                for mip in 0..BakedLight::PROBE_MIPS {
                    self.fill_mip(&mut encoder, &self.pipelines.blur, &whole, &blurred, mip);
                }
                gpu.queue.submit([encoder.finish()]);
            })?;
            let mut texels = Vec::new();
            for mip in 0..BakedLight::PROBE_MIPS {
                texels.extend(read_halves(gpu, &blurred, mip)?);
            }
            baked.push(BakedProbe {
                transform: probe.transform,
                position: probe.position,
                texels,
            });
            tracing::info!("baking reflections: {} of {}", index + 1, probes.len());
        }
        Ok(baked)
    }

    /// Some mips of a cube map, for `probes.wgsl`.
    fn picture_input(&self, picture: &wgpu::Texture, mips: Range<u32>) -> wgpu::BindGroup {
        let view = picture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            base_mip_level: mips.start,
            mip_level_count: Some(mips.end - mips.start),
            ..Default::default()
        });
        let sampler = self.renderer.environment.sampler();
        self.gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("picture"),
                layout: &self.renderer.layouts.picture,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
    }

    /// Draws the faces of a mip of a cube map.
    fn fill_mip(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        input: &wgpu::BindGroup,
        target: &wgpu::Texture,
        mip: u32,
    ) {
        for face in 0..6 {
            let view = target.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_mip_level: mip,
                mip_level_count: Some(1),
                base_array_layer: face,
                array_layer_count: Some(1),
                ..Default::default()
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("face"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Default::default(),
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, input, &[]);
            let instance = mip * 6 + face;
            pass.draw(0..3, instance..instance + 1);
        }
    }

    /// What `probes.wgsl` reads of the pictures of an eye.
    fn kept_inputs(&self, eye: &Eye, reach: f32) -> wgpu::BindGroup {
        let device = &self.gpu.device;
        let task = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("probe task"),
            size: size_of::<ProbeTask>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let values = ProbeTask {
            near: NEAR,
            reach,
            padding: [0.0; 2],
        };
        self.gpu
            .queue
            .write_buffer(&task, 0, bytemuck::bytes_of(&values));
        let [colors, depths] = [&eye.colors, &eye.depths].map(|maps| &maps.all);
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("probe"),
            layout: &self.renderer.layouts.probe,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: task.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(colors),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depths),
                },
            ],
        })
    }
}

/// Fills the square of a probe.
fn keep(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    inputs: &wgpu::BindGroup,
    atlas: Atlas,
    probe: u32,
    target: &wgpu::TextureView,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("probe"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    let (x, y) = atlas.corner(probe);
    pass.set_scissor_rect(x, y, atlas.tile, atlas.tile);
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, inputs, &[]);
    pass.draw(0..3, 0..1);
}

/// Takes the six pictures around a point, laid out as a cube map.
struct Eye {
    size: u32,
    colors: MapArray,
    depths: MapArray,
    globals: [wgpu::Buffer; 6],
}

impl Eye {
    /// The pictures have room for this many mips of colors.
    fn new(studio: &Studio<'_>, size: u32, mips: u32) -> Self {
        let device = &studio.gpu.device;
        let maps = |label, mips, format| {
            let size = wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 6,
            };
            MapArray::of(&create_texture(device, label, size, mips, format))
        };
        Self {
            size,
            colors: maps("probe colors", mips, HDR_FORMAT),
            depths: maps("probe depths", 1, DEPTH_FORMAT),
            globals: [(); 6].map(|()| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("probe globals"),
                    size: size_of::<Globals>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            }),
        }
    }

    /// Group 0 of the scene shaders for each side, with this baked light.
    fn inputs(&self, studio: &Studio<'_>, baked: &Baked) -> [wgpu::BindGroup; 6] {
        let renderer = studio.renderer;
        self.globals.each_ref().map(|globals| {
            renderer.instances.bind(
                &studio.gpu.device,
                &renderer.layouts,
                &fixed_inputs(
                    globals,
                    &renderer.environment,
                    &renderer.lights,
                    &renderer.shadow_maps,
                    baked,
                ),
            )
        })
    }

    /// Submit it before looking from elsewhere.
    fn look(
        &self,
        studio: &Studio<'_>,
        encoder: &mut wgpu::CommandEncoder,
        position: Vec3,
        inputs: &[wgpu::BindGroup; 6],
    ) {
        let renderer = studio.renderer;
        // The faces of cube maps are seen from outside.
        let mirror = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
        for (side, [yaw, pitch]) in SIDES.into_iter().enumerate() {
            let camera = Camera {
                position,
                yaw,
                pitch,
                fov_y: std::f32::consts::FRAC_PI_2,
                near: NEAR,
                ..Default::default()
            };
            let mut viewpoint = Viewpoint::new(&camera, (self.size, self.size));
            viewpoint.view_projection = mirror * viewpoint.view_projection;
            viewpoint.sky = mirror * viewpoint.sky;
            let scene = Scene {
                camera,
                objects: Vec::new(),
                meshes: Vec::new(),
                sprites: Vec::new(),
                backdrop: None,
                poses: Vec::new(),
                overlay: Default::default(),
                lights: Vec::new(),
                ..studio.scene
            };
            let globals = renderer.bake_globals(&scene, &studio.clusters, &viewpoint);
            studio
                .gpu
                .queue
                .write_buffer(&self.globals[side], 0, bytemuck::bytes_of(&globals));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("probe side"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.colors.layers[side],
                    depth_slice: None,
                    resolve_target: None,
                    ops: Default::default(),
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depths.layers[side],
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &inputs[side], &[]);
            let is_visible = |draw: &Draw| {
                let matrix = viewpoint.view_projection * draw.transform;
                visible(&matrix, &draw.bounds)
            };
            let pipelines = &studio.pipelines;
            let mesh = |faces| pipelines.mesh(faces);
            renderer.draw_scene(&mut pass, is_visible, mesh, &pipelines.sky);
        }
    }
}
