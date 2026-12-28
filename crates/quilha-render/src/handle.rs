use std::sync::atomic::{AtomicU64, Ordering};

/// A slot in one of the renderer's lists, tagged with the renderer it is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Handle {
    renderer: u64,
    index: usize,
}

/// Unique number of a renderer in this process.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RendererId(u64);

impl RendererId {
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub fn handle(self, index: usize) -> Handle {
        Handle {
            renderer: self.0,
            index,
        }
    }

    /// The slot of `handle`, or `None` if another renderer made it. Slots are
    /// never removed, so the ones made here are always valid.
    pub fn index(self, handle: Handle) -> Option<usize> {
        (handle.renderer == self.0).then_some(handle.index)
    }
}

/// A mesh stored by [`Renderer::add_mesh`](crate::Renderer::add_mesh).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshHandle(pub(crate) Handle);

/// A texture stored by [`Renderer::add_texture`](crate::Renderer::add_texture).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureHandle(pub(crate) Handle);

/// A material stored by [`Renderer::add_material`](crate::Renderer::add_material).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaterialHandle(pub(crate) Handle);

/// Baked light stored by [`Renderer::add_light`](crate::Renderer::add_light).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LightHandle(pub(crate) Handle);

/// An image stored by
/// [`Renderer::add_sprite_image`](crate::Renderer::add_sprite_image).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteImageId(pub(crate) Handle);
