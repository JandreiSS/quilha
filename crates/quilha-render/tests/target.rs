//! Targets that others draw to and show, as an editor does.
//!
//! `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

use glam::{Mat4, Vec3};
use quilha_render::{
    Camera, Gpu, Material, Object, OffscreenTarget, RenderError, Renderer, RgbaImage, Scene, Shape,
    View,
};

/// Its rows are not a multiple of the 256 bytes that GPU copies need.
const SIZE: (u32, u32) = (150, 90);

/// Copies the texels, as a shader sees them, to a buffer.
const READ_TEXELS: &str = "
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> texels: array<u32>;

@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let texel = textureLoad(picture, id.xy, 0);
    texels[id.y * textureDimensions(picture).x + id.x] = pack4x8unorm(texel);
}
";

/// Returns `None`, with a message, when this computer has no usable GPU.
fn open_gpu() -> Option<Gpu> {
    match Gpu::headless() {
        Ok(gpu) => Some(gpu),
        Err(RenderError::NoAdapter { .. })
            if !std::env::var("QUILHA_REQUIRE_GPU").is_ok_and(|value| value == "1") =>
        {
            eprintln!("SKIPPED: no GPU available");
            None
        }
        Err(error) => panic!("{error}"),
    }
}

fn new_renderer(gpu: &Gpu) -> Renderer {
    Renderer::new(gpu, OffscreenTarget::FORMAT)
}

/// A ball seen from `x`, so that each frame differs from the last one.
fn scene(x: f32) -> Scene {
    Scene {
        camera: Camera {
            position: Vec3::new(x, 1.0, 3.0),
            ..Default::default()
        }
        .look_at(Vec3::ZERO),
        objects: vec![Object {
            shape: Shape::Sphere,
            transform: Mat4::IDENTITY,
            material: Material {
                color: Vec3::new(0.7, 0.2, 0.05),
                ..Default::default()
            },
            key: 1,
            sight: Default::default(),
        }],
        ..Default::default()
    }
}

/// What a shader of someone else reads from `view`, as bytes.
fn seen_by_a_shader(gpu: &Gpu, view: &wgpu::TextureView) -> Vec<u8> {
    let device = gpu.device();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(READ_TEXELS.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: None,
        compilation_options: Default::default(),
        cache: None,
    });
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(SIZE.0 * SIZE.1 * 4),
            usage,
            mapped_at_creation: false,
        })
    };
    let texels = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let copy = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    let inputs = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: texels.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &inputs, &[]);
        pass.dispatch_workgroups(SIZE.0, SIZE.1, 1);
    }
    encoder.copy_buffer_to_buffer(&texels, 0, &copy, 0, texels.size());
    gpu.queue().submit([encoder.finish()]);
    copy.map_async(wgpu::MapMode::Read, .., |result| result.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    copy.get_mapped_range(..).unwrap().to_vec()
}

fn assert_same(found: &[u8], expected: &RgbaImage) {
    // Comparing with `assert_eq!` would print every byte.
    assert!(found == expected.as_raw().as_slice(), "the pictures differ");
}

#[test]
fn stored_view_shows_the_bytes_of_the_frame() {
    let Some(gpu) = open_gpu() else { return };
    let plain = OffscreenTarget::new(&gpu, SIZE.0, SIZE.1).unwrap();
    let shown = OffscreenTarget::sampled(&gpu, SIZE.0, SIZE.1).unwrap();
    // Made once, before anything is drawn, as an interface keeps it.
    let view = shown.stored_view();
    let (mut alone, mut inside) = (new_renderer(&gpu), new_renderer(&gpu));
    let mut last = None;
    for x in [0.0, 0.1, 0.4] {
        let scene = scene(x);
        let expected = plain.frame(&gpu, &mut alone, View::Scene(&scene)).unwrap();
        shown
            .draw_with(&gpu, |target, size| {
                assert_eq!(size, SIZE);
                inside.render(&gpu, target, size, View::Scene(&scene))
            })
            .unwrap();
        let seen = gpu.checked(|| seen_by_a_shader(&gpu, &view)).unwrap();
        assert_same(&seen, &expected);
        assert_same(shown.read_image(&gpu).unwrap().as_raw(), &expected);
        assert!(last.as_ref() != Some(&expected), "the camera moved");
        last = Some(expected);
    }
}

