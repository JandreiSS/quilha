//! Text and boxes drawn over the finished picture.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ab_glyph::{Font, FontRef, GlyphId, point};
use bytemuck::{Pod, Zeroable};
use glam::{IVec2, Vec2, Vec3, Vec4};

use crate::Gpu;
use crate::offscreen::extent;

/// Drawn over the finished picture, in order: what comes later covers the rest.
///
/// Everything is measured in points, so that it takes the same part of a
/// picture of any size. See [`point_size`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Overlay {
    pub items: Vec<OverlayItem>,
}

/// Colors are linear RGB, from 0 to 1, and an alpha that covers what is behind.
#[derive(Debug, Clone, PartialEq)]
pub enum OverlayItem {
    /// `radius` rounds the corners; half of the size makes a dot.
    Box {
        place: Place,
        size: Vec2,
        radius: f32,
        color: Vec4,
    },
    /// One line. Light text has a dark outline, to be read over anything.
    Text {
        place: Place,
        /// Height of the line, from the top of the tallest letters to the bottom
        /// of the ones that hang.
        size: f32,
        color: Vec4,
        text: String,
    },
}

/// Where the center of an item is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    /// Part of the picture, from (0, 0) at the top left to (1, 1).
    pub anchor: Vec2,
    /// Points from there, with `+y` down.
    pub offset: Vec2,
}

/// Pixels in a point: 1/720 of the height of the picture, or less if it is
/// narrower than 4:3.
pub fn point_size((width, height): (u32, u32)) -> f32 {
    (height as f32 / 720.0).min(width as f32 / 960.0)
}

/// Points from one end to the other of a line of text of this size.
pub fn text_width(text: &str, size: f32) -> f32 {
    Line::new(text).width * size
}

/// `None` never happens: the font comes with the program and a test reads it.
static FONT: LazyLock<Option<FontRef<'static>>> =
    LazyLock::new(|| FontRef::try_from_slice(epaint_default_fonts::UBUNTU_LIGHT).ok());

/// The glyphs of a text, in units of its size.
#[derive(Default)]
struct Line {
    /// With the distance from the start of the line.
    glyphs: Vec<(GlyphId, f32)>,
    width: f32,
}

impl Line {
    fn new(text: &str) -> Self {
        let mut line = Self::default();
        let Some(font) = &*FONT else { return line };
        let unit = 1.0 / font.height_unscaled();
        let mut last = None;
        for character in text.chars() {
            let glyph = glyph_id(font, character);
            if let Some(last) = last.replace(glyph) {
                line.width += font.kern_unscaled(last, glyph) * unit;
            }
            line.glyphs.push((glyph, line.width));
            line.width += font.h_advance_unscaled(glyph) * unit;
        }
        line
    }
}

/// The one of `?` for what the font does not have.
fn glyph_id(font: &impl Font, character: char) -> GlyphId {
    match font.glyph_id(character) {
        GlyphId(0) => font.glyph_id('?'),
        glyph => glyph,
    }
}

/// Matches the inputs of `overlay.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Shape {
    /// Top left, in pixels.
    corner: Vec2,
    size: Vec2,
    color: Vec4,
    /// Top left in the atlas. Unused by boxes.
    texel: Vec2,
    /// Unused by glyphs.
    radius: f32,
    kind: f32,
}

const BOX: f32 = 0.0;
const GLYPH: f32 = 1.0;
const OUTLINE: f32 = 2.0;

pub(crate) const SHAPE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<Shape>() as u64,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
};

/// How much of what is behind the outline of white text hides.
const OUTLINE_ALPHA: f32 = 0.9;

/// What the overlay needs in the GPU. Made when there is something to draw.
#[derive(Default)]
pub(crate) struct OverlayPainter {
    made: Option<(Atlas, wgpu::Buffer)>,
    /// How many to draw in the current frame.
    count: u32,
    excess_reported: bool,
}

