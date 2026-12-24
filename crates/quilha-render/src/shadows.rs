//! What each light sees when it draws its shadow maps.

use glam::camera::rh::proj::directx::{orthographic, perspective};
use glam::camera::rh::view::look_to_mat4;
use glam::{Mat4, Vec3};

use crate::bounds::Aabb;
use crate::pipelines::DEPTH_FORMAT;
use crate::{Camera, Light, LightKind, Projection, Sun};

/// Maps of the sun. Each covers more than the one before, with less detail.
/// This and the size must match `shadows.wgsl`.
pub(crate) const CASCADES: usize = 4;
const SUN_MAP_SIZE: u32 = 2048;
/// Maps shared by the lamps: 1 for a spot, 6 for a point light. This and the
/// size must match `common.wgsl` and `shadows.wgsl`.
pub(crate) const LOCAL_MAPS: usize = 16;
const LOCAL_MAP_SIZE: u32 = 1024;
/// Texels around what a cascade must cover: the reach of the filter, one for
/// the position that jumps between texels and the offset of the shader.
const MARGIN: f32 = 7.0;
/// 1 makes each cascade grow by the same factor, best for what is close; 0 by
/// the same distance.
const LOGARITHMIC: f32 = 0.8;
/// In meters, how much of the distance in view counts for the cascades to grow
/// by the same distance. More would take the detail away from what is close.
const EVEN_DISTANCE: f32 = 60.0;
/// Nothing casts shadows closer to a lamp than this part of its range, up to
/// this many meters.
const NEAREST_CASTER: (f32, f32) = (1e-3, 0.01);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShadowView {
    pub view_projection: Mat4,
    /// Meters per texel. For a lamp, at one meter from it.
    pub texel: f32,
}

/// The maps that give shadows to what `camera` sees up to
/// [`Sun::shadow_distance`]. `casters` is the box around everything that may
/// cast them, in view or not. Returns `None` without shadows to draw.
///
/// Each cascade starts at the camera, so where one ends the next still works.
/// They only move by whole texels and never turn or change size with the
/// camera, or the edges of the shadows would flicker.
pub(crate) fn cascades(
    camera: &Camera,
    aspect: f32,
    sun: &Sun,
    casters: &Aabb,
) -> Option<[ShadowView; CASCADES]> {
    let near = camera.near.max(0.0);
    let mut end = sun.shadow_distance;
    // Half of the diagonal of the picture: at one meter, or at any distance.
    let slope = match camera.projection {
        Projection::Perspective => (camera.fov_y * 0.5).tan(),
        Projection::Orthographic { height, far } => {
            end = far.min(end);
            height * 0.5
        }
    } * aspect.hypot(1.0);
    let is_dark = sun.color.max_element() <= 0.0;
    if sun.shadow_distance.is_nan()
        || end <= near
        || is_dark
        || !casters.is_finite()
        || !slope.is_finite()
    {
        return None;
    }

    let end = end.min(1e6);
    let light = sun_view(sun);
    let casters = casters.transformed(&light);
    let even_end = end.min(near + EVEN_DISTANCE);
    let start = near.max(even_end * 1e-3);
    Some(std::array::from_fn(|index| {
        let part = (index + 1) as f32 / CASCADES as f32;
        let even = start + (even_end - start) * part;
        let growing = start * (end / start).powf(part);
        let far = if index + 1 == CASCADES {
            end
        } else {
            even + (growing - even) * LOGARITHMIC
        };
        // The smallest sphere around what the camera sees from `near` to `far`.
        let (distance, radius) = match camera.projection {
            Projection::Perspective => {
                let distance = (0.5 * (near + far) * (1.0 + slope * slope)).min(far);
                (distance, (far - distance).hypot(far * slope))
            }
            Projection::Orthographic { .. } => {
                (0.5 * (near + far), slope.hypot(0.5 * (far - near)))
            }
        };
        let center = camera.position + camera.forward() * distance;
        cascade(&light, &casters, center, radius)
    }))
}

