use thiserror::Error;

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

    #[error("the GPU rejected the frame: {0}")]
    Validation(String),

    #[error("could not read the image back from the GPU: {0}")]
    Readback(String),
}