impl OverlayPainter {
    /// Gets ready to draw this in a picture of this size.
    pub fn prepare(&mut self, gpu: &Gpu, overlay: &Overlay, picture: (u32, u32)) {
        self.count = 0;
        if overlay.items.is_empty() {
            return;
        }
        let (atlas, buffer) = self
            .made
            .get_or_insert_with(|| (Atlas::new(gpu), create_buffer(gpu, 64)));
        atlas.used.clear();
        let (mut shapes, mut fits) = list_shapes(gpu, atlas, overlay, picture);
        if !fits && atlas.used != atlas.too_much {
            // Glyphs that are no longer in use may leave enough room.
            atlas.clear();
            (shapes, fits) = list_shapes(gpu, atlas, overlay, picture);
            if !fits {
                atlas.too_much.clone_from(&atlas.used);
            }
        }
        let max = gpu.device.limits().max_buffer_size / size_of::<Shape>() as u64;
        let max = max.min(u64::from(u32::MAX)) as usize;
        fits &= shapes.len() <= max;
        shapes.truncate(max);
        if !fits && !self.excess_reported {
            self.excess_reported = true;
            tracing::error!(
                "part of the text of the interface does not fit in the memory for letters and \
                 is not drawn. Use smaller text or fewer sizes at a time"
            );
        }
        if size_of_val(shapes.as_slice()) as u64 > buffer.size() {
            *buffer = create_buffer(gpu, shapes.len().next_power_of_two().min(max));
        }
        gpu.queue
            .write_buffer(buffer, 0, bytemuck::cast_slice(&shapes));
        self.count = shapes.len() as u32;
    }

    /// The letters, the shapes and how many there are, if any.
    pub fn prepared(&self) -> Option<(&wgpu::TextureView, &wgpu::Buffer, u32)> {
        let (atlas, buffer) = self.made.as_ref()?;
        (self.count > 0).then_some((&atlas.view, buffer, self.count))
    }

    /// Makes everything again in the next frame.
    pub fn forget(&mut self) {
        self.made = None;
        self.count = 0;
    }
}

