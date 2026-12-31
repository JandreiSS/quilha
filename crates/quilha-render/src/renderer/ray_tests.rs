//! Rays from the camera against the prepass: both must find the same things.

#[path = "../../tests/common/rays.rs"]
mod rays;

use glam::{EulerRot, Mat4, Quat, Vec3};

use rays::can_trace;

use super::*;
use crate::offscreen::extent;
use crate::{
    Camera, LightVolume, Material as Paint, Object, OffscreenTarget, Vertex, VertexJoints,
    baked::create_texture,
};

const SIZE: u32 = 256;

/// Joined to `rays.wgsl`. Meters to what the prepass and the rays find, or 0
/// for nothing, how much their normals agree, and the side that the ray sees.
const COMPARE: &str = "
@group(1) @binding(0) var depths: texture_depth_2d;
@group(1) @binding(1) var normals: texture_2d<f32>;

@fragment
fn fs_compare(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let cell = vec2u(position.xy);
    let depth = textureLoad(depths, cell, 0);
    let raster = select(length(view_position(position.xy, depth)), 0.0, depth == 0.0);
    let direction = world_direction(view_direction(position.xy));
    let hit = closest(world_place(vec3f(0.0)), direction, 1000.0, 0.0);
    if hit.distance < 0.0 {
        return vec4f(raster, 0.0, 1.0, 0.0);
    }
    let place = place_at(hit, direction, 0.0);
    let normal = unpack_direction(textureLoad(normals, cell, 0).xy);
    return vec4f(raster, hit.distance, dot(normal, place.normal), select(-1.0, 1.0, place.is_front));
}
";

struct Studio {
    gpu: Gpu,
    renderer: Renderer,
    material: MaterialHandle,
    pipeline: Option<wgpu::RenderPipeline>,
}

/// A GPU, or `None`, with a message, if this computer has none that traces rays.
pub(super) fn open_gpu() -> Option<Gpu> {
    let required = std::env::var("QUILHA_REQUIRE_GPU").is_ok_and(|value| value == "1");
    let gpu = match Gpu::headless() {
        Err(RenderError::NoAdapter { .. }) if !required => {
            can_trace(Some("there is no GPU"));
            return None;
        }
        opened => opened.unwrap(),
    };
    if !can_trace(gpu.no_ray_tracing()) {
        return None;
    }
    Some(gpu)
}

impl Studio {
    fn new() -> Option<Self> {
        let gpu = open_gpu()?;
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        // Or their mistakes would only go to the log.
        renderer.ray_pipelines = Some(renderer.make_ray_pipelines(&gpu).unwrap());
        renderer.set_lighting(Lighting::Traced);
        let material = renderer.add_material(&gpu, MaterialData::default());
        Some(Self {
            material: material.unwrap(),
            gpu,
            renderer,
            pipeline: None,
        })
    }

    fn mesh(&mut self, data: &MeshData) -> MeshHandle {
        self.renderer.add_mesh(&self.gpu, data).unwrap()
    }

    fn material(&mut self, data: MaterialData) -> MaterialHandle {
        self.renderer.add_material(&self.gpu, data).unwrap()
    }

    /// The numbers of [`COMPARE`] for each pixel, after a frame of `scene`.
    fn compare(&mut self, scene: &Scene) -> Vec<[f32; 4]> {
        let Self {
            gpu,
            renderer,
            pipeline,
            ..
        } = self;
        let target = OffscreenTarget::new(gpu, SIZE, SIZE).unwrap();
        target.frame(gpu, renderer, View::Scene(scene)).unwrap();
        gpu.checked(|| Self::trace(gpu, renderer, pipeline))
            .unwrap()
    }

