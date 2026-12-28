//! Light worked out ahead of time. Plain data: the renderer makes it and reads
//! it back, and whoever calls decides where to keep it.

use glam::{Mat4, Vec3};

use crate::RenderError;
use crate::baked::{Grid, box_size};

/// Where to work out the light of a scene.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BakeSettings {
    pub volume: Option<LightVolume>,
    /// Up to [`BakedLight::MAX_REFLECTION_PROBES`].
    pub probes: Vec<ReflectionProbe>,
}

impl BakeSettings {
    /// Finds what [`Renderer::bake`](crate::Renderer::bake) would refuse without
    /// looking at the scene. Needs no GPU.
    pub fn check(&self) -> Result<(), RenderError> {
        self.grid().map(|_| ())
    }

    /// Checks everything and tells where to put the probes of the volume.
    pub(crate) fn grid(&self) -> Result<Option<Grid>, RenderError> {
        let checked = || {
            if self.volume.is_none() && self.probes.is_empty() {
                return Err("there is no light volume or reflection probe. Add one".into());
            }
            if self.probes.len() > BakedLight::MAX_REFLECTION_PROBES {
                return Err(format!(
                    "there are {} reflection probes. Remove some: the limit is {}",
                    self.probes.len(),
                    BakedLight::MAX_REFLECTION_PROBES
                ));
            }
            for probe in &self.probes {
                check_bake_box("a reflection probe", probe.transform)?;
                if !probe.position.is_finite() {
                    return Err("the position of a reflection probe is not finite".into());
                }
                let place = probe.transform.inverse().transform_point3(probe.position);
                if place.abs().max_element() > 0.5 + 1e-4 {
                    return Err(format!(
                        "the picture of a reflection probe is taken at {}, outside of its box. \
                         Make its offset smaller",
                        probe.position
                    ));
                }
            }
            self.volume.as_ref().map(LightVolume::grid).transpose()
        };
        checked().map_err(RenderError::InvalidBake)
    }
}

/// A box whose inside is lit by a grid of probes, instead of by the sky.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightVolume {
    /// Takes the unit cube centered at the origin to the box.
    pub transform: Mat4,
    /// Meters between probes, at most.
    pub spacing: f32,
}

impl LightVolume {
    /// No scene should need more meters between probes.
    pub const MAX_SPACING: f32 = 10.0;

    /// Checks everything and tells where to put the probes.
    pub(crate) fn grid(&self) -> Result<Grid, String> {
        check_bake_box("the light volume", self.transform)?;
        if !(self.spacing.is_finite() && self.spacing > 0.0) {
            return Err(format!(
                "the light volume has {} meters between probes. Use more than 0",
                self.spacing
            ));
        }
        let size = box_size(self.transform).to_array().map(f64::from);
        let max = f64::from(BakedLight::MAX_VOLUME_PROBES);
        // Not one more probe because of rounding.
        let counts = |spacing: f64| size.map(|side| (side / spacing - 1e-4).ceil().max(1.0));
        let probes = |spacing| counts(spacing).iter().product::<f64>();
        let spacing = f64::from(self.spacing);
        if probes(spacing) > max {
            let mut enough = spacing;
            while probes(enough) > max {
                enough *= 1.01;
            }
            let enough = (enough * 100.0).ceil() / 100.0;
            let advice = if enough > f64::from(Self::MAX_SPACING) {
                "Make its box smaller".to_owned()
            } else {
                format!("Make its box smaller or use a spacing of {enough:.2} meters")
            };
            return Err(format!(
                "the light volume needs {} probes, more than {max}. {advice}",
                probes(spacing)
            ));
        }
        Ok(Grid {
            transform: self.transform,
            counts: counts(spacing).map(|count| count as u32),
        })
    }
}

/// A box whose inside reflects a picture taken from a point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReflectionProbe {
    /// Takes the unit cube centered at the origin to the box.
    pub transform: Mat4,
    pub position: Vec3,
}

/// The light of a scene, ready for the renderer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BakedLight {
    pub volume: Option<BakedVolume>,
    pub probes: Vec<BakedProbe>,
}

