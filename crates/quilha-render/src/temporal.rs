//! What goes from one picture to the next: smooth edges come from joining many
//! of them, each drawn a fraction of a pixel apart.
//!
//! In a window, `prepass.wgsl` tells where each point was in the last picture,
//! which is where the history is read. For that, the camera and everything with
//! a key are remembered from one frame to the next.

use std::collections::HashMap;

use glam::{Mat4, Vec2, Vec3};

use crate::bloom::pyramid_sizes;
use crate::offscreen::extent;
use crate::pipelines::HDR_FORMAT;
use crate::{Camera, Pose, Projection};

/// Pictures that make a still one.
pub(crate) const STILL_SAMPLES: u32 = 16;
/// Drawn before them if there are reflections, which show the last picture:
/// each one adds a reflection inside of the others.
pub(crate) const WARM_UP: u32 = 4;
/// The same for the light that rays find around surfaces, which takes many of them.
pub(crate) const TRACED_WARM_UP: u32 = 16;

/// How a picture goes on from the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// One of a window, where things move.
    Frame,
    /// One of the [`STILL_SAMPLES`] of a scene that stands still. The first may
    /// have a `last` picture too, which it leaves out of the average.
    Still { sample: u32, has_last: bool },
}

/// How a camera shows the scene, before any jitter.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Viewpoint {
    pub size: (u32, u32),
    /// What colors are multiplied by.
    pub exposure: f32,
    shot: u64,
    is_perspective: bool,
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
            // Far beyond any use, but inside the limits of f32.
            exposure: camera.exposure.clamp(-32.0, 32.0).exp2(),
            shot: camera.shot,
            is_perspective: camera.projection == Projection::Perspective,
            view_projection: camera.view_projection(aspect),
            sky: sky.view_projection(aspect),
        }
    }

    /// Whether its picture continues the one of `last`.
    fn continues(&self, last: &Self) -> bool {
        (self.size, self.shot, self.is_perspective) == (last.size, last.shot, last.is_perspective)
    }
}

/// What the shaders need to know about a [`Step`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment {
    /// How far the picture moves, in clip space.
    pub jitter: Vec2,
    /// Pictures that the new one is joined to.
    pub count: u32,
    /// Whether there is a last picture, even if the new one is not joined to it.
    pub has_last: bool,
    pub is_still: bool,
    /// The camera of the history. The current one if there is none.
    pub previous: Viewpoint,
}

/// The pictures so far, joined in one.
pub(crate) struct Temporal {
    size: (u32, u32),
    /// The last result and the one being drawn, which change places.
    history: [wgpu::TextureView; 2],
    /// The last result halved many times, for effects that blur it.
    pyramid: Vec<wgpu::TextureView>,
    whole_pyramid: wgpu::TextureView,
    /// The last frame, if the next one continues it.
    last: Option<Viewpoint>,
    /// Drawn since the last cut.
    frames: u32,
    /// By key, where things were in the last frame and are in the current one.
    transforms: HashMap<u64, Mat4>,
    next_transforms: HashMap<u64, Mat4>,
    /// The same for the joints of each pose.
    poses: HashMap<u64, Vec<Mat4>>,
    next_poses: HashMap<u64, Vec<Mat4>>,
}

impl Temporal {
    pub fn new(device: &wgpu::Device) -> Self {
        Self::sized(device, (1, 1))
    }

