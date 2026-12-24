use quilha_render::{Gpu, Renderer, View};

use crate::{EngineError, Input};

/// A game or demo, independent of how it is driven.
pub trait App {
    /// Window title; the frame rate is appended to it.
    fn title(&self) -> &str;

    /// Sends meshes, textures and materials to the GPU. Called once, before the
    /// first update, by [`run`](crate::run) and [`capture`](crate::capture).
    fn load(&mut self, _gpu: &Gpu, _renderer: &mut Renderer) -> Result<(), EngineError> {
        Ok(())
    }

    /// Advances the simulation by `dt` seconds.
    fn update(&mut self, input: &Input, dt: f32);

    /// What to draw after the latest update.
    fn view(&self) -> View<'_>;
}
