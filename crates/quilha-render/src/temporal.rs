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
use crate::{Camera, Gpu, Pose, Projection, Resolution};

/// Pictures that make a still one, if all of its pixels are drawn.
pub(crate) const STILL_SAMPLES: u32 = 16;

/// Pictures that make a still one. With fewer pixels it takes more of them, to
/// draw as many in all.
pub(crate) const fn still_samples(resolution: Resolution) -> u32 {
    match resolution {
        Resolution::Native => STILL_SAMPLES,
        _ => 2 * resolution.places(),
    }
}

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
    /// One of the [`still_samples`] of a scene that stands still. The first may
    /// have a `last` picture too, which it leaves out of the average.
    Still { sample: u32, has_last: bool },
}

/// What a history with another light is worth. See [`Temporal::doubt`].
const DOUBTED_FRAMES: u32 = 3;

/// How a camera shows the scene, before any jitter.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Viewpoint {
    /// What is drawn.
    pub size: (u32, u32),
    /// The final picture.
    pub output: (u32, u32),
    resolution: Resolution,
    /// What colors are multiplied by.
    pub exposure: f32,
    shot: u64,
    is_perspective: bool,
    pub view_projection: Mat4,
    /// Directions to clip space.
    pub sky: Mat4,
}

impl Viewpoint {
    /// To draw all the pixels of a picture of `size`.
    pub fn new(camera: &Camera, size: (u32, u32)) -> Self {
        Self::at(camera, size, Resolution::Native)
    }

    /// To draw a picture of size `output`, or part of its pixels.
    pub fn at(camera: &Camera, output: (u32, u32), resolution: Resolution) -> Self {
        let aspect = aspect(output);
        // Leaving the position out keeps the sky steady far from the origin. An
        // orthographic sky would be a single color, since all rays are parallel.
        let sky = Camera {
            position: Vec3::ZERO,
            near: 1.0,
            projection: Projection::Perspective,
            ..*camera
        };
        Self {
            size: resolution.drawn(output),
            output,
            resolution,
            // Far beyond any use, but inside the limits of f32.
            exposure: camera.exposure.clamp(-32.0, 32.0).exp2(),
            shot: camera.shot,
            is_perspective: camera.projection == Projection::Perspective,
            view_projection: camera.view_projection(aspect),
            sky: sky.view_projection(aspect),
        }
    }

    /// Of the final picture. That of what is drawn may be a little off, as it has
    /// whole pixels.
    pub fn aspect(&self) -> f32 {
        aspect(self.output)
    }

    /// Whether its picture continues the one of `last`.
    fn continues(&self, last: &Self) -> bool {
        let kind = |of: &Self| (of.output, of.resolution, of.shot, of.is_perspective);
        kind(self) == kind(last)
    }
}

fn aspect(size: (u32, u32)) -> f32 {
    size.0 as f32 / size.1 as f32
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
    /// Of the final picture.
    size: (u32, u32),
    /// Whether a library writes to the history, instead of a pass.
    is_lent: bool,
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
        Self::sized(device, (1, 1), false)
    }

    fn sized(device: &wgpu::Device, size: (u32, u32), is_lent: bool) -> Self {
        let texture = |label, (width, height), levels, more| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent(width, height),
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | more,
                view_formats: &[],
            })
        };
        let none = wgpu::TextureUsages::empty();
        let lent = if is_lent {
            wgpu::TextureUsages::STORAGE_BINDING
        } else {
            none
        };
        let history = || texture("history", size, 1, lent).create_view(&Default::default());
        let sizes = pyramid_sizes(size);
        let levels = sizes.len() as u32;
        let pyramid = texture("pyramid", sizes[0], levels, none);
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
            is_lent,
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
    /// `is_lent` is whether a library writes the result.
    pub fn begin(&mut self, gpu: &Gpu, viewpoint: &Viewpoint, is_still: bool, is_lent: bool) {
        if (self.size, self.is_lent) != (viewpoint.output, is_lent) {
            *self = Self::sized(&gpu.device, viewpoint.output, is_lent);
            if is_lent {
                self.fill(gpu);
            }
        }
        let continues = self.last.is_some_and(|last| viewpoint.continues(&last));
        if is_still || !continues {
            self.cut();
        }
        self.next_transforms.clear();
        self.next_poses.clear();
    }

    /// Clears the history. wgpu does it to any texture that it did not see being
    /// written to, which would erase what the library leaves in it.
    fn fill(&self, gpu: &Gpu) {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        for view in &self.history {
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("clear history"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations::default(),
                })],
                ..Default::default()
            });
        }
        gpu.queue.submit([encoder.finish()]);
    }

    /// The next frame starts again, without a history.
    pub fn cut(&mut self) {
        self.last = None;
        self.frames = 0;
        self.transforms.clear();
        self.poses.clear();
    }

    /// The light of the next frame is another, but everything is where it was. What
    /// was joined so far has good edges, so it stays, and counts as few pictures for
    /// the new light to take over soon. DLSS keeps its own history and is not told: it
    /// takes the new light in as fast, and starting over would only cost the edges.
    pub fn doubt(&mut self) {
        self.frames = self.frames.min(DOUBTED_FRAMES);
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
        let jitter = |index| match viewpoint.resolution {
            Resolution::Native => jitter(index, viewpoint.size),
            _ => fine_jitter(index, viewpoint.size),
        };
        let (jitter, count) = match step {
            // Alone, it is best drawn from the center of the pixels.
            Step::Frame if self.last.is_none() => (Vec2::ZERO, 0),
            Step::Frame => {
                let place = self.frames % viewpoint.resolution.places();
                (jitter(place), self.frames)
            }
            Step::Still { sample, .. } => (jitter(sample), sample),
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

/// The same for a picture with more pixels than are drawn, which needs more places
/// in each: here every index has another one, and any number of them in a row
/// fills the pixel evenly.
fn fine_jitter(index: u32, size: (u32, u32)) -> Vec2 {
    let halton = |base: u32| {
        let (mut rest, mut part, mut place) = (index + 1, 1.0, 0.0);
        while rest > 0 {
            part /= base as f32;
            place += part * (rest % base) as f32;
            rest /= base;
        }
        place
    };
    let side = Vec2::new(size.0 as f32, size.1 as f32);
    (Vec2::new(halton(2), halton(3)) * 2.0 - 1.0) / side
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

    /// Each pixel of the final picture needs one drawn close to it.
    #[test]
    fn fine_jitter_passes_by_every_pixel() {
        for resolution in Resolution::ALL.into_iter().skip(1) {
            let enlarged = 100.0 / resolution.percent() as f32;
            let count = resolution.places();
            let places: Vec<_> = (0..count).map(|index| fine_jitter(index, (2, 2))).collect();
            assert!(places.iter().all(|place| place.abs().max_element() < 0.5));
            let sum: Vec2 = places.iter().sum();
            assert!((sum / count as f32).length() < 0.05, "{resolution}: {sum}");
            for x in 0..8 {
                for y in 0..8 {
                    let at = (Vec2::new(x as f32, y as f32) + 0.5) / 8.0 - 0.5;
                    let away = |place: &Vec2| {
                        // The next pixels are drawn too.
                        let away = (at - *place).abs();
                        away.min(1.0 - away).length() * enlarged
                    };
                    let nearest = places.iter().map(away).fold(f32::MAX, f32::min);
                    assert!(nearest < 0.5, "{resolution}, {at}: {nearest}");
                }
            }
        }
    }
}