    fn trace(
        gpu: &Gpu,
        renderer: &Renderer,
        pipeline: &mut Option<wgpu::RenderPipeline>,
    ) -> Vec<[f32; 4]> {
        let device = &gpu.device;
        let size = extent(SIZE, SIZE);
        let format = wgpu::TextureFormat::Rgba32Float;
        let texture = |format| create_texture(device, "compared", size, 1, format);
        let [depth, normals, motion, found] =
            [DEPTH_FORMAT, NORMAL_FORMAT, MOTION_FORMAT, format].map(texture);
        let views = [&depth, &normals, &motion, &found].map(|t| t.create_view(&Default::default()));
        let (rays, pipelines) = renderer.traced().expect("rays in use");
        let pipeline = pipeline.get_or_insert_with(|| {
            let sources = ShaderSources::EMBEDDED;
            let view = include_str!("../shaders/view.wgsl");
            let screen = include_str!("../shaders/screen.wgsl");
            let text = [&sources.rays().text(), view, screen, COMPARE].join("\n");
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("compare"),
                source: wgpu::ShaderSource::Wgsl(text.into()),
            });
            let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
            let own = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[
                    texture(0, wgpu::TextureSampleType::Depth),
                    texture(1, wgpu::TextureSampleType::Float { filterable: true }),
                ],
            });
            let layouts = [&renderer.layouts.scene, &own, &pipelines.world].map(Some);
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("compare"),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        bind_group_layouts: &layouts,
                        ..Default::default()
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_compare"),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let color = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Default::default(),
            })
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[color(&views[1]), color(&views[2])],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &views[0],
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &renderer.instances.bind_group, &[]);
            let mesh = |faces| renderer.pipelines.mesh_prepass(faces);
            renderer.draw_scene(&mut pass, |_| true, mesh, &renderer.pipelines.sky_prepass);
        }
        {
            let entry = |binding: usize| wgpu::BindGroupEntry {
                binding: binding as u32,
                resource: wgpu::BindingResource::TextureView(&views[binding]),
            };
            let inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(1),
                entries: &[entry(0), entry(1)],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[color(&views[3])],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &renderer.instances.bind_group, &[]);
            pass.set_bind_group(1, &inputs, &[]);
            pass.set_bind_group(2, rays.bind_group(), &[]);
            pass.draw(0..3, 0..1);
        }
        let row = SIZE * 16;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * SIZE),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            found.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            size,
        );
        gpu.queue.submit([encoder.finish()]);
        gpu.read_buffer(&buffer, bytemuck::pod_collect_to_vec)
            .unwrap()
    }

    /// Fails if they do not find the same. Returns the part of the picture that
    /// has something in it, and the part that shows the back of something.
    fn agree(&mut self, name: &str, scene: &Scene) -> (f32, f32) {
        let pixels = self.compare(scene);
        let count = |is: fn(&[f32; 4]) -> bool| {
            pixels.iter().filter(|pixel| is(pixel)).count() as f32 / pixels.len() as f32
        };
        // Nothing agrees on the pixels of an edge.
        let far = count(|[raster, ray, ..]| (raster - ray).abs() > 2e-3 * raster.max(0.1));
        let turned = count(|&[raster, ray, normals, _]| {
            raster > 0.0 && ray > 0.0 && (raster - ray).abs() < 2e-3 * raster && normals < 0.999
        });
        assert!(far < 0.004, "{name}: {far} at other distances");
        assert!(turned < 0.004, "{name}: {turned} with other normals");
        (count(|pixel| pixel[1] > 0.0), count(|pixel| pixel[3] < 0.0))
    }
}

