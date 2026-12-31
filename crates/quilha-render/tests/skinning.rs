//! Meshes bent by poses, compared to the same meshes bent here.
//!
//! `QUILHA_REQUIRE_GPU=1` fails instead of skipping when there is no GPU.

#![allow(clippy::unwrap_used, reason = "helpers of tests may panic too")]

use glam::{Mat4, Vec2, Vec3};
use quilha_render::{
    BakeSettings, BakedVolume, Camera, ColorSpace, Effects, Gpu, Light, LightKind, LightVolume,
    Material, MaterialData, MaterialHandle, MeshData, MeshHandle, MeshInstance, Object,
    OffscreenTarget, Pose, Projection, RenderError, Renderer, RgbaImage, Sampling, Scene, Shape,
    Sky, Sun, TextureData, Vertex, VertexJoints, View,
};

const SIZE: u32 = 192;
/// Of the [`column`], in meters.
const HEIGHT: f32 = 2.0;

struct Studio {
    gpu: Gpu,
    renderer: Renderer,
    material: MaterialHandle,
}

impl Studio {
    /// Returns `None`, with a message, when this computer has no usable GPU.
    fn new() -> Option<Self> {
        let gpu = match Gpu::headless() {
            Ok(gpu) => gpu,
            Err(RenderError::NoAdapter { .. })
                if !std::env::var("QUILHA_REQUIRE_GPU").is_ok_and(|value| value == "1") =>
            {
                eprintln!("SKIPPED: no GPU available");
                return None;
            }
            Err(error) => panic!("{error}"),
        };
        let mut renderer = Renderer::new(&gpu, OffscreenTarget::FORMAT);
        let material = renderer
            .add_material(
                &gpu,
                MaterialData {
                    base_color: Vec3::new(0.8, 0.3, 0.1).extend(1.0),
                    roughness: 0.5,
                    ..Default::default()
                },
            )
            .unwrap();
        Some(Self {
            gpu,
            renderer,
            material,
        })
    }

    fn mesh(&mut self, data: &MeshData) -> MeshHandle {
        self.renderer.add_mesh(&self.gpu, data).unwrap()
    }

    fn skinned(&mut self, data: &MeshData, joints: &[VertexJoints]) -> MeshHandle {
        self.renderer
            .add_skinned_mesh(&self.gpu, data, joints)
            .unwrap()
    }

    fn show(&self, scene: &Scene, mesh: MeshHandle, transform: Mat4, pose: Option<Pose>) -> Scene {
        let mut scene = scene.clone();
        scene.meshes.push(MeshInstance {
            mesh,
            material: self.material,
            transform,
            key: 0,
            pose: pose.is_some().then_some(scene.poses.len()),
            sight: Default::default(),
        });
        scene.poses.extend(pose);
        scene
    }

    fn still(&mut self, scene: &Scene) -> RgbaImage {
        OffscreenTarget::new(&self.gpu, SIZE, SIZE)
            .unwrap()
            .capture(&self.gpu, &mut self.renderer, View::Scene(scene))
            .unwrap()
    }

    /// The last of 20 frames of what `scene` returns for each one.
    fn film(&mut self, scene: impl Fn(f32) -> Scene) -> RgbaImage {
        let target = OffscreenTarget::new(&self.gpu, SIZE, SIZE).unwrap();
        let mut last = None;
        for frame in 0..20 {
            let scene = scene(frame as f32);
            last = Some(
                target
                    .frame(&self.gpu, &mut self.renderer, View::Scene(&scene))
                    .unwrap(),
            );
        }
        last.unwrap()
    }
}

/// Average difference per channel.
fn difference(a: &RgbaImage, b: &RgbaImage) -> f32 {
    assert_eq!(a.dimensions(), b.dimensions());
    let sum: u32 = a
        .iter()
        .zip(b.iter())
        .map(|(a, b)| u32::from(a.abs_diff(*b)))
        .sum();
    sum as f32 / (a.width() * a.height() * 3) as f32
}

