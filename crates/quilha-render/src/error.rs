use thiserror::Error;

use crate::ColorSpace;

/// Everything that can go wrong while rendering. Messages say how to fix it.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error(
        "no compatible GPU found (tried: {tried}). Update the graphics driver, or choose a \
         backend with the WGPU_BACKEND variable (vulkan, dx12, metal or gl)"
    )]
    NoAdapter { tried: String },

    #[error("the GPU refused to create a device: {0}. Update the graphics driver")]
    Device(#[from] wgpu::RequestDeviceError),

    #[error("could not create the window surface: {0}")]
    Surface(#[from] wgpu::CreateSurfaceError),

    #[error("this GPU cannot present to the window")]
    SurfaceUnsupported,

    #[error("invalid image size {width}x{height}: each side must be between 1 and {max}")]
    InvalidSize { width: u32, height: u32, max: u32 },

    #[error(
        "{0} cannot read a texture in two formats, which showing a 3D view inside a window needs. \
         Set WGPU_BACKEND to vulkan, dx12 or metal, or update the graphics driver"
    )]
    ViewFormatsUnsupported(String),

    #[error(
        "WGPU_BACKEND={0} is not a known backend. Use vulkan, dx12, metal or gl, or remove the \
         variable"
    )]
    UnknownBackend(String),

    #[error(
        "the GPU stopped responding or its driver was restarted ({0}). Open the program again; \
         if it repeats, update the graphics driver"
    )]
    DeviceLost(String),

    #[error("the GPU ran out of memory. Use a smaller size or close other programs")]
    OutOfMemory,

    #[error("invalid mesh: {0}")]
    InvalidMesh(String),

    #[error(
        "invalid material: {0} is infinite, not a number or, for a size, not above 0. Use a finite value"
    )]
    InvalidMaterial(&'static str),

    #[error(
        "{slot} needs a texture in the {needed:?} color space, but this one is {found:?}. Add the \
         image again with ColorSpace::{needed:?}"
    )]
    WrongColorSpace {
        slot: &'static str,
        needed: ColorSpace,
        found: ColorSpace,
    },

    #[error("the image does not fit its grid: {0}")]
    BadSheet(String),

    #[error(
        "{0} was removed or made by another renderer. Add the texture to the renderer that will use it"
    )]
    ForeignTexture(&'static str),

    #[error("the material was removed or made by another renderer. Add it again")]
    ForeignMaterial,

    #[error("invalid baked light: {0}. Bake the scene again")]
    InvalidLight(String),

    #[error("cannot bake the light: {0}")]
    InvalidBake(String),

    #[error(
        "this GPU cannot trace rays: {0}. Draw without them, or use a GPU with hardware ray \
         tracing and the Vulkan backend"
    )]
    NoRayTracing(String),

    #[error("the GPU rejected the work: {0}")]
    Validation(String),

    #[error("the renderer planned its passes wrong: {0}. This is a bug in Quilha, report it")]
    Passes(String),

    #[error("could not read the image back from the GPU: {0}")]
    Readback(String),
}
