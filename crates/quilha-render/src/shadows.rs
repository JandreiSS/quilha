//! What each light sees when it draws its shadow maps.

use glam::camera::rh::proj::directx::orthographic;
use glam::camera::rh::view::look_to_mat4;
use glam::{Mat4, Vec3};

use crate::bounds::Aabb;
use crate::pipelines::DEPTH_FORMAT;
use crate::{Camera, Projection, Sun};

/// Maps of the sun. Each covers more than the one before, with less detail.
/// This and the size must match `shadows.wgsl`.
pub(crate) const CASCADES: usize = 4;
const SUN_MAP_SIZE: u32 = 2048;
/// Texels around what a cascade must cover: the reach of the filter, one for
/// the position that jumps between texels and the offset of the shader.
const MARGIN: f32 = 7.0;
/// 1 makes each cascade grow by the same factor, best for what is close; 0 by
/// the same distance.
const LOGARITHMIC: f32 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShadowView {
    pub view_projection: Mat4,
    /// Meters per texel.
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
    let direction = -sun.to_sun();
    let up = if direction.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    // Only turns. Larger Z is closer to the sun.
    let light = look_to_mat4(Vec3::ZERO, direction, up);
    let casters = casters.transformed(&light);
    let start = near.max(end * 1e-3);
    Some(std::array::from_fn(|index| {
        let part = (index + 1) as f32 / CASCADES as f32;
        let even = start + (end - start) * part;
        let growing = start * (end / start).powf(part);
        let far = even + (growing - even) * LOGARITHMIC;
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
        let center = light.transform_point3(camera.position + camera.forward() * distance);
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
            view_projection: projection * light,
            texel,
        }
    }))
}

/// The textures the lights draw to, and how shaders read them.
pub(crate) struct ShadowMaps {
    /// Every cascade, for shaders.
    pub sun: wgpu::TextureView,
    /// One by one, to be drawn.
    pub sun_layers: [wgpu::TextureView; CASCADES],
    pub sampler: wgpu::Sampler,
}

impl ShadowMaps {
    pub fn new(device: &wgpu::Device) -> Self {
        let sun = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sun shadows"),
            size: wgpu::Extent3d {
                width: SUN_MAP_SIZE,
                height: SUN_MAP_SIZE,
                depth_or_array_layers: CASCADES as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            sun: sun.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            }),
            sun_layers: std::array::from_fn(|layer| {
                sun.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer as u32,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            }),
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
}
