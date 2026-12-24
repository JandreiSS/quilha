//! What goes from one picture to the next: smooth edges come from joining many
//! of them, each drawn a fraction of a pixel apart.

use glam::{Mat4, Vec2, Vec3};

use crate::offscreen::extent;
use crate::pipelines::HDR_FORMAT;
use crate::{Camera, Projection};

/// Pictures that make a still one.
pub(crate) const STILL_SAMPLES: u32 = 16;

/// How a picture goes on from the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// One of a window, where things move.
    Frame,
    /// One of the [`STILL_SAMPLES`] of a scene that stands still.
    Still { sample: u32 },
}

/// What a camera shows, before any jitter.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Viewpoint {
    pub size: (u32, u32),
    pub view_projection: Mat4,
    /// Directions to clip space.
    pub sky: Mat4,
}

impl Viewpoint {
    pub fn new(camera: &Camera, size: (u32, u32)) -> Self {
        let aspect = size.0 as f32 / size.1 as f32;
        // Leaving the position out keeps the sky steady far from the origin. An
        // orthographic sky would be a single color, since all rays are parallel.
        let sky = Camera {
            position: Vec3::ZERO,
            near: 1.0,
            projection: Projection::Perspective,
            ..*camera
        };
        Self {
            size,
            view_projection: camera.view_projection(aspect),
            sky: sky.view_projection(aspect),
        }
    }
}

/// What the shaders need to know about a [`Step`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment {
    /// How far the picture moves, in clip space.
    pub jitter: Vec2,
    /// Pictures already in the history.
    pub count: u32,
}

/// The pictures so far, joined in one.
pub(crate) struct Temporal {
    size: (u32, u32),
    /// The last result and the one being drawn, which change places.
    history: [wgpu::TextureView; 2],
}

impl Temporal {
    pub fn new(device: &wgpu::Device) -> Self {
        Self::sized(device, (1, 1))
    }

    fn sized(device: &wgpu::Device, size: (u32, u32)) -> Self {
        let texture = || {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("history"),
                    size: extent(size.0, size.1),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Self {
            size,
            history: [texture(), texture()],
        }
    }

    /// Gets ready for pictures of this size.
    pub fn prepare(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self.size != size {
            *self = Self::sized(device, size);
        }
    }

    /// Makes the textures again in the next picture.
    pub fn forget(&mut self) {
        self.size = (0, 0);
    }

    pub fn moment(&self, step: Step) -> Moment {
        match step {
            Step::Frame => Moment {
                jitter: Vec2::ZERO,
                count: 0,
            },
            Step::Still { sample } => Moment {
                jitter: jitter(sample, self.size),
                count: sample,
            },
        }
    }

    /// Where the pictures so far are, and where to join the new one to them.
    pub fn textures(&self) -> [&wgpu::TextureView; 2] {
        self.history.each_ref()
    }

    /// The picture was drawn.
    pub fn advance(&mut self) {
        self.history.swap(0, 1);
    }

    #[cfg(test)]
    pub fn replace_views(&mut self, view: &wgpu::TextureView) {
        self.history = [view.clone(), view.clone()];
    }
}

/// Moves a picture by less than half a pixel, in clip space.
///
/// Follows the Halton sequence of bases 2 and 3, which fills the pixel evenly
/// at any time. Only the order of its numbers is kept, so each of 16 rows and
/// columns of the pixel has one place: the average is the center, and an edge
/// in the middle of a pixel covers exactly half of it.
fn jitter(index: u32, size: (u32, u32)) -> Vec2 {
    const X: [u8; 16] = [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15];
    const Y: [u8; 16] = [0, 6, 11, 2, 8, 13, 4, 10, 15, 1, 7, 12, 3, 9, 14, 5];
    let index = index as usize % X.len();
    let place = |order: u8, side: u32| ((f32::from(order) + 0.5) / 8.0 - 1.0) / side as f32;
    Vec2::new(place(X[index], size.0), place(Y[index], size.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_covers_the_pixel_evenly() {
        // In pixels, with sides of different sizes.
        let size = (200, 50);
        let places: Vec<_> = (0..16)
            .map(|index| jitter(index, size) * Vec2::new(100.0, 25.0))
            .collect();
        let sum: Vec2 = places.iter().sum();
        assert!(sum.length() < 1e-5, "{sum}");
        for axis in 0..2 {
            let mut sorted: Vec<_> = places.iter().map(|place| place[axis]).collect();
            sorted.sort_by(f32::total_cmp);
            for (index, place) in sorted.into_iter().enumerate() {
                let expected = (index as f32 + 0.5) / 16.0 - 0.5;
                assert!((place - expected).abs() < 1e-5, "{index}: {place}");
            }
        }
        // Any four in a row reach every quarter of the pixel, or almost.
        for four in places.windows(4) {
            let sum: Vec2 = four.iter().sum();
            assert!(sum.length() < 1.0, "{four:?}");
        }
        assert_eq!(jitter(16, size), jitter(0, size));
    }
}