fn create_buffer(gpu: &Gpu, capacity: usize) -> wgpu::Buffer {
    gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("overlay"),
        size: (capacity * size_of::<Shape>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Also tells whether all of the glyphs fit in the atlas; the ones that do not
/// are left out. So is what has no size or a number that is not finite.
fn list_shapes(
    gpu: &Gpu,
    atlas: &mut Atlas,
    overlay: &Overlay,
    picture: (u32, u32),
) -> (Vec<Shape>, bool) {
    let point = point_size(picture);
    let pixels = |place: &Place| {
        place.anchor * Vec2::new(picture.0 as f32, picture.1 as f32) + place.offset * point
    };
    let mut shapes = Vec::new();
    let mut fits = true;
    for item in &overlay.items {
        match item {
            OverlayItem::Box {
                place,
                size,
                radius,
                color,
            } => {
                let (center, size) = (pixels(place), *size * point);
                if center.is_finite() && size.is_finite() && size.min_element() > 0.0 {
                    shapes.push(Shape {
                        corner: center - size * 0.5,
                        size,
                        color: *color,
                        texel: Vec2::ZERO,
                        radius: (radius * point).max(0.0).min(size.min_element() * 0.5),
                        kind: BOX,
                    });
                }
            }
            OverlayItem::Text {
                place,
                size,
                color,
                text,
            } => {
                let (center, size) = (pixels(place), size * point);
                if center.is_finite() && size.is_finite() && size > 0.0 {
                    let glyphs = place_glyphs(center, size, text);
                    fits &= push_text(gpu, atlas, &mut shapes, &glyphs, size, *color);
                }
            }
        }
    }
    (shapes, fits)
}

/// The origin of each glyph, in whole pixels to keep it sharp.
fn place_glyphs(center: Vec2, size: f32, text: &str) -> Vec<(GlyphId, IVec2)> {
    let Some(font) = &*FONT else {
        return Vec::new();
    };
    let line = Line::new(text);
    let middle = (font.ascent_unscaled() + font.descent_unscaled()) / font.height_unscaled() * 0.5;
    let start = center + Vec2::new(-line.width * 0.5, middle) * size;
    let place = |&(glyph, x): &(_, f32)| (glyph, (start + Vec2::X * x * size).round().as_ivec2());
    line.glyphs.iter().map(place).collect()
}

/// Returns whether all of it fits in the atlas.
fn push_text(
    gpu: &Gpu,
    atlas: &mut Atlas,
    shapes: &mut Vec<Shape>,
    glyphs: &[(GlyphId, IVec2)],
    size: f32,
    color: Vec4,
) -> bool {
    let height = size.round().max(1.0) as u32;
    let mut fits = true;
    let first = shapes.len();
    for &(glyph, origin) in glyphs {
        match atlas.glyph(gpu, glyph, height) {
            Found::Glyph(found) => shapes.push(Shape {
                corner: (origin + found.offset).as_vec2(),
                size: found.size,
                color,
                texel: found.texel,
                radius: 0.0,
                kind: GLYPH,
            }),
            Found::Empty => {}
            Found::NoRoom => fits = false,
        }
    }
    // Dark text is lost in the dark, where an outline as dark would not help.
    let luminance = color.truncate().dot(Vec3::new(0.2126, 0.7152, 0.0722));
    let alpha = color.w * (luminance * 2.0).clamp(0.0, 1.0) * OUTLINE_ALPHA;
    if alpha > 0.0 {
        // All behind the letters, or each would darken the one before it.
        let outlines: Vec<_> = shapes[first..]
            .iter()
            .map(|shape| Shape {
                color: Vec3::ZERO.extend(alpha),
                kind: OUTLINE,
                ..*shape
            })
            .collect();
        shapes.splice(first..first, outlines);
    }
    fits
}

/// Pictures of glyphs, each at the exact size it is drawn. Red has the glyph and
/// green has it with its outline.
struct Atlas {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// By glyph and height of the line in pixels.
    glyphs: HashMap<(GlyphId, u32), Found>,
    /// They are laid out in rows. Where the next one goes, if there is room.
    next: (u32, u32),
    row_height: u32,
    /// What the current frame asks for.
    used: HashSet<(GlyphId, u32)>,
    /// What did not fit even alone. Drawing all of it again in every frame would
    /// be slow and not change that.
    too_much: HashSet<(GlyphId, u32)>,
}

#[derive(Debug, Clone, Copy)]
enum Found {
    Glyph(AtlasGlyph),
    /// A space, for example.
    Empty,
    NoRoom,
}

#[derive(Debug, Clone, Copy)]
struct AtlasGlyph {
    /// Top left in the atlas.
    texel: Vec2,
    /// From the origin of the glyph to its top left.
    offset: IVec2,
    size: Vec2,
}

impl Atlas {
    const SIDE: u32 = 1024;

    fn new(gpu: &Gpu) -> Self {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("letters"),
            size: extent(Self::SIDE, Self::SIDE),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self {
            view: texture.create_view(&Default::default()),
            texture,
            glyphs: HashMap::new(),
            next: (0, 0),
            row_height: 0,
            used: HashSet::new(),
            too_much: HashSet::new(),
        }
    }

    fn clear(&mut self) {
        self.glyphs.clear();
        self.too_much.clear();
        self.next = (0, 0);
        self.row_height = 0;
    }

    fn glyph(&mut self, gpu: &Gpu, glyph: GlyphId, height: u32) -> Found {
        self.used.insert((glyph, height));
        if let Some(found) = self.glyphs.get(&(glyph, height)) {
            return *found;
        }
        let found = self.add(gpu, glyph, height);
        // Until the atlas is cleared, it would not fit again.
        self.glyphs.insert((glyph, height), found);
        found
    }

    fn add(&mut self, gpu: &Gpu, glyph: GlyphId, height: u32) -> Found {
        let glyph = glyph.with_scale_and_position(height as f32, point(0.0, 0.0));
        let Some(outlined) = FONT.as_ref().and_then(|font| font.outline_glyph(glyph)) else {
            return Found::Empty;
        };
        let bounds = outlined.px_bounds();
        // Thicker around large letters.
        let margin = (height / 10).clamp(2, 5);
        let sides = [bounds.width(), bounds.height()].map(|side| side + 2.0 * margin as f32);
        // Before drawing, which would need as much memory as they ask for.
        if sides.iter().any(|&side| side > Self::SIDE as f32) {
            return Found::NoRoom;
        }
        let [width, height] = sides.map(|side| side as u32);
        let Some((x, y)) = self.reserve(width, height) else {
            return Found::NoRoom;
        };
        let brush = outline_brush(margin);
        let mut texels = vec![[0_u8; 2]; (width * height) as usize];
        outlined.draw(|x, y, cover| {
            let cover = cover.clamp(0.0, 1.0) * 255.0;
            if cover == 0.0 {
                return;
            }
            texels[((y + margin) * width + x + margin) as usize][0] = cover.round() as u8;
            // Thin strokes cover little of each pixel, but need a whole outline.
            let solid = (cover * 3.0).min(255.0);
            for &(side_x, side_y, near) in &brush {
                let texel = &mut texels[((y + side_y) * width + x + side_x) as usize][1];
                *texel = (*texel).max((solid * near) as u8);
            }
        });
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z: 0 },
                ..self.texture.as_image_copy()
            },
            bytemuck::cast_slice(&texels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 2),
                rows_per_image: None,
            },
            extent(width, height),
        );
        Found::Glyph(AtlasGlyph {
            texel: Vec2::new(x as f32, y as f32),
            offset: Vec2::new(bounds.min.x, bounds.min.y).as_ivec2() - margin as i32,
            size: Vec2::new(width as f32, height as f32),
        })
    }

    fn reserve(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        let (mut x, mut y) = self.next;
        let mut row_height = self.row_height;
        if x + width > Self::SIDE {
            (x, y) = (0, y + row_height);
            row_height = 0;
        }
        if y + height > Self::SIDE {
            return None;
        }
        self.next = (x + width, y);
        self.row_height = row_height.max(height);
        Some((x, y))
    }
}

