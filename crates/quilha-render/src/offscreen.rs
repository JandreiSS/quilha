use image::RgbaImage;

use crate::{FrameTimings, Gpu, RenderError, Renderer, View};

/// A texture that takes the place of the window and can be read as an image.
pub struct OffscreenTarget {
    texture: wgpu::Texture,
}

impl OffscreenTarget {
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

    pub fn new(gpu: &Gpu, width: u32, height: u32) -> Result<Self, RenderError> {
        let max = gpu.device.limits().max_texture_dimension_2d;
        if !(1..=max).contains(&width) || !(1..=max).contains(&height) {
            return Err(RenderError::InvalidSize { width, height, max });
        }
        let descriptor = wgpu::TextureDescriptor {
            label: Some("offscreen"),
            size: extent(width, height),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        };
        let texture = gpu.checked(|| gpu.device.create_texture(&descriptor))?;
        Ok(Self { texture })
    }

    /// Draws `view` as a picture of its own, with smooth edges, and returns it as
    /// an sRGB image. The same view always gives the same image, whatever was
    /// drawn before it.
    ///
    /// Meanwhile the scene stands still. To see how it looks in motion, as in a
    /// window, use [`OffscreenTarget::frame`].
    pub fn capture(
        &self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        view: View<'_>,
    ) -> Result<RgbaImage, RenderError> {
        self.draw(gpu, renderer, |renderer, target, size| {
            renderer.render_still(gpu, target, size, view)
        })
    }

    /// Draws the next frame of a window and returns it as an sRGB image.
    ///
    /// It goes on from the last one drawn by `renderer`, so call it once for
    /// each step of a movement. The first frame, or the one after a
    /// [`capture`](OffscreenTarget::capture), has nothing to go on from: its
    /// edges are not smooth yet.
    pub fn frame(
        &self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        view: View<'_>,
    ) -> Result<RgbaImage, RenderError> {
        self.draw(gpu, renderer, |renderer, target, size| {
            renderer.render(gpu, target, size, view)
        })
    }

    fn draw(
        &self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        render: impl FnOnce(&mut Renderer, &wgpu::TextureView, (u32, u32)) -> Result<(), RenderError>,
    ) -> Result<RgbaImage, RenderError> {
        let size = (self.texture.width(), self.texture.height());
        let drawn = gpu.checked(|| {
            let target = self.texture.create_view(&Default::default());
            render(renderer, &target, size)?;
            Ok::<_, RenderError>(self.copy_to_buffer(gpu))
        });
        let buffer = drawn.inspect_err(|_| renderer.discard_frame())??;
        self.read(gpu, &buffer)
    }

    /// Draws the next frame of a window without reading the image, waits for the GPU and returns
    /// how long each part took.
    pub fn profile(
        &self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        view: View<'_>,
    ) -> Result<FrameTimings, RenderError> {
        let size = (self.texture.width(), self.texture.height());
        let drawn = gpu.checked(|| {
            let target = self.texture.create_view(&Default::default());
            renderer.render_measured(gpu, &target, size, view)
        });
        let cpu = drawn.inspect_err(|_| renderer.discard_frame())??;
        renderer.timings(gpu, cpu)
    }

    /// GPU copies need rows aligned to 256 bytes.
    fn padded_row(&self) -> u32 {
        (self.texture.width() * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
    }

    fn copy_to_buffer(&self, gpu: &Gpu) -> wgpu::Buffer {
        let (width, height) = (self.texture.width(), self.texture.height());
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(self.padded_row()) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.padded_row()),
                    rows_per_image: None,
                },
            },
            extent(width, height),
        );
        gpu.queue.submit([encoder.finish()]);
        buffer
    }

    fn read(&self, gpu: &Gpu, buffer: &wgpu::Buffer) -> Result<RgbaImage, RenderError> {
        let (width, height) = (self.texture.width(), self.texture.height());
        let pixels: Vec<u8> = gpu.read_buffer(buffer, |bytes| {
            bytes
                .chunks_exact(self.padded_row() as usize)
                .flat_map(|row| &row[..width as usize * 4])
                .copied()
                .collect()
        })?;
        RgbaImage::from_raw(width, height, pixels)
            .ok_or_else(|| RenderError::Readback("unexpected image size".into()))
    }
}

pub(crate) fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}
