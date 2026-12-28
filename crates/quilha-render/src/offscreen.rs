use image::RgbaImage;

use crate::{FrameTimings, Gpu, RenderError, Renderer, View};

/// How [`OffscreenTarget::FORMAT`] is stored: the same bytes, without the
/// conversion between sRGB and linear.
const STORED_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A texture that takes the place of the window and can be read as an image.
pub struct OffscreenTarget {
    texture: wgpu::Texture,
}

impl OffscreenTarget {
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

    pub fn new(gpu: &Gpu, width: u32, height: u32) -> Result<Self, RenderError> {
        Self::create(gpu, (width, height), wgpu::TextureUsages::empty(), &[])
    }

    /// One that another picture can show, through [`OffscreenTarget::stored_view`].
    pub fn sampled(gpu: &Gpu, width: u32, height: u32) -> Result<Self, RenderError> {
        let downlevel = gpu.adapter.get_downlevel_capabilities().flags;
        if !downlevel.contains(wgpu::DownlevelFlags::VIEW_FORMATS) {
            let info = gpu.info();
            let gpu = format!("{} ({})", info.name, info.backend);
            return Err(RenderError::ViewFormatsUnsupported(gpu));
        }
        Self::create(
            gpu,
            (width, height),
            wgpu::TextureUsages::TEXTURE_BINDING,
            &[STORED_FORMAT],
        )
    }

    fn create(
        gpu: &Gpu,
        (width, height): (u32, u32),
        extra_usage: wgpu::TextureUsages,
        view_formats: &[wgpu::TextureFormat],
    ) -> Result<Self, RenderError> {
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | extra_usage,
            view_formats,
        };
        let texture = gpu.checked(|| gpu.device.create_texture(&descriptor))?;
        Ok(Self { texture })
    }

    /// Its pixels as stored, without converting sRGB to linear: what egui expects
    /// of a texture. It shows whatever is drawn to the target later, too.
    ///
    /// Only targets made with [`OffscreenTarget::sampled`] have it. wgpu refuses
    /// the view of any other.
    pub fn stored_view(&self) -> wgpu::TextureView {
        self.texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("offscreen as stored"),
            format: Some(STORED_FORMAT),
            ..Default::default()
        })
    }

    /// Runs `record` with the target, in [`OffscreenTarget::FORMAT`], and its
    /// size in pixels. Neither waits for the GPU nor reads the image.
    ///
    /// On an error, a [`Renderer`] used by `record` needs
    /// [`Renderer::discard_frame`].
    pub fn draw_with<T>(
        &self,
        gpu: &Gpu,
        record: impl FnOnce(&wgpu::TextureView, (u32, u32)) -> Result<T, RenderError>,
    ) -> Result<T, RenderError> {
        let size = (self.texture.width(), self.texture.height());
        gpu.checked(|| record(&self.texture.create_view(&Default::default()), size))?
    }

    /// Waits for the GPU and returns what was drawn last, as an sRGB image.
    pub fn read_image(&self, gpu: &Gpu) -> Result<RgbaImage, RenderError> {
        let buffer = gpu.checked(|| self.copy_to_buffer(gpu))?;
        self.read(gpu, &buffer)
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
        self.draw_with(gpu, |target, size| {
            renderer.render_still(gpu, target, size, view)
        })
        .inspect_err(|_| renderer.discard_frame())?;
        self.read_image(gpu)
    }

    /// Like [`OffscreenTarget::capture`], but follows the light as far as it goes,
    /// with the average of `samples` pictures and nothing smoothed. Slow: it is
    /// what the faster ways are measured against.
    ///
    /// Fails with [`RenderError::NoRayTracing`] on a GPU that cannot trace rays.
    pub fn capture_reference(
        &self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        view: View<'_>,
        samples: u32,
    ) -> Result<RgbaImage, RenderError> {
        self.draw_with(gpu, |target, size| {
            renderer.render_reference(gpu, target, size, view, samples)
        })
        .inspect_err(|_| renderer.discard_frame())?;
        self.read_image(gpu)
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
        self.draw_with(gpu, |target, size| renderer.render(gpu, target, size, view))
            .inspect_err(|_| renderer.discard_frame())?;
        self.read_image(gpu)
    }

    /// Draws the next frame of a window without reading the image, waits for the GPU and returns
    /// how long each part took.
    pub fn profile(
        &self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        view: View<'_>,
    ) -> Result<FrameTimings, RenderError> {
        let cpu = self
            .draw_with(gpu, |target, size| {
                renderer.render_measured(gpu, target, size, view)
            })
            .inspect_err(|_| renderer.discard_frame())?;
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
