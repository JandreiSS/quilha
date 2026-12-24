//! Light that comes from the whole sky: two small tables for reflections, drawn
//! by `environment.wgsl`, and a formula for matte surfaces.
//!
//! The sky depends only on the height of the direction, so a table by height
//! and roughness does the job of a cube map.

use glam::Vec3;

use crate::Sky;
use crate::graph::{ColorOutput, Graph, PassSpec, TextureId};
use crate::offscreen::extent;
use crate::pipelines::Pipelines;

pub(crate) const BRDF_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
pub(crate) const SKY_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Both must match `brdf.wgsl`.
const BRDF_SIZE: (u32, u32) = (128, 128);
const SKY_SIZE: (u32, u32) = (256, 32);

pub(crate) struct Environment {
    brdf_table: wgpu::TextureView,
    sky_table: wgpu::TextureView,
    sampler: wgpu::Sampler,
    globals: wgpu::BindGroup,
    has_brdf: bool,
    /// The sky in the table now.
    sky: Option<Sky>,
}

impl Environment {
    pub fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
    ) -> Self {
        let table = |label, (width, height), format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: extent(width, height),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Self {
            brdf_table: table("brdf table", BRDF_SIZE, BRDF_FORMAT),
            sky_table: table("sky light", SKY_SIZE, SKY_FORMAT),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("tables"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            globals: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("environment"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                }],
            }),
            has_brdf: false,
            sky: None,
        }
    }

    /// Sky table, BRDF table and their sampler.
    pub fn resources(&self) -> [wgpu::BindingResource<'_>; 3] {
        [
            wgpu::BindingResource::TextureView(&self.sky_table),
            wgpu::BindingResource::TextureView(&self.brdf_table),
            wgpu::BindingResource::Sampler(&self.sampler),
        ]
    }

    /// Adds the passes that bring the tables up to date, if any is needed, and
    /// returns what they write.
    pub fn passes<'f>(
        &'f self,
        graph: &mut Graph<'f>,
        pipelines: &'f Pipelines,
        sky: &Sky,
    ) -> Vec<TextureId> {
        let mut written = Vec::new();
        let mut draw = |label, view, pipeline| {
            let target = graph.import(label, view);
            let spec = PassSpec {
                label,
                color: Some(ColorOutput {
                    target,
                    resolve: None,
                    clear: wgpu::Color::BLACK,
                }),
                depth: None,
                reads: Vec::new(),
            };
            graph.pass(spec, move |pass, _| {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.globals, &[]);
                pass.draw(0..3, 0..1);
            });
            written.push(target);
        };
        if !self.has_brdf {
            draw("brdf table", &self.brdf_table, &pipelines.brdf_table);
        }
        if self.sky != Some(*sky) {
            draw("sky light", &self.sky_table, &pipelines.sky_table);
        }
        written
    }

    /// The tables now hold what [`Environment::passes`] was asked for.
    pub fn set_drawn(&mut self, sky: &Sky) {
        self.has_brdf = true;
        self.sky = Some(*sky);
    }

    #[cfg(test)]
    pub fn tables(&self) -> [&wgpu::TextureView; 2] {
        [&self.sky_table, &self.brdf_table]
    }

    /// Draws the tables again in the next frame.
    pub fn forget(&mut self) {
        self.has_brdf = false;
        self.sky = None;
    }
}

/// Light a matte surface gets from the sky, divided by pi, as the factors of
/// `1`, `y` and `(3 * y^2 - 1) / 2`, where `y` is the height of its normal.
///
/// These are the zonal harmonics of `sky_color` in `sky.wgsl`, which must be
/// changed together with this.
pub(crate) fn irradiance(sky: &Sky) -> [Vec3; 3] {
    // Integrals, from -1 to 1, of each part of the gradient times 1, y and
    // (3 * y^2 - 1) / 2.
    const TO_ZENITH: [f32; 3] = [2.0 / 3.0, 2.0 / 5.0, 2.0 / 21.0];
    const TO_GROUND: [f32; 3] = [0.85, -0.4865, 0.0723];
    // (2 * l + 1) / 2 times what a matte surface keeps of each: 1, 2/3, 1/4.
    const SCALE: [f32; 3] = [0.5, 1.0, 0.625];

    let mut light = [0, 1, 2].map(|i| {
        ((sky.zenith - sky.horizon) * TO_ZENITH[i] + (sky.ground - sky.horizon) * TO_GROUND[i])
            * SCALE[i]
    });
    light[0] += sky.horizon;
    light
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;

    /// Same as in `sky.wgsl`.
    fn sky_color(sky: &Sky, y: f32) -> Vec3 {
        if y < 0.0 {
            let t = (-y / 0.3).min(1.0);
            sky.horizon.lerp(sky.ground, t * t * (3.0 - 2.0 * t))
        } else {
            sky.horizon.lerp(sky.zenith, y.sqrt())
        }
    }

    #[test]
    fn irradiance_matches_the_integral_of_the_sky() {
        // One part of the gradient at a time, then all of them.
        let sky = |zenith, horizon, ground| Sky {
            zenith,
            horizon,
            ground,
        };
        for sky in [
            sky(Vec3::X, Vec3::Y, Vec3::Z),
            sky(Vec3::splat(3.0), Vec3::splat(3.0), Vec3::splat(3.0)),
            Sky::default(),
        ] {
            let factors = irradiance(&sky);
            for degrees in [-90.0, -50.0, -10.0, 0.0, 25.0, 60.0, 90.0_f32] {
                let normal = Vec3::new(degrees.to_radians().cos(), degrees.to_radians().sin(), 0.0);
                let (rings, slices) = (400, 200);
                let mut expected = Vec3::ZERO;
                for ring in 0..rings {
                    let y = (ring as f32 + 0.5) / rings as f32 * 2.0 - 1.0;
                    let mut weight = 0.0;
                    for slice in 0..slices {
                        let angle = (slice as f32 + 0.5) / slices as f32 * 2.0 * PI;
                        let level = (1.0 - y * y).sqrt();
                        let direction = Vec3::new(level * angle.cos(), y, level * angle.sin());
                        weight += direction.dot(normal).max(0.0);
                    }
                    let area = 4.0 * PI / (rings * slices) as f32;
                    expected += sky_color(&sky, y) * weight * area / PI;
                }
                let y = normal.y;
                let actual = factors[0] + factors[1] * y + factors[2] * (1.5 * y * y - 0.5);
                // What three factors cannot follow.
                assert!(
                    actual.abs_diff_eq(expected, 0.03 * sky.horizon.max_element().max(1.0)),
                    "{degrees}: {actual}, expected {expected}"
                );
            }
        }
    }
}