/// Maps for whatever is around a point, seen from anywhere: each reaches twice as
/// far as the one before. Returns `None` if there is no sun.
pub(crate) fn cascades_around(
    center: Vec3,
    radius: f32,
    sun: &Sun,
    casters: &Aabb,
) -> Option<[ShadowView; CASCADES]> {
    if sun.color.max_element() <= 0.0 || !casters.is_finite() {
        return None;
    }
    let light = sun_view(sun);
    let casters = casters.transformed(&light);
    Some(std::array::from_fn(|index| {
        cascade(&light, &casters, center, radius * (1 << index) as f32)
    }))
}

/// Only turns the world. Larger Z is closer to the sun.
fn sun_view(sun: &Sun) -> Mat4 {
    let direction = -sun.to_sun();
    let up = if direction.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    look_to_mat4(Vec3::ZERO, direction, up)
}

/// The map of a sphere. `casters` are already turned by `light`.
fn cascade(light: &Mat4, casters: &Aabb, center: Vec3, radius: f32) -> ShadowView {
    let center = light.transform_point3(center);
    let size = SUN_MAP_SIZE as f32;
    let half = radius * size / (size - 2.0 * MARGIN);
    let texel = 2.0 * half / size;
    let [x, y] = [center.x, center.y].map(|place| (place / texel).floor() * texel);
    // Whatever is towards the sun casts shadows into the sphere, and
    // whatever is past it may still use this map.
    let top = casters.max.z.max(center.z + radius) + radius * 0.01;
    let bottom = casters.min.z.min(center.z - radius) - radius * 0.01;
    // Swapping near and far reverses the depth.
    let projection = orthographic(x - half, x + half, y - half, y + half, -bottom, -top);
    ShadowView {
        view_projection: projection * *light,
        texel,
    }
}

/// The maps of a lamp with finite values. Those of a point light are the faces
/// of a cube, in the order of `cube_face` in `shadows.wgsl`.
pub(crate) fn local_views(light: &Light) -> Vec<ShadowView> {
    let view = |direction: Vec3, slope: f32| {
        let up = if direction.y.abs() > 0.99 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let size = LOCAL_MAP_SIZE as f32;
        // Wider, so the filter always reads from the same map.
        let slope = slope * size / (size - 2.0 * MARGIN);
        // Swapping near and far reverses the depth.
        let projection = perspective(
            2.0 * slope.atan(),
            1.0,
            light.range,
            (light.range * NEAREST_CASTER.0).min(NEAREST_CASTER.1),
        );
        ShadowView {
            view_projection: projection * look_to_mat4(light.position, direction, up),
            texel: 2.0 * slope / size,
        }
    };
    match light.kind {
        LightKind::Point => [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .map(|direction| view(direction, 1.0))
        .to_vec(),
        LightKind::Spot {
            direction,
            outer_angle,
            ..
        } => {
            // A flat map cannot cover half a turn: past this, there is no shadow.
            let angle = outer_angle.clamp(0.01, 85_f32.to_radians());
            vec![view(direction.normalize_or(Vec3::NEG_Y), angle.tan())]
        }
    }
}

/// The textures the lights draw to, and how shaders read them. They take 64 MB
/// each, so they are only made for scenes with shadows.
pub(crate) struct ShadowMaps {
    pub sun: Option<MapArray>,
    pub local: Option<MapArray>,
    pub sampler: wgpu::Sampler,
    /// Stands for the ones that do not exist, which shaders never read.
    empty: MapArray,
}

pub(crate) struct MapArray {
    /// Every map, for shaders.
    pub all: wgpu::TextureView,
    /// One by one, to be drawn.
    pub layers: Vec<wgpu::TextureView>,
}

impl MapArray {
    fn new(device: &wgpu::Device, label: &str, size: u32, layers: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self::of(&texture)
    }

    /// The views of a texture of many layers. Only the first mip is drawn.
    pub fn of(texture: &wgpu::Texture) -> Self {
        let layer = |layer| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        Self {
            all: texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            }),
            layers: (0..texture.depth_or_array_layers()).map(layer).collect(),
        }
    }
}

