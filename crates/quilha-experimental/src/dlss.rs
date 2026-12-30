//! Finds the pixels of a picture that were not drawn with the DLSS of NVIDIA.
//!
//! There is no `unsafe` of ours here: the crate `dlss_wgpu` has the calls to the
//! library of NVIDIA, and this keeps the rules it only has in its text. Without the
//! feature `dlss`, everything here says that it is missing.

#[cfg(feature = "dlss")]
#[path = "dlss/linked.rs"]
mod imp;
#[cfg(not(feature = "dlss"))]
#[path = "dlss/missing.rs"]
mod imp;

pub use imp::{Dlss, Library, create_instance, request_device};

/// One picture for [`Dlss::record`]. The textures are of the same device.
pub struct Picture<'a> {
    /// Linear and already exposed, before tone mapping.
    pub color: &'a wgpu::TextureView,
    /// 1 near and 0 far away.
    pub depth: &'a wgpu::TextureView,
    /// How far each point moved since the last picture, as a part of the picture,
    /// without the jitter.
    pub motion: &'a wgpu::TextureView,
    /// Gets the result. Needs `STORAGE_BINDING`.
    pub output: &'a wgpu::TextureView,
    /// How far the picture was moved, in drawn pixels, to the right and down.
    pub jitter: [f32; 2],
    /// Starts again, as after a cut.
    pub reset: bool,
}
