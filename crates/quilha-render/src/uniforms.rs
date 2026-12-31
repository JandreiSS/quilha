//! What the renderer sends to `common.wgsl`. Each struct must match its WGSL
//! counterpart, including the alignment.

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};

use crate::clusters::{Clusters, GRID};
use crate::environment::irradiance;
use crate::rays::reference::Paths;
use crate::shadows::{CASCADES, LOCAL_MAPS, ShadowView};
use crate::temporal::{Moment, Viewpoint};
use crate::{Fog, Light, LightKind, Object, Projection, Scene};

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
pub(crate) fn is_mirrored(transform: Mat4) -> bool {
    Mat3::from_mat4(transform).determinant() < 0.0
}

/// Added to the mip of the textures of materials: they are read a little sharper
/// than one picture alone could take, as each pixel is the average of many.
const MIP_BIAS: f32 = -0.5;

/// The size of a picture in pixels, and what each one takes of it.
fn sides((width, height): (u32, u32)) -> Vec4 {
    let size = Vec2::new(width as f32, height as f32);
    Vec4::from((size, size.recip()))
}

/// Matches `Globals` in `common.wgsl`.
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
    irradiance: [Vec4; 3],
    view_depth: Vec4,
    clusters: Vec4,
    cascade_texels: Vec4,
    sun_shadows: [Mat4; CASCADES],
    local_shadows: [Mat4; LOCAL_MAPS],
    previous_view_projection: Mat4,
    previous_sky: Mat4,
    jitter: Vec4,
    temporal: Vec4,
    view: Mat4,
    screen: Vec4,
    lens: Vec4,
    depth_range: Vec4,
    fog: Vec4,
    fog_shape: Vec4,
    paths: Vec4,
    output: Vec4,
    detail: Vec4,
}

impl Globals {
    /// Of a scene that stands still, before [`Globals::at`].
    pub fn new(
        scene: &Scene,
        viewpoint: &Viewpoint,
        clusters: &Clusters,
        cascades: Option<&[ShadowView; CASCADES]>,
        local_shadows: &[ShadowView],
    ) -> Self {
        let forward = scene.camera.forward();
        // 1 if all of the picture is drawn.
        let enlarged = viewpoint.output.1 as f32 / viewpoint.size.1 as f32;
        // Fog takes the place of the haze.
        let haze_distance = match scene.fog {
            Some(_) => f32::INFINITY,
            None => scene.haze_distance.max(1e-3),
        };
        let fog = scene.fog.unwrap_or(Fog {
            color: Vec3::ZERO,
            density: 0.0,
            anisotropy: 0.0,
        });
        let [lens, depth_range] = scene.camera.lens(viewpoint.aspect());
        Self {
            view_projection: viewpoint.view_projection,
            sky_directions: viewpoint.sky.inverse(),
            camera: match scene.camera.projection {
                Projection::Perspective => scene.camera.position.extend(1.0),
                Projection::Orthographic { .. } => (-scene.camera.forward()).extend(0.0),
            },
            to_sun: scene.sun.to_sun().extend(viewpoint.exposure),
            sun_color: scene
                .sun
                .color
                .extend(cascades.map_or(0.0, |_| scene.sun.shadow_distance)),
            zenith: scene.sky.zenith.extend(0.0),
            horizon: scene.sky.horizon.extend(haze_distance),
            ground: scene.sky.ground.extend(0.0),
            irradiance: irradiance(&scene.sky).map(|light| light.extend(0.0)),
            view_depth: forward.extend(-forward.dot(scene.camera.position)),
            clusters: Vec4::new(
                GRID[0] as f32 / viewpoint.size.0 as f32,
                GRID[1] as f32 / viewpoint.size.1 as f32,
                clusters.depth_scale,
                clusters.depth_offset,
            ),
            cascade_texels: cascades.map_or(Vec4::ZERO, |views| {
                Vec4::from_array(views.map(|view| view.texel))
            }),
            sun_shadows: cascades.map_or([Mat4::ZERO; CASCADES], |views| {
                views.map(|view| view.view_projection)
            }),
            local_shadows: std::array::from_fn(|index| {
                local_shadows
                    .get(index)
                    .map_or(Mat4::ZERO, |view| view.view_projection)
            }),
            previous_view_projection: viewpoint.view_projection,
            previous_sky: viewpoint.sky,
            jitter: Vec4::ZERO,
            temporal: Vec4::W * scene.effects.bloom.clamp(0.0, 1.0),
            view: scene.camera.view(),
            screen: sides(viewpoint.size),
            lens,
            depth_range,
            fog: fog.color.max(Vec3::ZERO).extend(fog.density.max(0.0)),
            // At 1, all the light would be in a single direction.
            fog_shape: Vec4::X * fog.anisotropy.clamp(-0.95, 0.95),
            paths: Vec4::ZERO,
            output: sides(viewpoint.output),
            detail: Vec4::new(MIP_BIAS - enlarged.log2(), enlarged, 0.0, 0.0),
        }
    }

