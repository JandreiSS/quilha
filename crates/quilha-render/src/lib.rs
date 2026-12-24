//! Quilha's renderer. It knows about GPUs, meshes and scenes to draw, but not
//! about windows libraries, input or game logic.

mod error;
mod gpu;
mod handle;
mod material;
mod mesh;
mod offscreen;
mod pipelines;
mod renderer;
mod scene;
mod surface;
mod texture;

pub use error::RenderError;
pub use gpu::{Gpu, GpuInfo};
pub use handle::{MaterialHandle, MeshHandle, TextureHandle};
pub use image::RgbaImage;
pub use material::MaterialData;
pub use mesh::{MeshData, Vertex};
pub use offscreen::OffscreenTarget;
pub use renderer::Renderer;
pub use scene::{Camera, Material, MeshInstance, Object, Projection, Scene, Shape, Sky, Sun, View};
pub use surface::WindowSurface;
pub use texture::{ColorSpace, Filter, Sampling, TextureData, Wrap};
