//! Quilha's renderer. It knows about GPUs, meshes and scenes to draw, but not
//! about windows libraries, input or game logic.

mod error;
mod gpu;
mod mesh;
mod offscreen;
mod renderer;
mod scene;
mod surface;

pub use error::RenderError;
pub use gpu::{Gpu, GpuInfo};
pub use image::RgbaImage;
pub use offscreen::OffscreenTarget;
pub use renderer::Renderer;
pub use scene::{Camera, Material, Object, Scene, Shape, Sky, Sun, View};
pub use surface::WindowSurface;