/// A square column that stands on the origin, of many rings, and its joints: one
/// for the bottom, one for the top and both around the middle.
fn column() -> (MeshData, Vec<VertexJoints>) {
    const RINGS: u32 = 24;
    let mut data = MeshData::default();
    for turn in 0..4 {
        let turned = Mat4::from_rotation_y(turn as f32 * std::f32::consts::FRAC_PI_2);
        let base = data.vertices.len() as u32;
        for ring in 0..=RINGS {
            let part = ring as f32 / RINGS as f32;
            for x in [-0.2, 0.2] {
                data.vertices.push(Vertex {
                    position: turned.transform_point3(Vec3::new(x, part * HEIGHT, 0.2)),
                    normal: turned.transform_vector3(Vec3::Z),
                    uv: Vec2::new(x, part),
                });
            }
            if ring < RINGS {
                let first = base + ring * 2;
                data.indices
                    .extend([0, 1, 3, 0, 3, 2].map(|index| first + index));
            }
        }
    }
    let base = data.vertices.len() as u32;
    for (x, z) in [(-0.2, 0.2), (0.2, 0.2), (0.2, -0.2), (-0.2, -0.2)] {
        data.vertices.push(Vertex {
            position: Vec3::new(x, HEIGHT, z),
            normal: Vec3::Y,
            uv: Vec2::ZERO,
        });
    }
    data.indices
        .extend([0, 1, 2, 0, 2, 3].map(|index| base + index));
    let joints = data.vertices.iter().map(|vertex| {
        let top = ((vertex.position.y / HEIGHT - 0.5) * 3.0 + 0.5).clamp(0.0, 1.0);
        VertexJoints {
            joints: [0, 1, 0, 0],
            weights: [1.0 - top, top, 0.0, 0.0],
        }
    });
    let joints = joints.collect();
    (data, joints)
}

/// The bottom turned a little and the top bent over its middle.
fn bent_pose() -> Pose {
    let middle = Vec3::Y * HEIGHT * 0.5;
    let bottom = Mat4::from_rotation_y(0.3);
    let top = bottom
        * Mat4::from_translation(middle)
        * Mat4::from_rotation_z(-1.2)
        * Mat4::from_translation(-middle);
    Pose {
        key: 0,
        joints: vec![bottom, top],
    }
}

/// The mesh that a pose makes of another.
fn bent(data: &MeshData, joints: &[VertexJoints], pose: &Pose) -> MeshData {
    let mut data = data.clone();
    for (vertex, joints) in data.vertices.iter_mut().zip(joints) {
        let follow = |place: &dyn Fn(Mat4) -> Vec3| -> Vec3 {
            let pairs = joints.joints.iter().zip(joints.weights);
            pairs
                .map(|(&joint, weight)| place(pose.joints[usize::from(joint)]) * weight)
                .sum()
        };
        let Vertex {
            position, normal, ..
        } = *vertex;
        vertex.position = follow(&|joint| joint.transform_point3(position));
        vertex.normal = follow(&|joint| joint.transform_vector3(normal));
    }
    data
}

/// A floor under the sun and a lamp, both with shadows, and every effect.
fn stage() -> Scene {
    Scene {
        camera: Camera {
            position: Vec3::new(0.9, 2.2, 3.4),
            ..Default::default()
        }
        .look_at(Vec3::new(0.4, 0.7, 0.0)),
        objects: vec![Object {
            shape: Shape::Plane,
            transform: Mat4::from_scale(Vec3::splat(20.0)),
            material: Material {
                roughness: 0.3,
                ..Default::default()
            },
            ..Default::default()
        }],
        lights: vec![Light {
            position: Vec3::new(1.5, 3.0, 1.5),
            color: Vec3::new(12.0, 24.0, 42.0),
            range: 12.0,
            kind: LightKind::Point,
            shadows: true,
        }],
        ..Default::default()
    }
}

#[test]
fn joints_at_rest_change_nothing() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (data, mut joints) = column();
    // With every kind of rounding of the weights.
    for (vertex, index) in joints.iter_mut().zip(1..) {
        let index = index as f32;
        vertex.weights = [index, index * 0.37, 3.0, 1.0 / index];
    }
    let rigid = studio.mesh(&data);
    let skinned = studio.skinned(&data, &joints);
    let transform = Mat4::from_translation(Vec3::new(0.3, 0.1, -0.2))
        * Mat4::from_rotation_y(0.5)
        * Mat4::from_scale(Vec3::new(1.0, 0.8, 1.3));
    let rest = Pose {
        key: 1,
        joints: vec![Mat4::IDENTITY; 2],
    };
    let expected = studio.still(&studio.show(&stage(), rigid, transform, None));
    let actual = studio.still(&studio.show(&stage(), skinned, transform, Some(rest)));
    assert!(actual == expected);
    let unposed = studio.still(&studio.show(&stage(), skinned, transform, None));
    assert!(unposed == expected);
}