impl ShadowMaps {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            sun: None,
            local: None,
            empty: MapArray::new(device, "no shadows", 1, 1),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("shadows"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                // Lit where the surface is as close to the light as the map.
                compare: Some(wgpu::CompareFunction::GreaterEqual),
                ..Default::default()
            }),
        }
    }

    /// Makes the maps that are needed and do not exist. Returns whether it made
    /// any, which changes [`ShadowMaps::views`].
    pub fn prepare(&mut self, device: &wgpu::Device, sun: bool, local: bool) -> bool {
        let mut is_new = false;
        if sun && self.sun.is_none() {
            let layers = CASCADES as u32;
            self.sun = Some(MapArray::new(device, "sun shadows", SUN_MAP_SIZE, layers));
            is_new = true;
        }
        if local && self.local.is_none() {
            let layers = LOCAL_MAPS as u32;
            self.local = Some(MapArray::new(
                device,
                "local shadows",
                LOCAL_MAP_SIZE,
                layers,
            ));
            is_new = true;
        }
        is_new
    }

    /// Makes the maps again when needed.
    pub fn forget(&mut self) {
        self.sun = None;
        self.local = None;
    }

    #[cfg(test)]
    pub fn replace_views(&mut self, view: &wgpu::TextureView) {
        for maps in [&mut self.sun, &mut self.local].into_iter().flatten() {
            maps.all = view.clone();
            maps.layers.fill(view.clone());
        }
    }

    /// Those of the sun and of the lamps, for shaders.
    pub fn views(&self) -> [&wgpu::TextureView; 2] {
        [&self.sun, &self.local].map(|maps| &maps.as_ref().unwrap_or(&self.empty).all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASPECT: f32 = 16.0 / 9.0;
    const SUNS: [Vec3; 4] = [
        Vec3::new(0.7, -1.0, -0.4),
        Vec3::new(-0.62, -0.42, -0.55),
        Vec3::NEG_Y,
        Vec3::new(1.0, -0.02, 0.0),
    ];
    const CASTERS: Aabb = Aabb {
        min: Vec3::new(-30.0, -1.0, -30.0),
        max: Vec3::new(30.0, 25.0, 30.0),
    };

    fn sun(direction: Vec3) -> Sun {
        Sun {
            direction,
            shadow_distance: 40.0,
            ..Default::default()
        }
    }

    fn cameras() -> [Camera; 2] {
        let camera = Camera {
            position: Vec3::new(3.0, 2.0, -5.0),
            ..Default::default()
        }
        .look_at(Vec3::new(-4.0, 0.0, 3.0));
        [
            camera,
            Camera {
                projection: Projection::Orthographic {
                    height: 12.0,
                    far: 100.0,
                },
                ..camera
            },
        ]
    }

    fn drawn(camera: &Camera, direction: Vec3) -> [ShadowView; CASCADES] {
        cascades(camera, ASPECT, &sun(direction), &CASTERS).unwrap()
    }

    /// Texels of the map from its center, and the depth.
    fn place(view: &ShadowView, point: Vec3) -> Vec3 {
        let half = SUN_MAP_SIZE as f32 / 2.0;
        view.view_projection.project_point3(point) * Vec3::new(half, half, 1.0)
    }

    #[test]
    fn cascades_cover_what_the_camera_sees() {
        for camera in cameras() {
            let up = camera.right().cross(camera.forward());
            for direction in SUNS {
                let views = drawn(&camera, direction);
                let mut end = 0.0;
                for (index, view) in views.iter().enumerate() {
                    // How far along the middle of the picture the map reaches.
                    let edge = SUN_MAP_SIZE as f32 / 2.0 - MARGIN + 0.01;
                    let covers = |distance: f32| {
                        let half = match camera.projection {
                            Projection::Perspective => distance * (camera.fov_y / 2.0).tan(),
                            Projection::Orthographic { height, .. } => height / 2.0,
                        };
                        [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                            .into_iter()
                            .all(|(x, y)| {
                                let point = camera.position
                                    + camera.forward() * distance
                                    + camera.right() * half * ASPECT * x
                                    + up * half * y;
                                let place = place(view, point);
                                place.x.abs().max(place.y.abs()) <= edge
                                    && (0.0..=1.0).contains(&place.z)
                            })
                    };
                    // The whole stretch is covered, from the camera on.
                    let reach = (1..=4000)
                        .map(|step| step as f32 * 0.01)
                        .take_while(|&distance| distance < camera.near || covers(distance))
                        .last()
                        .unwrap_or_default();
                    assert!(reach > end, "cascade {index}: {reach} after {end}");
                    end = reach;
                }
                assert!(end >= 39.98, "{end}");
                // Any sphere around the picture is at least this large, however
                // the maps are turned.
                let half = match camera.projection {
                    Projection::Perspective => 40.0 * (camera.fov_y / 2.0).tan(),
                    Projection::Orthographic { height, .. } => height / 2.0,
                };
                let covered = views[CASCADES - 1].texel * (SUN_MAP_SIZE as f32 / 2.0 - MARGIN);
                assert!(covered >= 0.9999 * half * ASPECT.hypot(1.0), "{covered}");
            }
        }
    }

    #[test]
    fn far_shadows_keep_the_detail_of_the_close_ones() {
        for camera in cameras() {
            let texels = |shadow_distance| {
                let sun = Sun {
                    shadow_distance,
                    ..sun(SUNS[0])
                };
                let camera = Camera {
                    projection: match camera.projection {
                        Projection::Orthographic { height, .. } => {
                            Projection::Orthographic { height, far: 1e6 }
                        }
                        perspective => perspective,
                    },
                    ..camera
                };
                cascades(&camera, ASPECT, &sun, &CASTERS)
                    .unwrap()
                    .map(|view| view.texel)
            };
            let usual = texels(60.0);
            for distance in [100.0, 1000.0, 10_000.0] {
                let far = texels(distance);
                assert!(far[0] < usual[0] * 1.3, "{distance}: {far:?}, {usual:?}");
                assert!(far.is_sorted_by(|a, b| a < b), "{distance}: {far:?}");
                // The last one still reaches the end.
                assert!(far[3] * SUN_MAP_SIZE as f32 >= distance * 0.99);
            }
        }
    }

    #[test]
    fn the_whole_scene_is_within_the_depth_of_the_maps() {
        for direction in SUNS {
            for view in drawn(&cameras()[0], direction) {
                for corner in CASTERS.corners() {
                    let depth = place(&view, corner).z;
                    assert!((0.0..=1.0).contains(&depth), "{direction}: {depth}");
                }
            }
        }
    }

    #[test]
    fn moving_the_camera_moves_the_maps_by_whole_texels() {
        for camera in cameras() {
            for direction in SUNS {
                let before = drawn(&camera, direction);
                for step in [0.003, 0.17, 2.9] {
                    let moved = Camera {
                        position: camera.position + Vec3::new(step, step * 0.3, -step),
                        ..camera
                    };
                    for (before, after) in before.iter().zip(drawn(&moved, direction)) {
                        assert_eq!(before.texel, after.texel);
                        let point = Vec3::new(1.0, 0.5, -1.0);
                        let shift = place(&after, point) - place(before, point);
                        for shift in [shift.x, shift.y] {
                            assert!((shift - shift.round()).abs() < 0.02, "{shift}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn turning_the_camera_keeps_the_scale_and_the_axes() {
        for camera in cameras() {
            for direction in SUNS {
                let turned = Camera {
                    yaw: camera.yaw + 1.1,
                    pitch: camera.pitch - 0.3,
                    ..camera
                };
                let pairs = drawn(&camera, direction)
                    .into_iter()
                    .zip(drawn(&turned, direction));
                for (before, after) in pairs {
                    assert_eq!(before.texel, after.texel);
                    for axis in Vec3::AXES {
                        let across = |view: &ShadowView| {
                            (place(view, axis) - place(view, Vec3::ZERO)).truncate()
                        };
                        let (before, after) = (across(&before), across(&after));
                        assert!(before.abs_diff_eq(after, 0.02), "{before} {after}");
                    }
                }
            }
        }
    }

    #[test]
    fn some_scenes_have_no_shadows_of_the_sun() {
        let camera = cameras()[0];
        let normal = sun(SUNS[0]);
        let none = |sun: Sun, casters: &Aabb| cascades(&camera, ASPECT, &sun, casters).is_none();
        assert!(!none(normal, &CASTERS));
        assert!(none(normal, &Aabb::EMPTY));
        for shadow_distance in [0.0, -1.0, f32::NAN] {
            let sun = Sun {
                shadow_distance,
                ..normal
            };
            assert!(none(sun, &CASTERS));
        }
        let dark = Sun {
            color: Vec3::ZERO,
            ..normal
        };
        assert!(none(dark, &CASTERS));
        let endless = Sun {
            shadow_distance: f32::INFINITY,
            ..normal
        };
        let views = cascades(&camera, ASPECT, &endless, &CASTERS).unwrap();
        assert!(views.iter().all(|view| view.view_projection.is_finite()));
    }

    fn lamp(kind: LightKind) -> Light {
        Light {
            position: Vec3::new(1.0, 2.0, -3.0),
            color: Vec3::ONE,
            range: 8.0,
            kind,
            shadows: true,
        }
    }

    /// Whether the filter around a point reads only from this map.
    fn holds(view: &ShadowView, point: Vec3) -> bool {
        let clip = view.view_projection * point.extend(1.0);
        let place = clip.truncate() / clip.w;
        let edge = 1.0 - 2.0 * (MARGIN - 0.1) / LOCAL_MAP_SIZE as f32;
        clip.w > 0.0 && place.x.abs().max(place.y.abs()) <= edge && (0.0..=1.0).contains(&place.z)
    }

    #[test]
    fn six_maps_surround_a_point_light() {
        let light = lamp(LightKind::Point);
        let views = local_views(&light);
        assert_eq!(views.len(), 6);
        for x in -4..=4 {
            for y in -4..=4 {
                for z in -4..=4 {
                    let direction = Vec3::new(x as f32, y as f32, z as f32);
                    let size = direction.abs();
                    let largest = size.max_element();
                    if largest == 0.0 {
                        continue;
                    }
                    // Any of the faces a shader may pick on an edge.
                    for axis in (0..3).filter(|&axis| size[axis] == largest) {
                        let face = axis * 2 + usize::from(direction[axis] < 0.0);
                        for distance in [0.02, 1.0, 7.9] {
                            let point = light.position + direction.normalize() * distance;
                            assert!(holds(&views[face], point), "{direction} {distance}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn one_map_covers_the_cone_of_a_spot() {
        for direction in [Vec3::NEG_Y, Vec3::new(0.4, -1.0, 2.0), Vec3::X] {
            for outer_angle in [0.02_f32, 0.6, 1.4] {
                let light = lamp(LightKind::Spot {
                    direction,
                    inner_angle: 0.01,
                    outer_angle,
                });
                let views = local_views(&light);
                assert_eq!(views.len(), 1);
                let axis = direction.normalize();
                let side = axis.any_orthonormal_vector();
                for turn in 0..16 {
                    let side = glam::Quat::from_axis_angle(axis, turn as f32 * 0.4) * side;
                    let edge = axis * outer_angle.cos() + side * outer_angle.sin();
                    assert!(holds(&views[0], light.position + edge * 7.9));
                    assert!(holds(&views[0], light.position + axis * 0.02));
                }
            }
        }
        // Too wide or without direction: still something finite.
        for (direction, outer_angle) in [(Vec3::X, 3.0), (Vec3::ZERO, 0.0)] {
            let views = local_views(&lamp(LightKind::Spot {
                direction,
                inner_angle: 0.0,
                outer_angle,
            }));
            assert!(views[0].view_projection.is_finite());
        }
    }
}