fn scene() -> Scene {
    Scene {
        camera: Camera {
            position: Vec3::new(0.0, 1.5, 6.0),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn object(shape: Shape, transform: Mat4) -> Object {
    Object {
        shape,
        transform,
        material: Paint::default(),
        ..Default::default()
    }
}

fn instance(mesh: MeshHandle, material: MaterialHandle, transform: Mat4) -> MeshInstance {
    MeshInstance {
        mesh,
        material,
        transform,
        key: 0,
        pose: None,
        sight: Default::default(),
    }
}

fn turned(scale: Vec3, x: f32) -> Mat4 {
    let turn = Quat::from_euler(EulerRot::YXZ, 0.7, 0.4, 0.2);
    Mat4::from_scale_rotation_translation(scale, turn, Vec3::new(x, 1.2, 0.0))
}

#[test]
fn rays_find_what_the_prepass_draws() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = scene();
    // Nothing at all.
    assert_eq!(studio.agree("empty", &scene).0, 0.0);
    scene.objects = vec![
        object(Shape::Plane, Mat4::from_scale(Vec3::splat(20.0))),
        object(Shape::Cube, turned(Vec3::new(1.0, 2.0, 0.5), -1.5)),
        object(Shape::Sphere, turned(Vec3::new(1.5, 0.7, 1.0), 1.5)),
        // Mirrored.
        object(Shape::Cube, turned(Vec3::new(-0.6, 0.6, 0.9), 0.0)),
    ];
    let (filled, backs) = studio.agree("shapes", &scene);
    assert!(filled > 0.4 && backs < 0.001, "{filled} {backs}");

    // Something that enters, moves and leaves.
    let mut last = 0.0;
    for x in [-1.0, 0.0, 1.0] {
        let mut scene = scene.clone();
        scene.objects.remove(0);
        scene
            .objects
            .push(object(Shape::Sphere, turned(Vec3::ONE, x * 2.8)));
        last = studio.agree("moving", &scene).0;
    }
    scene.objects.remove(0);
    let left = studio.agree("left", &scene).0;
    assert!(left < last, "{left} {last}");

    // What is broken is left out by both, and hurts nothing else.
    scene
        .objects
        .push(object(Shape::Cube, Mat4::from_scale(Vec3::NAN)));
    // The camera is never twice in exactly the same place.
    let broken = studio.agree("broken", &scene).0;
    assert!((broken - left).abs() < 1e-3, "{broken} {left}");
    // Many at once need a larger structure.
    for index in 0..300 {
        let place = Vec3::new((index % 20) as f32 - 10.0, (index / 20) as f32 - 4.0, -5.0);
        let transform =
            Mat4::from_scale_rotation_translation(Vec3::splat(0.5), Quat::IDENTITY, place);
        scene.objects.push(object(Shape::Cube, transform));
    }
    assert!(studio.agree("many", &scene).0 > left + 0.01);
    assert_eq!(studio.agree("few", &super::ray_tests::scene()).0, 0.0);
}

/// A scale of zero in one axis leaves an area to draw.
#[test]
fn rays_find_what_is_flat() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = scene();
    let floor = Mat4::from_scale(Vec3::new(20.0, 0.0, 20.0));
    for (name, object) in [
        ("floor", object(Shape::Plane, floor)),
        (
            "cube",
            object(Shape::Cube, turned(Vec3::new(2.0, 0.0, 2.0), 0.0)),
        ),
        (
            "sphere",
            object(Shape::Sphere, turned(Vec3::new(2.0, 2.0, 0.0), 0.0)),
        ),
    ] {
        scene.objects = vec![object];
        let (filled, _) = studio.agree(name, &scene);
        assert!(filled > 0.03, "{name}: {filled}");
    }
    let line = turned(Vec3::new(2.0, 0.0, 0.0), 0.0);
    scene.objects = vec![object(Shape::Cube, line)];
    assert_eq!(studio.agree("line", &scene).0, 0.0);
}

#[test]
fn rays_pass_through_holes_and_see_both_sides() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    // Half of the checks are holes.
    let checks = RgbaImage::from_fn(64, 64, |x, y| {
        Rgba([
            255,
            255,
            255,
            if (x / 8 + y / 8) % 2 == 0 { 255 } else { 0 },
        ])
    });
    let texture = studio.renderer.add_texture(
        &studio.gpu,
        TextureData {
            image: &checks,
            color_space: ColorSpace::Srgb,
            sampling: Sampling::default(),
        },
    );
    let texture = texture.unwrap();
    let cutout = studio.material(MaterialData {
        base_color_texture: Some(texture),
        alpha_cutoff: Some(0.5),
        double_sided: true,
        ..Default::default()
    });
    let plane = studio.mesh(&MeshData::plane());
    // Facing the camera and then facing away.
    let facing = |x: f32| {
        Mat4::from_translation(Vec3::new(0.0, 1.5, 0.0))
            * Mat4::from_rotation_x(x)
            * Mat4::from_scale(Vec3::splat(3.0))
    };
    let quarter = std::f32::consts::FRAC_PI_2;
    let mut scene = scene();
    for (name, turn, back) in [("front", quarter, false), ("back", -quarter, true)] {
        scene.meshes = vec![instance(plane, cutout, facing(turn))];
        let (holes, backs) = studio.agree(name, &scene);
        scene.meshes[0].material = studio.material;
        let pixels = studio.compare(&scene);
        let whole = pixels.iter().filter(|pixel| pixel[1] > 0.0).count() as f32;
        let part = holes * pixels.len() as f32 / whole;
        assert!((part - 0.5).abs() < 0.03, "{name}: {part}");
        assert_eq!(backs > 0.0, back, "{name}");
    }

    // By the meter, on each kind of mesh and with other sizes on each side.
    let holes = MaterialData {
        base_color_texture: Some(texture),
        alpha_cutoff: Some(0.5),
        double_sided: true,
        size: Some(3.0),
        ..Default::default()
    };
    let cutout = studio.material(holes);
    let large = turned(Vec3::new(2.8, 1.7, 2.2), 0.0);
    for (name, shape) in [
        ("cube", Shape::Cube),
        ("sphere", Shape::Sphere),
        ("plane", Shape::Plane),
    ] {
        let mesh = studio.renderer.shape_mesh(shape);
        scene.meshes = vec![instance(mesh, cutout, large)];
        let (filled, _) = studio.agree(name, &scene);
        assert!(filled > 0.02, "{name}: {filled}");
        // A material changed in its place reaches the rays.
        for (data, has_holes) in [(MaterialData::default(), false), (holes, true)] {
            let changed = studio.renderer.replace_material(&studio.gpu, cutout, data);
            changed.unwrap();
            let (now, _) = studio.agree(name, &scene);
            assert_eq!(now < filled * 1.1, has_holes, "{name}: {now} {filled}");
        }
    }
}