#[test]
fn bent_meshes_look_like_ones_modeled_bent() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (data, joints) = column();
    let pose = bent_pose();
    let straight = studio.mesh(&data);
    let modeled = studio.mesh(&bent(&data, &joints, &pose));
    // Not the first one, whose influences would start at 0.
    studio.skinned(&data, &vec![joints[0]; joints.len()]);
    let skinned = studio.skinned(&data, &joints);
    let transform = Mat4::from_rotation_y(0.2) * Mat4::from_scale(Vec3::new(1.1, 0.9, 1.0));

    // Nor is the pose the first one.
    let mut with_others = stage();
    with_others.poses.push(Pose {
        key: 0,
        joints: vec![Mat4::from_scale(Vec3::splat(9.0)); 5],
    });
    // From above, where only the floor and the shadows of what is out of the
    // picture appear.
    let mut floor = with_others.clone();
    floor.camera.position = Vec3::new(1.6, 0.6, -0.7);
    floor.camera = floor
        .camera
        .look_at(floor.camera.position - Vec3::new(0.0, 1.0, 1e-3));
    for (name, scene) in [("whole", with_others), ("shadow", floor)] {
        let expected = studio.still(&studio.show(&scene, modeled, transform, None));
        let actual = studio.still(&studio.show(&scene, skinned, transform, Some(pose.clone())));
        let unbent = studio.still(&studio.show(&scene, straight, transform, None));
        let error = difference(&actual, &expected);
        let effect = difference(&unbent, &expected);
        assert!(error < 0.02 && effect > 1.0, "{name}: {error}, {effect}");
    }
}

/// The box of the mesh as modeled is out of the picture and away from the light.
#[test]
fn what_joints_bring_into_view_is_drawn() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (data, joints) = column();
    let away = Vec3::new(300.0, 0.0, 0.0);
    let mut far = data.clone();
    for vertex in &mut far.vertices {
        vertex.position += away;
    }
    let near = studio.mesh(&data);
    let far = studio.skinned(&far, &joints);
    let back = Pose {
        key: 0,
        joints: vec![Mat4::from_translation(-away); 2],
    };
    let scene = stage();
    let expected = studio.still(&studio.show(&scene, near, Mat4::IDENTITY, None));
    let actual = studio.still(&studio.show(&scene, far, Mat4::IDENTITY, Some(back)));
    let error = difference(&actual, &expected);
    let effect = difference(&studio.still(&scene), &expected);
    assert!(error < 0.1 && effect > 2.0, "{error}, {effect}");
}