    fn sized(device: &wgpu::Device, size: (u32, u32)) -> Self {
        let texture = |label, (width, height), levels| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent(width, height),
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let history = || texture("history", size, 1).create_view(&Default::default());
        let sizes = pyramid_sizes(size);
        let levels = sizes.len() as u32;
        let pyramid = texture("pyramid", sizes[0], levels);
        // Each is read while the next one is drawn.
        let level = |level| {
            pyramid.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        Self {
            size,
            history: [history(), history()],
            pyramid: (0..levels).map(level).collect(),
            whole_pyramid: pyramid.create_view(&Default::default()),
            last: None,
            frames: 0,
            transforms: HashMap::new(),
            next_transforms: HashMap::new(),
            poses: HashMap::new(),
            next_poses: HashMap::new(),
        }
    }

    /// Gets ready for the next frame, or for all the pictures of a still one.
    pub fn begin(&mut self, device: &wgpu::Device, viewpoint: &Viewpoint, is_still: bool) {
        if self.size != viewpoint.size {
            *self = Self::sized(device, viewpoint.size);
        }
        let continues = self.last.is_some_and(|last| viewpoint.continues(&last));
        if is_still || !continues {
            self.cut();
        }
        self.next_transforms.clear();
        self.next_poses.clear();
    }

    /// The next frame starts again, without a history.
    pub fn cut(&mut self) {
        self.last = None;
        self.frames = 0;
        self.transforms.clear();
        self.poses.clear();
    }

    /// Whether the next picture continues none.
    pub fn is_first(&self) -> bool {
        self.last.is_none()
    }

    /// Where the thing with this key was in the last frame. What is new, or has
    /// no key, was where it is now.
    pub fn previous_transform(&mut self, key: u64, current: Mat4) -> Mat4 {
        if key == 0 {
            return current;
        }
        self.next_transforms.insert(key, current);
        self.transforms.get(&key).copied().unwrap_or(current)
    }

    /// Where the joints of this pose were in the last frame, by the same rules. A
    /// pose with another number of joints is of something else.
    pub fn previous_pose<'a>(&'a mut self, pose: &'a Pose) -> &'a [Mat4] {
        if pose.key == 0 {
            return &pose.joints;
        }
        self.next_poses.insert(pose.key, pose.joints.clone());
        self.poses
            .get(&pose.key)
            .filter(|last| last.len() == pose.joints.len())
            .unwrap_or(&pose.joints)
    }

    /// Makes the textures again in the next picture.
    pub fn forget(&mut self) {
        self.size = (0, 0);
    }

    pub fn moment(&self, step: Step, viewpoint: &Viewpoint) -> Moment {
        let (jitter, count) = match step {
            // Alone, it is best drawn from the center of the pixels.
            Step::Frame if self.last.is_none() => (Vec2::ZERO, 0),
            Step::Frame => (jitter(self.frames, self.size), self.frames),
            Step::Still { sample, .. } => (jitter(sample, self.size), sample),
        };
        Moment {
            jitter,
            count,
            has_last: match step {
                Step::Frame => self.last.is_some(),
                Step::Still { has_last, .. } => has_last,
            },
            is_still: step != Step::Frame,
            previous: self.last.unwrap_or(*viewpoint),
        }
    }

    /// Where the pictures so far are, and where to join the new one to them.
    pub fn textures(&self) -> [&wgpu::TextureView; 2] {
        self.history.each_ref()
    }

    /// Where to halve the joined picture, from half of its size down.
    pub fn pyramid(&self) -> &[wgpu::TextureView] {
        &self.pyramid
    }

    /// The last one made there, with a mip for each level.
    pub fn whole_pyramid(&self) -> &wgpu::TextureView {
        &self.whole_pyramid
    }

    /// The picture was drawn.
    pub fn advance(&mut self, step: Step, viewpoint: &Viewpoint) {
        self.history.swap(0, 1);
        if step == Step::Frame {
            self.last = Some(*viewpoint);
            self.frames = self.frames.wrapping_add(1);
            std::mem::swap(&mut self.transforms, &mut self.next_transforms);
            std::mem::swap(&mut self.poses, &mut self.next_poses);
        }
    }

    #[cfg(test)]
    pub fn replace_views(&mut self, view: &wgpu::TextureView) {
        self.history = [view.clone(), view.clone()];
        self.pyramid.fill(view.clone());
        self.whole_pyramid = view.clone();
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