#[test]
fn rays_find_meshes_in_their_pose() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let data = MeshData::sphere(32, 24);
    // The top follows the second joint.
    let joints: Vec<_> = data
        .vertices
        .iter()
        .map(|vertex: &Vertex| {
            let top = (vertex.position.y + 0.5).clamp(0.0, 1.0);
            VertexJoints {
                joints: [0, 1, 0, 0],
                weights: [1.0 - top, top, 0.0, 0.0],
            }
        })
        .collect();
    let skinned = studio
        .renderer
        .add_skinned_mesh(&studio.gpu, &data, &joints)
        .unwrap();
    let mut scene = scene();
    let mut seen = Vec::new();
    for frame in 0..4 {
        let turn = frame as f32 * 0.3;
        scene.meshes.clear();
        scene.poses.clear();
        // Two of them in different poses, and one without any.
        for (index, x) in [(0, -1.8), (1, 1.8)] {
            let side = if index == 0 { 1.0 } else { -0.6 };
            let top = Mat4::from_translation(Vec3::new(side * turn, 0.4, 0.0))
                * Mat4::from_rotation_z(side * turn);
            scene.poses.push(Pose {
                joints: vec![Mat4::IDENTITY, top],
                key: index as u64 + 1,
            });
            scene.meshes.push(MeshInstance {
                pose: Some(index),
                sight: Default::default(),
                ..instance(skinned, studio.material, turned(Vec3::ONE, x))
            });
        }
        let still = turned(Vec3::ONE, 0.0);
        scene.meshes.push(instance(skinned, studio.material, still));
        // A mesh added along the way moves the bent ones in the buffer.
        if frame == 2 {
            let extra = studio.mesh(&MeshData::sphere(48, 32));
            let place = Mat4::from_translation(Vec3::new(0.0, -0.5, 0.0));
            scene.meshes.push(instance(extra, studio.material, place));
        }
        seen.push(studio.agree(&format!("pose {frame}"), &scene).0);
    }
    assert_ne!(seen[0], seen[1]);

    let Studio { gpu, renderer, .. } = &mut studio;
    let target = OffscreenTarget::new(gpu, SIZE, SIZE).unwrap();
    let frame = target.profile(gpu, renderer, View::Scene(&scene)).unwrap();
    for name in ["bend meshes", "structures"] {
        let pass = frame.passes.iter().find(|pass| pass.name == name);
        let pass = pass.unwrap_or_else(|| panic!("no {name} in {frame:?}"));
        assert_eq!(pass.gpu.is_some(), frame.gpu.is_some(), "{frame:?}");
        assert!(pass.gpu <= frame.gpu, "{frame:?}");
    }
}

/// A scene with a volume, in the open.
fn with_volume() -> Scene {
    Scene {
        objects: vec![
            object(Shape::Plane, Mat4::from_scale(Vec3::splat(20.0))),
            object(Shape::Cube, turned(Vec3::ONE, 0.0)),
        ],
        volume: Some(LightVolume {
            transform: Mat4::from_translation(Vec3::Y) * Mat4::from_scale(Vec3::splat(3.0)),
            spacing: 0.5,
        }),
        ..scene()
    }
}

#[test]
fn only_what_is_new_to_the_probes_takes_more_rounds() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let Studio { gpu, renderer, .. } = &mut studio;
    let mut rounds = |scene: &Scene, size: u32, is_still: bool| {
        let target = OffscreenTarget::new(gpu, size, size).unwrap();
        let view = View::Scene(scene);
        if is_still {
            target.capture(gpu, renderer, view).unwrap();
        } else {
            target.frame(gpu, renderer, view).unwrap();
        }
        let [before, after] = renderer.rays.as_ref().unwrap().rounds().unwrap();
        after - before
    };
    let mut scene = with_volume();
    assert!(rounds(&scene, 64, false) > 1, "a new volume");
    assert_eq!(rounds(&scene, 64, false), 1);
    assert_eq!(rounds(&scene, 80, false), 1, "another size");
    scene.camera.projection = crate::Projection::Orthographic {
        height: 4.0,
        far: 100.0,
    };
    assert_eq!(rounds(&scene, 80, false), 1, "another projection");
    scene.camera.shot = 1;
    assert!(rounds(&scene, 80, false) > 1, "another shot");
    assert_eq!(rounds(&scene, 80, false), 1);
    // It leaves all of them done.
    assert!(rounds(&scene, 80, true) > 1);
    assert_eq!(rounds(&scene, 80, false), 1, "after a still picture");
}

