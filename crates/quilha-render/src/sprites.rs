//! Flat images drawn over the finished picture, many at a time.

use std::sync::LazyLock;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4, Vec4Swizzles};
use image::RgbaImage;

use crate::offscreen::extent;
use crate::texture::MipmapGenerator;
use crate::{ColorSpace, Gpu, RenderError, SpriteImageId};

/// How an image is cut into frames and enlarged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SpriteSheet {
    pub columns: u32,
    pub rows: u32,
    /// Keeps hard pixels when enlarged, for pixel art.
    pub pixel: bool,
}

/// One appearance of an image. Its id must come from the renderer that draws
/// the scene; others are left out of the picture. So is what has a number that is
/// not finite.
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
    ///
    /// Neighbors of the same image are drawn together: many images mixed in one
    /// layer and order cost more than one in each layer.
    pub layer: f32,
    pub order: f32,
}

impl SpriteSheet {
    /// Every GPU takes at least this many layers.
    const MAX_FRAMES: u64 = 256;
    const MAX_SIDE: u32 = 8192;

    /// The size of a frame. `max` is the largest side this GPU takes.
    fn frame_size(&self, image: &RgbaImage, max: u32) -> Result<(u32, u32), RenderError> {
        let (width, height) = image.dimensions();
        let &Self { columns, rows, .. } = self;
        let bad = |problem: String| Err(RenderError::BadSheet(problem));
        if width == 0 || height == 0 {
            return bad("the image is empty. Use one with at least 1 pixel".into());
        }
        if columns == 0 || rows == 0 {
            return bad(format!(
                "a grid of {columns} by {rows} has no frames. Use at least 1 column and 1 row"
            ));
        }
        let frames = u64::from(columns) * u64::from(rows);
        if frames > Self::MAX_FRAMES {
            return bad(format!(
                "{columns} by {rows} are {frames} frames, and the most is {}. Split the image",
                Self::MAX_FRAMES
            ));
        }
        for (side, count, parts) in [(width, columns, "columns"), (height, rows, "rows")] {
            if side % count != 0 {
                return bad(format!(
                    "{side} pixels do not divide into {count} equal {parts}. Change the grid or \
                     the size of the image, which is {width}x{height}"
                ));
            }
        }
        let size = (width / columns, height / rows);
        let max = max.min(Self::MAX_SIDE);
        if size.0.max(size.1) > max {
            return bad(format!(
                "each frame has {}x{} pixels, and the most is {max} on each side. Make the image \
                 smaller",
                size.0, size.1
            ));
        }
        Ok(size)
    }
}

/// By color and then alpha: the color of a pixel multiplied by its alpha. The GPU
/// blends light, so the product is of light too, stored in sRGB as the color was.
static MULTIPLIED: LazyLock<Vec<[u8; 256]>> = LazyLock::new(|| {
    let by_alpha = |color: usize| {
        let color = color as f32 / 255.0;
        let light = if color <= 0.04045 {
            color / 12.92
        } else {
            ((color + 0.055) / 1.055).powf(2.4)
        };
        std::array::from_fn(|alpha| {
            let light = light * alpha as f32 / 255.0;
            let color = if light <= 0.003_130_8 {
                light * 12.92
            } else {
                1.055 * light.powf(1.0 / 2.4) - 0.055
            };
            (color * 255.0).round() as u8
        })
    };
    (0..256).map(by_alpha).collect()
});

fn multiplied([r, g, b, alpha]: [u8; 4]) -> [u8; 4] {
    if alpha == 255 {
        return [r, g, b, alpha];
    }
    let [r, g, b] = [r, g, b].map(|color| MULTIPLIED[usize::from(color)][usize::from(alpha)]);
    [r, g, b, alpha]
}

/// An image in the GPU.
pub(crate) struct SpriteImage {
    bind_group: wgpu::BindGroup,
    kind: Kind,
}

/// What a sprite needs to know about its image.
#[derive(Debug, Clone, Copy)]
struct Kind {
    frames: u32,
    is_pixel: bool,
}

impl SpriteImage {
    pub fn new(
        gpu: &Gpu,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        mipmaps: &MipmapGenerator,
        image: &RgbaImage,
        sheet: SpriteSheet,
    ) -> Result<Self, RenderError> {
        let max = gpu.device.limits().max_texture_dimension_2d;
        let size = sheet.frame_size(image, max)?;
        let frames = sheet.columns * sheet.rows;
        gpu.checked(|| {
            let texture = create_texture(gpu, size, frames);
            for frame in 0..frames {
                let corner = (
                    frame % sheet.columns * size.0,
                    frame / sheet.columns * size.1,
                );
                write_frame(gpu, &texture, frame, image, corner);
                mipmaps.generate(gpu, &texture, frame, ColorSpace::Srgb);
            }
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                // With a single layer, it would be another kind.
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
            let resources = [
                wgpu::BindingResource::TextureView(&view),
                wgpu::BindingResource::Sampler(sampler),
            ];
            let entries: Vec<_> = (0..)
                .zip(resources)
                .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                .collect();
            Self {
                bind_group: gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("sprite image"),
                    layout,
                    entries: &entries,
                }),
                kind: Kind {
                    frames,
                    is_pixel: sheet.pixel,
                },
            }
        })
    }
}

