//! Agrees to use the experimental features of wgpu, which hardware ray tracing
//! still is in wgpu 30.
//!
//! wgpu only takes this agreement from an `unsafe` function. Everything else in
//! Quilha forbids `unsafe`, so the call lives alone in this crate.

pub mod dlss;

/// Lets a device be opened with features named `EXPERIMENTAL`. By itself it
/// turns nothing on.
#[allow(unsafe_code)]
pub const fn experimental_features() -> wgpu::ExperimentalFeatures {
    // SAFETY: the function does nothing but record that we accept that wgpu may
    // have mistakes of its own in these features. The device only gets the ones
    // for ray queries, only on Vulkan, and everything they are used for goes
    // through the safe and validated API of wgpu.
    unsafe { wgpu::ExperimentalFeatures::enabled() }
}