/// Too much work at once and the system resets the GPU.
#[test]
fn large_volumes_are_done_in_parts() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let mut scene = with_volume();
    let volume = scene.volume.as_mut().unwrap();
    // 8000 probes.
    volume.spacing = 3.0 / 20.0;
    let Studio { gpu, renderer, .. } = &mut studio;
    let target = OffscreenTarget::new(gpu, 64, 64).unwrap();
    let view = View::Scene(&scene);
    let mut picture = |is_still: bool| {
        let picture = if is_still {
            target.capture(gpu, renderer, view).unwrap()
        } else {
            target.frame(gpu, renderer, view).unwrap()
        };
        let rays = renderer.rays.as_ref().unwrap();
        (picture, rays.probe_parts(), rays.rounds().unwrap())
    };
    let mean = |image: &RgbaImage| {
        let sum: u32 = image.pixels().map(|pixel| u32::from(pixel.0[1])).sum();
        sum as f32 / (image.width() * image.height()) as f32
    };
    // What a window owes a new volume goes over many frames, and nothing is lost.
    let mut last = None;
    for frame in 0..40 {
        let (image, parts, _) = picture(false);
        assert_eq!(parts.len(), 1, "{frame}");
        assert_eq!(parts[0].len(), 1, "{frame}");
        last = Some(image);
    }
    let (still, parts, [before, after]) = picture(true);
    assert!(parts.iter().all(|part| part.len() == 1), "{parts:?}");
    assert_eq!(parts.len() as u32, after - before);
    assert!(parts.len() > 1);
    let difference = (mean(&last.unwrap()) - mean(&still)).abs();
    assert!(difference < 1.0, "{difference}");
    assert!(picture(true).0 == still);
}

#[test]
fn a_gpu_without_rays_draws_as_if_nobody_asked() {
    let Some(_) = open_gpu() else { return };
    let limited = Gpu::headless_with(wgpu::Features::empty()).unwrap();
    assert!(limited.no_ray_tracing().is_some());
    let target = OffscreenTarget::new(&limited, SIZE, SIZE).unwrap();
    let scene = with_volume();
    let pictures = [Lighting::Baked, Lighting::Traced].map(|lighting| {
        let mut renderer = Renderer::new(&limited, OffscreenTarget::FORMAT);
        renderer.set_lighting(lighting);
        let view = View::Scene(&scene);
        let still = target.capture(&limited, &mut renderer, view).unwrap();
        let frame = target.frame(&limited, &mut renderer, view).unwrap();
        assert!(renderer.rays.is_none() && renderer.ray_pipelines.is_none());
        (still, frame)
    });
    assert!(pictures[0] == pictures[1]);
}

#[test]
fn changing_the_light_back_and_forth_leaves_nothing_behind() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let scene = with_volume();
    let view = View::Scene(&scene);
    let Studio { gpu, renderer, .. } = &mut studio;
    let target = OffscreenTarget::new(gpu, 64, 64).unwrap();
    let mut first: Option<([RgbaImage; 2], [usize; 5])> = None;
    for turn in 0..20 {
        let pictures = [Lighting::Traced, Lighting::Baked].map(|lighting| {
            renderer.set_lighting(lighting);
            target.frame(gpu, renderer, view).unwrap();
            target.capture(gpu, renderer, view).unwrap()
        });
        assert!(renderer.rays.is_none());
        gpu.wait().unwrap();
        let report = gpu.instance.generate_report().unwrap();
        let hub = report.hub_report();
        let counts = [
            &hub.buffers,
            &hub.textures,
            &hub.texture_views,
            &hub.bind_groups,
            &hub.render_pipelines,
        ]
        .map(|registry| registry.num_allocated);
        match &first {
            // What is only made once is there after the first turn.
            None => first = Some((pictures, counts)),
            Some((expected, before)) => {
                assert!(pictures == *expected, "{turn}");
                let grew = counts.iter().zip(before).any(|(now, before)| now > before);
                assert!(!grew, "{turn}: {before:?} {counts:?}");
            }
        }
    }
    let (pictures, _) = first.unwrap();
    assert!(pictures[0] != pictures[1]);
}