/// A wall of tiles of many colors, all bent to the side by the same amount.
#[test]
fn what_bends_brings_its_history_along() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let corners = [(-0.25, -0.25), (0.25, -0.25), (0.25, 0.25), (-0.25, 0.25)];
    let tile = MeshData {
        vertices: corners
            .map(|(x, y)| Vertex {
                position: Vec3::new(x, y, 0.0),
                normal: Vec3::Z,
                uv: Vec2::ZERO,
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let joints = [VertexJoints {
        joints: [1, 0, 0, 0],
        weights: [1.0, 0.0, 0.0, 0.0],
    }; 4];
    let tile = studio.skinned(&tile, &joints);
    let mut instances = Vec::new();
    for (x, y) in (-6..=6).flat_map(|x| (-6..=6).map(move |y| (x, y))) {
        let color = Vec3::new(
            (x + 6) as f32 / 12.0,
            (y + 6) as f32 / 12.0,
            ((x * 5 + y * 3) & 7) as f32 / 7.0,
        );
        let material = MaterialData {
            base_color: color.extend(1.0),
            ..Default::default()
        };
        instances.push(MeshInstance {
            mesh: tile,
            material: studio.renderer.add_material(&studio.gpu, material).unwrap(),
            transform: Mat4::from_translation(Vec3::new(x as f32, y as f32, 0.0) * 0.6),
            key: 0,
            pose: Some(1),
            sight: Default::default(),
        });
    }
    let height = 6.0;
    // Not a whole number of pixels.
    let step = Vec3::new(2.3, 1.4, 0.0) * height / SIZE as f32;
    let scene = |frame: f32, key| Scene {
        camera: Camera {
            position: Vec3::Z * 5.0,
            projection: Projection::Orthographic { height, far: 50.0 },
            ..Default::default()
        },
        sun: Sun {
            color: Vec3::ZERO,
            ..Default::default()
        },
        sky: Sky {
            zenith: Vec3::ONE,
            horizon: Vec3::ONE,
            ground: Vec3::ONE,
        },
        haze_distance: f32::INFINITY,
        effects: Effects::NONE,
        meshes: instances.clone(),
        poses: vec![
            Pose {
                key: 5,
                joints: vec![Mat4::IDENTITY; 3],
            },
            Pose {
                key,
                joints: vec![Mat4::IDENTITY, Mat4::from_translation(step * frame)],
            },
        ],
        ..Default::default()
    };
    let still = studio.still(&scene(19.0, 0));
    let known = difference(&studio.film(|frame| scene(frame, 7)), &still);
    studio.still(&scene(0.0, 0));
    let unknown = difference(&studio.film(|frame| scene(frame, 0)), &still);
    assert!(known < 2.5 && unknown > 3.0 * known, "{known}, {unknown}");
}

/// As models in centimeters, whose skeleton makes them smaller.
#[test]
fn textures_repeat_by_the_meter_whatever_the_scale_of_the_skeleton() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let image = RgbaImage::from_fn(8, 8, |_, y| {
        [if y < 4 { 255 } else { 0 }, 128, 0, 255].into()
    });
    let texture = TextureData {
        image: &image,
        color_space: ColorSpace::Srgb,
        sampling: Sampling::default(),
    };
    let texture = studio.renderer.add_texture(&studio.gpu, texture);
    let material = MaterialData {
        base_color_texture: Some(texture.unwrap()),
        size: Some(0.5),
        ..Default::default()
    };
    studio.material = studio.renderer.add_material(&studio.gpu, material).unwrap();
    let (data, joints) = column();
    let mut large = data.clone();
    for vertex in &mut large.vertices {
        vertex.position *= 128.0;
    }
    let pose = |scale| Pose {
        key: 0,
        joints: vec![Mat4::from_scale(Vec3::splat(scale)); 2],
    };
    let [meters, large] = [&data, &large].map(|data| studio.skinned(data, &joints));
    let scene = stage();
    let expected = studio.show(&scene, meters, Mat4::IDENTITY, Some(pose(1.0)));
    let expected = studio.still(&expected);
    let small = studio.show(&scene, large, Mat4::IDENTITY, Some(pose(1.0 / 128.0)));
    let apart = difference(&studio.still(&small), &expected);
    assert!(apart < 0.1, "{apart}");
}

#[test]
fn poses_that_do_not_fit_leave_the_mesh_as_modeled() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (data, joints) = column();
    let rigid = studio.mesh(&data);
    let skinned = studio.skinned(&data, &joints);
    let scene = stage();
    let expected = studio.still(&studio.show(&scene, rigid, Mat4::IDENTITY, None));
    let mut short = bent_pose();
    short.joints.pop();
    let short = studio.show(&scene, skinned, Mat4::IDENTITY, Some(short));
    assert!(studio.still(&short) == expected, "short");
    let mut missing = short.clone();
    missing.poses.clear();
    assert!(studio.still(&missing) == expected, "missing");
    // One made for something else does not matter to a mesh that never bends.
    let useless = studio.show(&scene, rigid, Mat4::IDENTITY, Some(bent_pose()));
    assert!(studio.still(&useless) == expected, "rigid");
}

#[test]
fn invalid_joints_return_errors() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (data, joints) = column();
    let mut negative = joints.clone();
    negative[3].weights = [1.0, -1.0, 0.5, 0.0];
    for (joints, expected) in [(&joints[1..], "joints for"), (&negative, "vertex 3")] {
        let result = studio.renderer.add_skinned_mesh(&studio.gpu, &data, joints);
        let message = result.unwrap_err().to_string();
        assert!(message.contains(expected), "{message}");
    }
}

/// The probes see the pose too.
#[test]
fn baked_light_comes_from_bent_meshes() {
    let Some(mut studio) = Studio::new() else {
        return;
    };
    let (data, joints) = column();
    let pose = bent_pose();
    let modeled = studio.mesh(&bent(&data, &joints, &pose));
    let straight = studio.mesh(&data);
    let skinned = studio.skinned(&data, &joints);
    let settings = BakeSettings {
        volume: Some(LightVolume {
            transform: Mat4::from_translation(Vec3::new(0.6, 1.0, 0.0))
                * Mat4::from_scale(Vec3::splat(2.0)),
            spacing: 0.5,
        }),
        ..Default::default()
    };
    let mut bake = |mesh, pose| {
        let scene = studio.show(&stage(), mesh, Mat4::IDENTITY, pose);
        let light = studio
            .renderer
            .bake(&studio.gpu, &scene, &settings)
            .unwrap();
        light.volume.unwrap()
    };
    let expected = bake(modeled, None);
    let actual = bake(skinned, Some(pose));
    let unbent = bake(straight, None);
    // Positive half floats next to each other have bits next to each other.
    let error = |found: &BakedVolume| {
        let pairs = found.distances.iter().zip(&expected.distances);
        let sum: f32 = pairs.map(|(a, b)| f32::from(a.abs_diff(*b))).sum();
        sum / expected.distances.len() as f32
    };
    let (error, effect) = (error(&actual), error(&unbent));
    assert!(error < 0.5 && effect > 20.0, "{error}, {effect}");
}