fn create_texture(gpu: &Gpu, (width, height): (u32, u32), frames: u32) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sprite image"),
        size: wgpu::Extent3d {
            depth_or_array_layers: frames,
            ..extent(width, height)
        },
        mip_level_count: width.max(height).ilog2() + 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

/// Fills a layer with the part of `image` that starts at `corner`.
fn write_frame(
    gpu: &Gpu,
    texture: &wgpu::Texture,
    frame: u32,
    image: &RgbaImage,
    corner: (u32, u32),
) {
    let (width, height) = (texture.width(), texture.height());
    let columns = corner.0 as usize..(corner.0 + width) as usize;
    let rows = image
        .rows()
        .skip(corner.1 as usize)
        .take(height as usize)
        .map(|row| row.skip(columns.start).take(columns.len()));
    let texels: Vec<u8> = rows.flatten().flat_map(|p| multiplied(p.0)).collect();
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: frame,
            },
            ..texture.as_image_copy()
        },
        &texels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: None,
        },
        extent(width, height),
    );
}

/// Matches the inputs of `sprites.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct Square {
    /// `x`, `y` and `w` of clip space, as the sides.
    center: Vec3,
    right: Vec3,
    up: Vec3,
    color: [f32; 4],
    frame: u32,
    is_pixel: u32,
}

pub(crate) const SQUARE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<Square>() as u64,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x4, 4 => Uint32x2
    ],
};

impl Square {
    /// `None` if nothing of it would appear.
    fn new(sprite: &Sprite, kind: Kind, view_projection: &Mat4) -> Option<Self> {
        let opacity = sprite.opacity.min(1.0);
        let is_finite = sprite.transform.is_finite()
            && sprite.color.is_finite()
            && [sprite.opacity, sprite.layer, sprite.order]
                .into_iter()
                .all(f32::is_finite);
        if !is_finite || opacity <= 0.0 || sprite.frame >= kind.frames {
            return None;
        }
        let place = |column: Vec4| (*view_projection * column).xyw();
        let [center, right, up] = [
            sprite.transform.w_axis,
            sprite.transform.x_axis,
            sprite.transform.y_axis,
        ]
        .map(place);
        if !is_in_view(center, right, up) {
            return None;
        }
        let light = sprite.color.max(Vec3::ZERO) * opacity;
        // Each pixel keeps what is behind it but for its alpha.
        let alpha = if sprite.glow { 0.0 } else { opacity };
        Some(Self {
            center,
            right: if sprite.flip_x { -right } else { right },
            up,
            color: light.extend(alpha).to_array(),
            frame: sprite.frame,
            is_pixel: u32::from(kind.is_pixel),
        })
    }
}

/// Whether any part of a square may appear in the picture. Numbers beyond the
/// limits of `f32` do not.
fn is_in_view(center: Vec3, right: Vec3, up: Vec3) -> bool {
    let corners = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)]
        .map(|(x, y)| center + right * x + up * y);
    let is_beyond = |outside: fn(&Vec3) -> bool| corners.iter().all(outside);
    corners.iter().all(|corner| corner.is_finite())
        && !(is_beyond(|p| p.x < -p.z)
            || is_beyond(|p| p.x > p.z)
            || is_beyond(|p| p.y < -p.z)
            || is_beyond(|p| p.y > p.z)
            // Behind the camera.
            || is_beyond(|p| p.z <= 0.0))
}

/// Squares that are drawn at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Batch {
    image: usize,
    /// One after the last. The first comes after the batch before.
    end: u32,
}

/// What is in view, in the order to draw it. Kept from one frame to the next, for
/// its memory.
#[derive(Default)]
struct List {
    /// As in the scene, with the image of each one.
    found: Vec<(Square, usize)>,
    /// Layer, order and place in `found`.
    keys: Vec<(f32, f32, usize)>,
    squares: Vec<Square>,
    batches: Vec<Batch>,
}

