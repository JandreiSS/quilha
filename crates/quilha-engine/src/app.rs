use quilha_render::View;

use crate::Input;

/// A game or demo, independent of how it is driven.
pub trait App {
    /// Window title; the frame rate is appended to it.
    fn title(&self) -> &str;

    /// Advances the simulation by `dt` seconds.
    fn update(&mut self, input: &Input, dt: f32);

    /// What to draw after the latest update.
    fn view(&self) -> View<'_>;
}