    /// Of a picture without anything in 3D: only its size matters.
    pub fn flat(size: (u32, u32)) -> Self {
        Self {
            screen: sides(size),
            output: sides(size),
            ..Self::zeroed()
        }
    }

    /// The same scene in one of the pictures drawn of it.
    pub fn at(&self, moment: &Moment) -> Self {
        let jitter = moment.jitter.extend(0.0);
        Self {
            view_projection: Mat4::from_translation(jitter) * self.view_projection,
            sky_directions: self.sky_directions * Mat4::from_translation(-jitter),
            // Small numbers keep the noise exact.
            jitter: jitter.extend(f32::from(u8::from(moment.has_last)))
                + Vec4::Z * (moment.count % 64) as f32,
            previous_view_projection: moment.previous.view_projection,
            previous_sky: moment.previous.sky,
            temporal: Vec4::new(
                self.to_sun.w / moment.previous.exposure,
                moment.count as f32,
                f32::from(u8::from(moment.is_still)),
                self.temporal.w,
            ),
            ..*self
        }
    }

    /// The same, for rays that leave the pixels. `before` is how many pictures had
    /// them.
    pub fn after(self, before: u32) -> Self {
        Self {
            // Small numbers stay exact.
            paths: Vec4::X * (before % 4096) as f32,
            ..self
        }
    }

    /// The same, for a picture made of paths.
    pub fn with(self, paths: Paths) -> Self {
        let Paths {
            before,
            count,
            joined,
            ..
        } = paths;
        Self {
            paths: Vec4::new(before as f32, count as f32, joined as f32, 0.0),
            ..self
        }
    }
}

/// Matches `Instance` in `common.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Instance {
    model: Mat4,
    normal: Mat4,
    color: Vec4,
    options: Vec4,
    emissive: Vec4,
    previous: Mat4,
    skin: [u32; 4],
    tiling: Vec4,
}

impl Instance {
    /// Leaves everything to the material. `previous` is the transform in the
    /// last frame.
    pub fn from_mesh(transform: Mat4, previous: Mat4) -> Self {
        Self {
            model: transform,
            normal: normal_matrix(transform),
            color: Vec4::ONE,
            options: Vec4::new(0.0, 1.0, 0.0, 0.0),
            emissive: Vec4::ZERO,
            previous,
            skin: [0; 4],
            tiling: Vec4::new(1.0, 1.0, 0.0, 0.0),
        }
    }

    /// `tiling` as `surface_uv` of `common.wgsl` takes it.
    pub fn tiled(self, tiling: Vec4) -> Self {
        Self { tiling, ..self }
    }

    /// Bent by a pose. `first` is where its influences start, and the joints of
    /// the pose in this frame and in the last one.
    pub fn bent(self, first: [usize; 3]) -> Self {
        let [influence, joint, previous] = first.map(|index| index as u32);
        Self {
            skin: [influence + 1, joint, previous, 0],
            ..self
        }
    }

    pub fn from_object(object: &Object, previous: Mat4) -> Self {
        let material = &object.material;
        let grid = f32::from(u8::from(material.grid));
        let metallic = material.metallic.clamp(0.0, 1.0);
        Self {
            color: material.color.extend(material.roughness.clamp(0.0, 1.0)),
            options: Vec4::new(grid, metallic, 0.0, 0.0),
            emissive: material.emissive.extend(0.0),
            ..Self::from_mesh(object.transform, previous)
        }
    }
}

/// Matches `Light` in `lights.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuLight {
    position: Vec3,
    range: f32,
    color: Vec3,
    shadow_layer: i32,
    direction: Vec3,
    shadow_texel: f32,
    cone_scale: f32,
    cone_offset: f32,
    is_point: u32,
    padding: u32,
}

impl GpuLight {
    /// `shadow` is the first of its maps, with meters per texel at one meter.
    pub fn new(light: &Light, shadow: Option<(usize, f32)>) -> Self {
        let (direction, cone_scale, cone_offset) = match light.kind {
            // The same strength at any angle.
            LightKind::Point => (Vec3::ZERO, 0.0, 1.0),
            LightKind::Spot {
                direction,
                inner_angle,
                outer_angle,
            } => {
                let outer = outer_angle.cos();
                // Small enough for the narrowest cones, whose cosines are all
                // close to 1.
                let scale = 1.0 / (inner_angle.cos() - outer).max(1e-6);
                (direction.normalize_or_zero(), scale, -outer * scale)
            }
        };
        Self {
            position: light.position,
            range: light.range,
            color: light.color.max(Vec3::ZERO),
            shadow_layer: shadow.map_or(-1, |(layer, _)| layer as i32),
            direction,
            shadow_texel: shadow.map_or(0.0, |(_, texel)| texel),
            cone_scale,
            cone_offset,
            is_point: u32::from(light.kind == LightKind::Point),
            padding: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
