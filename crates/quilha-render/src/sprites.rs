//! Flat images drawn over the finished picture, many at a time.

use glam::{Mat4, Vec3};
use image::RgbaImage;

use crate::{Gpu, RenderError, Renderer, SpriteImageId};

/// How an image is cut into frames and enlarged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SpriteSheet {
    pub columns: u32,
    pub rows: u32,
    /// Keeps hard pixels when enlarged, for pixel art.
    pub pixel: bool,
}

/// One appearance of an image. Its id must come from the renderer that draws
/// the scene; others are left out of the picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sprite {
    pub image: SpriteImageId,
    /// Places in the world a square of side 1, centered in the XY plane.
    pub transform: Mat4,
    /// From the top left, row by row. One that does not exist is not drawn.
    pub frame: u32,
    pub flip_x: bool,
    /// Linear RGB that multiplies the image.
    pub color: Vec3,
    pub opacity: f32,
    /// Adds its light to what is behind, instead of covering it.
    pub glow: bool,
    /// Larger is in front. Then `order` decides, and then the place in the list.
    pub layer: f32,
    pub order: f32,
}

impl Renderer {
    /// Cuts an image into frames and sends it to the GPU, with mipmaps.
    pub fn add_sprite_image(
        &mut self,
        _gpu: &Gpu,
        _image: &RgbaImage,
        _sheet: SpriteSheet,
    ) -> Result<SpriteImageId, RenderError> {
        Err(RenderError::BadSheet("not made yet".to_owned()))
    }
}
