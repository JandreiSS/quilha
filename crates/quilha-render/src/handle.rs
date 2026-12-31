use std::sync::atomic::{AtomicU64, Ordering};

/// A slot in one of the renderer's lists, tagged with the renderer it is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Handle {
    renderer: u64,
    index: usize,
    /// How many times the slot was given to another before.
    generation: u32,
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
            generation: 0,
        }
    }

    /// The slot of `handle`, or `None` if another renderer made it. For lists
    /// whose slots are never given to another.
    pub fn index(self, handle: Handle) -> Option<usize> {
        self.made(handle).then_some(handle.index)
    }

    pub fn made(self, handle: Handle) -> bool {
        handle.renderer == self.0
    }
}

/// Which places of a list are taken, for lists that lend them again: what reads
/// the list on the GPU has room for so many.
#[derive(Debug, Default)]
pub(crate) struct Slots {
    generations: Vec<u32>,
    free: Vec<usize>,
}

impl Slots {
    /// Puts `value` in a free place of `list`, or at its end.
    pub fn insert<T>(&mut self, renderer: RendererId, list: &mut Vec<T>, value: T) -> Handle {
        let index = match self.free.pop() {
            Some(index) => {
                list[index] = value;
                index
            }
            None => {
                list.push(value);
                // Also for what was in the list before.
                self.generations.resize(list.len(), 0);
                list.len() - 1
            }
        };
        Handle {
            generation: self.generations[index],
            ..renderer.handle(index)
        }
    }

    /// The place of `handle`, or `None` if it is of another renderer or was
    /// removed.
    pub fn index(&self, renderer: RendererId, handle: Handle) -> Option<usize> {
        let index = renderer.index(handle)?;
        (self.generations.get(index) == Some(&handle.generation)).then_some(index)
    }

    /// Leaves the place of `handle` to whoever comes next, with `empty` in it
    /// meanwhile. Returns whether it was there.
    pub fn remove<T>(
        &mut self,
        renderer: RendererId,
        list: &mut [T],
        handle: Handle,
        empty: T,
    ) -> bool {
        let Some(index) = self.index(renderer, handle) else {
            return false;
        };
        list[index] = empty;
        // A handle of before could only be mistaken after 4 billion others.
        self.generations[index] = self.generations[index].wrapping_add(1);
        self.free.push(index);
        true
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