/// What each pixel of a glyph adds to its outline: how far to the right and down
/// from the corner of a square around it, and how much of the outline.
fn outline_brush(margin: u32) -> Vec<(u32, u32, f32)> {
    let side = 0..=2 * margin;
    side.clone()
        .flat_map(|y| side.clone().map(move |x| (x, y)))
        .filter_map(|(x, y)| {
            let far = (Vec2::new(x as f32, y as f32) - margin as f32).length();
            // Fades over its outer half, evenly to the eye.
            let near = ((margin as f32 + 0.5 - far) * 2.0 / margin as f32).clamp(0.0, 1.0);
            (near > 0.0).then(|| (x, y, 1.0 - (1.0 - near).powf(2.2)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_follows_the_height_or_a_narrow_width() {
        assert_eq!(point_size((1280, 720)), 1.0);
        assert_eq!(point_size((2560, 1440)), 2.0);
        // Wider than 4:3, the height decides; narrower, the width.
        assert_eq!(point_size((3440, 1440)), 2.0);
        assert_eq!(point_size((480, 720)), 0.5);
    }

    #[test]
    fn the_font_has_portuguese() {
        let font = FONT.as_ref().unwrap();
        let unknown = font.glyph_id('?');
        assert_ne!(unknown, GlyphId(0));
        for character in "ação, avó, você, pé ÀÁÂÃÇÉÊÍÓÔÕÚÜ àáâãçéêíóôõúü ºª–—“”…".chars()
        {
            assert_ne!(glyph_id(font, character), unknown, "{character}");
        }
        assert_eq!(glyph_id(font, '漢'), unknown);
    }

    #[test]
    fn letters_that_do_not_fit_are_not_drawn_again_in_every_frame() {
        let gpu = match Gpu::headless() {
            Ok(gpu) => gpu,
            Err(crate::RenderError::NoAdapter { .. })
                if std::env::var("QUILHA_REQUIRE_GPU").is_err() =>
            {
                eprintln!("SKIPPED: no GPU available");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let lines = |text: &str| Overlay {
            items: (60..90)
                .step_by(3)
                .map(|size| OverlayItem::Text {
                    place: Place::default(),
                    size: size as f32,
                    color: Vec4::ONE,
                    text: text.to_owned(),
                })
                .collect(),
        };
        let letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        let mut painter = OverlayPainter::default();
        let size = (960, 720);
        painter.prepare(&gpu, &lines(letters), size);
        let count = painter.count;
        assert!(painter.excess_reported && count > 0);
        // Gone as soon as the atlas starts again.
        let mark = (GlyphId(u16::MAX), 1);
        let glyphs = |painter: &mut OverlayPainter| {
            let (atlas, _) = painter.made.as_mut().unwrap();
            std::mem::take(&mut atlas.glyphs)
        };
        let mut known = glyphs(&mut painter);
        known.insert(mark, Found::Empty);
        painter.made.as_mut().unwrap().0.glyphs = known;
        painter.prepare(&gpu, &lines(letters), size);
        assert!(glyphs_contain(&painter, mark));
        assert_eq!(painter.count, count);
        // Fewer letters may fit.
        painter.prepare(&gpu, &lines("AB"), size);
        assert!(!glyphs_contain(&painter, mark));
        assert!(painter.made.as_ref().unwrap().0.too_much.is_empty());
    }

    fn glyphs_contain(painter: &OverlayPainter, key: (GlyphId, u32)) -> bool {
        let (atlas, _) = painter.made.as_ref().unwrap();
        atlas.glyphs.contains_key(&key)
    }

    #[test]
    fn width_grows_with_the_text_and_its_size() {
        assert_eq!(text_width("", 20.0), 0.0);
        let one = text_width("ação", 20.0);
        assert!((20.0..60.0).contains(&one), "{one}");
        assert!((text_width("ação", 40.0) - 2.0 * one).abs() < 1e-3);
        assert!(text_width("ação ", 20.0) > one);
    }
}
