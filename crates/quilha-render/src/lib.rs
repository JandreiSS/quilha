//! Quilha's renderer. It knows about GPUs, meshes and scenes to draw, but not
//! about windows libraries, input or game logic.

mod baked;
mod bloom;
mod bounds;
mod clusters;
mod environment;
mod error;
mod fog;
mod gpu;
mod graph;
mod handle;
mod light;
mod lighting;
mod material;
mod mesh;
mod occlusion;
mod offscreen;
mod overlay;
mod pipelines;
mod profiler;
mod rays;
mod reflections;
mod renderer;
mod resolution;
mod scene;
mod screen;
mod shaders;
mod shadows;
mod sprites;
mod surface;
mod temporal;
mod texture;
mod uniforms;
mod upscaler;

pub use error::RenderError;
pub use gpu::{Gpu, GpuInfo};
pub use handle::{LightHandle, MaterialHandle, MeshHandle, SpriteImageId, TextureHandle};
pub use image::RgbaImage;
pub use light::{BakeSettings, BakedLight, BakedProbe, BakedVolume, LightVolume, ReflectionProbe};
pub use lighting::Lighting;
pub use material::MaterialData;
pub use mesh::{MeshData, Vertex, VertexJoints};
pub use offscreen::OffscreenTarget;
pub use overlay::{Overlay, OverlayItem, Place, point_size, text_width};
pub use profiler::{FrameTimings, PassTiming};
pub use renderer::Renderer;
pub use resolution::Resolution;
pub use scene::{
    Camera, Effects, Fog, Light, LightKind, Material, MeshInstance, Object, Pose, Projection,
    Scene, Shape, Sight, Sky, Sun, View,
};
pub use sprites::{Sprite, SpriteSheet};
pub use surface::WindowSurface;
pub use texture::{ColorSpace, Filter, Sampling, TextureData, Wrap};
pub use upscaler::Upscaler;