#[test]
fn failed_frames_are_errors_and_leave_the_renderer_usable() {
    let Some(gpu) = open_gpu() else { return };
    let target = OffscreenTarget::sampled(&gpu, SIZE.0, SIZE.1).unwrap();
    let (near, far) = (scene(0.0), scene(2.0));
    let mut renderer = new_renderer(&gpu);
    let expected = target
        .frame(&gpu, &mut renderer, View::Scene(&near))
        .unwrap();

    // The GPU refuses it: the renderer draws in another format.
    let wrong = target.stored_view();
    let refused = target.draw_with(&gpu, |_, size| {
        renderer.render(&gpu, &wrong, size, View::Scene(&far))
    });
    assert!(matches!(refused, Err(RenderError::Validation(_))));
    renderer.discard_frame();
    let again = target
        .frame(&gpu, &mut renderer, View::Scene(&near))
        .unwrap();
    assert_same(again.as_raw(), &expected);

    // Whoever draws gives up after the renderer is done.
    let given_up = target.draw_with(&gpu, |target, size| {
        renderer.render(&gpu, target, size, View::Scene(&far))?;
        Err::<(), _>(RenderError::OutOfMemory)
    });
    assert!(matches!(given_up, Err(RenderError::OutOfMemory)));
    renderer.discard_frame();
    let again = target
        .frame(&gpu, &mut renderer, View::Scene(&near))
        .unwrap();
    assert_same(again.as_raw(), &expected);
}

/// The driver takes the GPU away when it stops responding. Destroying the device
/// leaves wgpu as it is then: it takes any work and does none of it.
fn assert_lost<T>(found: Result<T, RenderError>, when: &str) {
    match found {
        Err(RenderError::DeviceLost(cause)) => assert!(!cause.is_empty(), "{when}"),
        Err(error) => panic!("{when}: {error}"),
        Ok(_) => panic!("{when}: nothing was drawn, and there was no error"),
    }
}

#[test]
fn a_lost_gpu_is_an_error_and_never_a_black_picture() {
    let scene = scene(0.0);
    let view = View::Scene(&scene);
    for when in ["capture", "frame", "profile", "read"] {
        let Some(gpu) = open_gpu() else { return };
        let target = OffscreenTarget::new(&gpu, SIZE.0, SIZE.1).unwrap();
        let mut renderer = new_renderer(&gpu);
        let drawn = target.capture(&gpu, &mut renderer, view).unwrap();
        assert!(drawn.pixels().any(|pixel| pixel.0[0] > 0));

        gpu.device().destroy();
        match when {
            "capture" => assert_lost(target.capture(&gpu, &mut renderer, view), when),
            "frame" => assert_lost(target.frame(&gpu, &mut renderer, view), when),
            "profile" => assert_lost(target.profile(&gpu, &mut renderer, view), when),
            // The picture was ready, but nothing brings it here.
            _ => assert_lost(target.read_image(&gpu), when),
        }
        // It stays so.
        assert_lost(target.read_image(&gpu), when);
        assert_lost(target.capture(&gpu, &mut renderer, view), when);
    }
}

#[test]
fn sampled_targets_refuse_impossible_sizes() {
    let Some(gpu) = open_gpu() else { return };
    let max = gpu.device().limits().max_texture_dimension_2d;
    for (width, height) in [(0, 8), (8, 0), (max + 1, 8)] {
        let error = OffscreenTarget::sampled(&gpu, width, height).err().unwrap();
        assert!(matches!(error, RenderError::InvalidSize { .. }), "{error}");
    }
}