impl List {
    /// Takes no more than `max`, and returns whether that was enough. `find` gives
    /// the place of an image and what it is like.
    fn fill(
        &mut self,
        sprites: &[Sprite],
        view_projection: &Mat4,
        max: usize,
        mut find: impl FnMut(SpriteImageId) -> Option<(usize, Kind)>,
    ) -> bool {
        self.found.clear();
        self.keys.clear();
        self.squares.clear();
        self.batches.clear();
        let mut fits = true;
        for sprite in sprites {
            let Some((image, kind)) = find(sprite.image) else {
                continue;
            };
            let Some(square) = Square::new(sprite, kind, view_projection) else {
                continue;
            };
            if self.found.len() == max {
                fits = false;
                break;
            }
            // Makes -0 the same as 0, which `total_cmp` tells apart.
            let key = (sprite.layer + 0.0, sprite.order + 0.0, self.found.len());
            self.keys.push(key);
            self.found.push((square, image));
        }
        // Keeps the order of the scene among equals.
        self.keys
            .sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        for &(.., place) in &self.keys {
            let (square, image) = self.found[place];
            self.squares.push(square);
            let end = self.squares.len() as u32;
            match self.batches.last_mut() {
                Some(batch) if batch.image == image => batch.end = end,
                _ => self.batches.push(Batch { image, end }),
            }
        }
        fits
    }
}

/// The images, and what the current frame draws of them.
pub(crate) struct SpritePainter {
    /// A removed one leaves its place empty, so that no id ever means another.
    images: Vec<Option<SpriteImage>>,
    sampler: wgpu::Sampler,
    list: List,
    /// Made when there is something to draw.
    buffer: Option<wgpu::Buffer>,
    max: usize,
    excess_reported: bool,
}

/// Far more than any GPU draws in a frame, and little memory.
const MAX_SPRITES: usize = 1 << 20;