/// What each probe of a [`LightVolume`] receives. Probes are in the center of
/// equal cells, along X first, then Y and then Z.
#[derive(Debug, Clone, PartialEq)]
pub struct BakedVolume {
    pub transform: Mat4,
    /// Probes along each axis.
    pub counts: [u32; 3],
    /// Half floats, RGBA: a square of [`BakedLight::IRRADIANCE_TILE`] texels per
    /// probe. An alpha of 0 marks a probe inside a wall, which has the light
    /// around it.
    pub irradiance: Vec<u16>,
    /// Half floats, RG: the mean distance to what surrounds the probe and the
    /// mean of its square, in a square of [`BakedLight::DISTANCE_TILE`] texels.
    pub distances: Vec<u16>,
}

/// What a [`ReflectionProbe`] sees.
#[derive(Debug, Clone, PartialEq)]
pub struct BakedProbe {
    pub transform: Mat4,
    pub position: Vec3,
    /// Half floats, RGBA: mip by mip, with 6 faces in each.
    pub texels: Vec<u16>,
}

impl BakedLight {
    /// Side of the square of each probe, with a border of one texel.
    pub const IRRADIANCE_TILE: u32 = 8;
    /// Side of the square of each probe, with a border of one texel.
    pub const DISTANCE_TILE: u32 = 16;
    /// Side of the faces of a reflection probe.
    pub const PROBE_SIZE: u32 = 128;
    /// Each mip is rougher than the one before.
    pub const PROBE_MIPS: u32 = 6;
    pub const MAX_VOLUME_PROBES: u32 = 8192;
    pub const MAX_REFLECTION_PROBES: usize = 8;

    /// Checks sizes, that numbers are finite and that boxes are not flat.
    pub fn validate(&self) -> Result<(), RenderError> {
        let checked = || {
            if let Some(volume) = &self.volume {
                volume.validate()?;
            }
            if self.probes.len() > Self::MAX_REFLECTION_PROBES {
                return Err(format!(
                    "it has {} reflection probes, more than {}",
                    self.probes.len(),
                    Self::MAX_REFLECTION_PROBES
                ));
            }
            self.probes.iter().try_for_each(BakedProbe::validate)
        };
        checked().map_err(RenderError::InvalidLight)
    }
}

impl BakedVolume {
    fn validate(&self) -> Result<(), String> {
        check_box("the light volume", self.transform)?;
        let probes = self
            .counts
            .iter()
            .try_fold(1_u32, |total, &count| total.checked_mul(count))
            .filter(|total| (1..=BakedLight::MAX_VOLUME_PROBES).contains(total))
            .ok_or_else(|| {
                format!(
                    "the light volume has {:?} probes, instead of 1 to {} in all",
                    self.counts,
                    BakedLight::MAX_VOLUME_PROBES
                )
            })?;
        let texels = |tile: u32| (probes * tile * tile) as usize;
        check_halves(
            "irradiance",
            &self.irradiance,
            texels(BakedLight::IRRADIANCE_TILE) * 4,
        )?;
        check_halves(
            "distances",
            &self.distances,
            texels(BakedLight::DISTANCE_TILE) * 2,
        )
    }
}

impl BakedProbe {
    fn validate(&self) -> Result<(), String> {
        check_box("a reflection probe", self.transform)?;
        if !self.position.is_finite() {
            return Err("the position of a reflection probe is not finite".into());
        }
        let texels: u32 = (0..BakedLight::PROBE_MIPS)
            .map(|mip| (BakedLight::PROBE_SIZE >> mip).pow(2) * 6)
            .sum();
        check_halves("a reflection probe", &self.texels, texels as usize * 4)
    }
}

fn check_box(what: &str, transform: Mat4) -> Result<(), String> {
    // The inverse is what the shaders use. It is not finite for flat boxes.
    if transform.is_finite() && transform.inverse().is_finite() {
        Ok(())
    } else {
        Err(format!("the box of {what} is flat or not finite"))
    }
}

fn check_bake_box(what: &str, transform: Mat4) -> Result<(), String> {
    check_box(what, transform)
        .map_err(|cause| format!("{cause}. Give each of its sides more than 0 meters"))
}

fn check_halves(what: &str, halves: &[u16], expected: usize) -> Result<(), String> {
    // All the bits of the exponent, only set in infinities and in what is not
    // a number.
    const NOT_FINITE: u16 = 0x7C00;
    if halves.len() != expected {
        return Err(format!(
            "{what} has {} numbers instead of {expected}",
            halves.len()
        ));
    }
    if halves.iter().any(|half| half & NOT_FINITE == NOT_FINITE) {
        return Err(format!("{what} has numbers that are not finite"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> BakedLight {
        BakedLight {
            volume: Some(BakedVolume {
                transform: Mat4::from_scale(Vec3::new(6.0, 3.0, 4.0)),
                counts: [3, 2, 1],
                irradiance: vec![0x3C00; 6 * 8 * 8 * 4],
                distances: vec![0x3C00; 6 * 16 * 16 * 2],
            }),
            probes: vec![BakedProbe {
                transform: Mat4::IDENTITY,
                position: Vec3::ZERO,
                // 128, 64, 32, 16, 8 and 4 texels wide.
                texels: vec![0; 21840 * 6 * 4],
            }],
        }
    }

    #[test]
    fn settings_are_checked_without_a_gpu() {
        let probe = |scale, position| BakeSettings {
            volume: None,
            probes: vec![ReflectionProbe {
                transform: Mat4::from_scale(scale),
                position,
            }],
        };
        let volume = |scale| BakeSettings {
            volume: Some(LightVolume {
                transform: Mat4::from_scale(scale),
                spacing: 1.0,
            }),
            probes: Vec::new(),
        };
        let room = Vec3::new(6.0, 3.0, 4.0);
        probe(room, Vec3::new(3.0, -1.5, 2.0)).check().unwrap();
        volume(room).check().unwrap();
        let flat = Vec3::new(6.0, 0.0, 4.0);
        for (settings, expected) in [
            (probe(flat, Vec3::ZERO), "more than 0 meters"),
            (volume(flat), "more than 0 meters"),
            (probe(room, Vec3::Y * 1.6), "outside of its box"),
            (volume(Vec3::splat(50.0)), "spacing of 2.5"),
        ] {
            let message = settings.check().unwrap_err().to_string();
            assert!(message.contains(expected), "{message}");
        }
        // Not even the largest spacing is enough.
        let message = volume(Vec3::splat(900.0)).check().unwrap_err().to_string();
        assert!(message.ends_with("Make its box smaller"), "{message}");
    }

    #[test]
    fn only_complete_light_is_valid() {
        BakedLight::default().validate().unwrap();
        good().validate().unwrap();

        type Mistake = fn(&mut BakedLight, &mut BakedVolume);
        let mistakes: [(&str, Mistake); 11] = [
            ("no probes", |_, volume| volume.counts[1] = 0),
            ("too many probes", |_, volume| volume.counts[1] = 8192),
            ("overflow", |_, volume| volume.counts = [1 << 16; 3]),
            ("short irradiance", |_, volume| {
                volume.irradiance.pop();
            }),
            ("long distances", |_, volume| volume.distances.push(0)),
            ("infinity", |_, volume| volume.irradiance[7] = 0x7C00),
            ("not a number", |_, volume| volume.distances[7] = 0xFE00),
            ("flat box", |_, volume| {
                volume.transform = Mat4::from_scale(Vec3::new(1.0, 0.0, 1.0));
            }),
            ("short reflection", |light, _| {
                light.probes[0].texels.pop();
            }),
            ("lost reflection", |light, _| {
                light.probes[0].position.x = f32::NAN;
            }),
            ("too many reflections", |light, _| {
                light.probes = vec![light.probes[0].clone(); 9];
            }),
        ];
        for (name, mistake) in mistakes {
            let mut light = good();
            let mut volume = light.volume.take().unwrap();
            mistake(&mut light, &mut volume);
            light.volume = Some(volume);
            let result = light.validate();
            assert!(
                matches!(result, Err(RenderError::InvalidLight(_))),
                "{name}: {result:?}"
            );
        }
    }
}