impl SpritePainter {
    pub fn new(device: &wgpu::Device) -> Self {
        let fitting = device.limits().max_buffer_size / size_of::<Square>() as u64;
        Self {
            images: Vec::new(),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("sprites"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            list: List::default(),
            buffer: None,
            max: fitting.min(MAX_SPRITES as u64) as usize,
            excess_reported: false,
        }
    }

    /// Returns the place of the image.
    pub fn add(
        &mut self,
        gpu: &Gpu,
        layout: &wgpu::BindGroupLayout,
        mipmaps: &MipmapGenerator,
        image: &RgbaImage,
        sheet: SpriteSheet,
    ) -> Result<usize, RenderError> {
        let image = SpriteImage::new(gpu, layout, &self.sampler, mipmaps, image, sheet)?;
        self.images.push(Some(image));
        Ok(self.images.len() - 1)
    }

    pub fn remove(&mut self, index: usize) {
        if let Some(image) = self.images.get_mut(index) {
            *image = None;
        }
    }

    /// Gets ready to draw these. `index` gives the place of an image of this
    /// renderer.
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        sprites: &[Sprite],
        view_projection: &Mat4,
        mut index: impl FnMut(SpriteImageId) -> Option<usize>,
    ) {
        let images = &self.images;
        let find = |id| {
            let index = index(id)?;
            Some((index, images.get(index)?.as_ref()?.kind))
        };
        let fits = self.list.fill(sprites, view_projection, self.max, find);
        if !fits && !self.excess_reported {
            self.excess_reported = true;
            tracing::error!(
                "more than {} sprites are in view; the last ones of the scene are not drawn. Join \
                 the images that always appear together",
                self.max
            );
        }
        let squares = self.list.squares.as_slice();
        if squares.is_empty() {
            return;
        }
        let has_room = |buffer: &wgpu::Buffer| buffer.size() >= size_of_val(squares) as u64;
        if !self.buffer.as_ref().is_some_and(has_room) {
            let capacity = squares.len().next_power_of_two().min(self.max);
            self.buffer = Some(gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sprites"),
                size: (capacity * size_of::<Square>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.buffer {
            gpu.queue
                .write_buffer(buffer, 0, bytemuck::cast_slice(squares));
        }
    }

    /// Whether the current frame has no sprites.
    pub fn is_empty(&self) -> bool {
        self.list.batches.is_empty()
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, pipeline: &wgpu::RenderPipeline) {
        let Some(buffer) = self.buffer.as_ref().filter(|_| !self.is_empty()) else {
            return;
        };
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, buffer.slice(..));
        let mut start = 0;
        for &Batch { image, end } in &self.list.batches {
            // Removed since the list was made.
            if let Some(image) = &self.images[image] {
                pass.set_bind_group(0, &image.bind_group, &[]);
                pass.draw(0..4, start..end);
            }
            start = end;
        }
    }

    /// Makes the buffer again in the next frame. The images stay.
    pub fn forget(&mut self) {
        self.buffer = None;
        self.list.batches.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handle::RendererId;
    use crate::{Camera, Projection};

    const KIND: Kind = Kind {
        frames: 4,
        is_pixel: false,
    };

    fn sprite(image: SpriteImageId, x: f32) -> Sprite {
        Sprite {
            image,
            transform: Mat4::from_translation(Vec3::X * x),
            frame: 0,
            flip_x: false,
            color: Vec3::ONE,
            opacity: 1.0,
            glow: false,
            layer: 0.0,
            order: 0.0,
        }
    }

    /// 20 m from side to side.
    fn view_projection() -> Mat4 {
        let projection = Projection::Orthographic {
            height: 20.0,
            far: 10.0,
        };
        let camera = Camera {
            position: Vec3::Z * 5.0,
            projection,
            ..Default::default()
        };
        camera.view_projection(1.0)
    }

    /// The meters from the center of each square, the batches, and whether all fit.
    fn list(sprites: &[Sprite], max: usize, owner: RendererId) -> (Vec<f32>, Vec<Batch>, bool) {
        let mut list = List::default();
        let find = |id: SpriteImageId| Some((owner.index(id.0)?, KIND));
        let fits = list.fill(sprites, &view_projection(), max, find);
        let places = list.squares.iter().map(|square| square.center.x * 10.0);
        (places.map(f32::round).collect(), list.batches, fits)
    }

    #[test]
    fn layers_orders_and_places_decide_what_is_in_front() {
        let owner = RendererId::new();
        let [a, b, c] = [0, 1, 2].map(|index| SpriteImageId(owner.handle(index)));
        let at = |image, x, layer, order| Sprite {
            layer,
            order,
            ..sprite(image, x)
        };
        let sprites = [
            at(a, 1.0, 2.0, 0.0),
            at(b, 2.0, 1.0, 5.0),
            at(c, 3.0, 1.0, -5.0),
            // The same as the first one and as each other, though not in bits.
            at(a, 4.0, 0.0, 0.0),
            at(a, 5.0, -0.0, -0.0),
            at(a, 6.0, 0.0, 0.0),
            at(b, 7.0, 1.0, 5.0),
            at(a, 8.0, 2.0, 0.0),
            at(c, 9.0, -1.0, 9.0),
        ];
        let (places, batches, fits) = list(&sprites, 100, owner);
        assert_eq!(places, [9.0, 4.0, 5.0, 6.0, 3.0, 2.0, 7.0, 1.0, 8.0]);
        let batch = |(image, end)| Batch { image, end };
        let expected = [(2, 1), (0, 4), (2, 5), (1, 7), (0, 9)].map(batch);
        assert_eq!(batches, expected);
        assert!(fits);
    }

    #[test]
    fn what_would_not_appear_is_left_out() {
        let owner = RendererId::new();
        let image = SpriteImageId(owner.handle(0));
        let good = sprite(image, 0.0);
        let shown = |sprite: Sprite| list(&[sprite], 100, owner).0.len() == 1;
        assert!(shown(good));
        assert!(shown(sprite(image, 10.4)) && !shown(sprite(image, 10.6)));
        assert!(shown(sprite(image, -10.4)) && !shown(sprite(image, -10.6)));
        // Larger than the picture, with all corners out of it.
        let transform = Mat4::from_scale(Vec3::splat(1000.0));
        assert!(shown(Sprite { transform, ..good }));

        let foreign = SpriteImageId(RendererId::new().handle(0));
        assert!(!shown(sprite(foreign, 0.0)));
        assert!(shown(Sprite { frame: 3, ..good }) && !shown(Sprite { frame: 4, ..good }));
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let color = Vec3::new(1.0, bad, 1.0);
            for sprite in [
                Sprite { color, ..good },
                Sprite {
                    opacity: bad,
                    ..good
                },
                Sprite { layer: bad, ..good },
                Sprite { order: bad, ..good },
                sprite(image, bad),
            ] {
                assert!(!shown(sprite), "{sprite:?}");
            }
        }
        for opacity in [0.0, -1.0] {
            assert!(!shown(Sprite { opacity, ..good }));
        }
        // Each finite, but not their sum.
        let [center, right, up] = [Vec3::splat(f32::MAX); 3];
        assert!(!is_in_view(center, right, up));
    }

    #[test]
    fn a_list_beyond_the_limit_is_cut() {
        let owner = RendererId::new();
        let image = SpriteImageId(owner.handle(0));
        // The second one is out of view and takes no room.
        let sprites = [1.0, 50.0, 2.0, 3.0, 4.0].map(|x| sprite(image, x));
        let (places, batches, fits) = list(&sprites, 3, owner);
        assert_eq!(places, [1.0, 2.0, 3.0]);
        assert_eq!(batches, [Batch { image: 0, end: 3 }]);
        assert!(!fits);
        assert!(list(&sprites[..4], 3, owner).2);
    }

    #[test]
    fn colors_are_multiplied_as_light() {
        assert_eq!(multiplied([1, 100, 254, 255]), [1, 100, 254, 255]);
        assert_eq!(multiplied([1, 100, 254, 0]), [0; 4]);
        // Half of the light of white is 188 in sRGB.
        assert_eq!(multiplied([255, 0, 255, 128]), [188, 0, 188, 128]);
    }
}
