use crate::{Gpu, RenderError, Renderer, View};

type CreateSurface =
    Box<dyn Fn(&wgpu::Instance) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError>>;

/// The part of a window the GPU draws to.
pub struct WindowSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// sRGB view of the surface, so shaders always output linear color.
    view_format: wgpu::TextureFormat,
    recreate: CreateSurface,
    max_side: u32,
    is_minimized: bool,
}

impl WindowSurface {
    pub(crate) fn new<W>(
        gpu: &Gpu,
        surface: wgpu::Surface<'static>,
        window: W,
        (width, height): (u32, u32),
    ) -> Result<Self, RenderError>
    where
        W: wgpu::DisplayAndWindowHandle + Clone + 'static,
    {
        let max_side = gpu.device.limits().max_texture_dimension_2d;
        let mut config = surface
            .get_default_config(
                &gpu.adapter,
                width.clamp(1, max_side),
                height.clamp(1, max_side),
            )
            .ok_or(RenderError::SurfaceUnsupported)?;
        let formats = surface.get_capabilities(&gpu.adapter).formats;
        if let Some(srgb) = formats.into_iter().find(wgpu::TextureFormat::is_srgb) {
            config.format = srgb;
        }
        let view_format = config.format.add_srgb_suffix();
        if view_format != config.format {
            config.view_formats.push(view_format);
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        gpu.checked(|| surface.configure(&gpu.device, &config))?;
        Ok(Self {
            surface,
            config,
            view_format,
            recreate: Box::new(move |instance| instance.create_surface(window.clone())),
            max_side,
            is_minimized: false,
        })
    }

    /// Format a [`Renderer`] must use to draw to this window.
    pub fn format(&self) -> wgpu::TextureFormat {
        self.view_format
    }

    /// How many frames may wait for the screen, 2 by default. With 1 what follows
    /// the mouse is closer to it, but a frame that takes too long is noticed.
    pub fn set_latency(&mut self, gpu: &Gpu, frames: u32) {
        self.config.desired_maximum_frame_latency = frames;
        self.configure(gpu);
    }

    /// Follows the window size. Zero, reported when minimized, pauses drawing
    /// until another size arrives.
    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        self.is_minimized = width == 0 || height == 0;
        if self.is_minimized {
            return;
        }
        self.config.width = width.min(self.max_side);
        self.config.height = height.min(self.max_side);
        self.configure(gpu);
    }

    /// Draws and presents one frame. Returns `false` if the window could not
    /// receive it now; the caller should simply try again later.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        view: View<'_>,
        before_present: impl FnOnce(),
    ) -> Result<bool, RenderError> {
        self.draw_with(
            gpu,
            |target, size| renderer.render(gpu, target, size, view),
            before_present,
        )
        .inspect_err(|_| renderer.discard_frame())
    }

    /// Runs `record` with the window, in [`WindowSurface::format`], and its size
    /// in pixels, and presents the result.
    ///
    /// Returns `false`, without running `record`, if the window could not receive
    /// a frame now, as when minimized. It did not wait for the screen, so pause
    /// before trying again.
    ///
    /// On an error, nothing is presented and the window can receive the next
    /// frame, unless it is [`RenderError::DeviceLost`]. A [`Renderer`] used by
    /// `record` needs [`Renderer::discard_frame`].
    pub fn draw_with(
        &mut self,
        gpu: &Gpu,
        record: impl FnOnce(&wgpu::TextureView, (u32, u32)) -> Result<(), RenderError>,
        before_present: impl FnOnce(),
    ) -> Result<bool, RenderError> {
        use wgpu::CurrentSurfaceTexture as Current;

        if self.is_minimized {
            return Ok(false);
        }
        let (texture, suboptimal) = match gpu.checked(|| self.surface.get_current_texture())? {
            Current::Success(texture) => (texture, false),
            Current::Suboptimal(texture) => (texture, true),
            Current::Timeout | Current::Occluded => return Ok(false),
            Current::Outdated => {
                self.configure(gpu);
                return Ok(false);
            }
            Current::Lost => {
                tracing::warn!("window surface lost, recreating it");
                self.surface = (self.recreate)(&gpu.instance)?;
                self.configure(gpu);
                return Ok(false);
            }
            Current::Validation => {
                return Err(gpu.frame_error("invalid window surface"));
            }
        };
        let size = (texture.texture.width(), texture.texture.height());
        let recorded = gpu.checked(|| {
            let target = texture.texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(self.view_format),
                ..Default::default()
            });
            record(&target, size)
        });
        if let Err(error) = recorded.flatten() {
            // On Vulkan, wgpu does not give back a texture that is not presented:
            // after a few, none would be left. Configuring makes new ones.
            drop(texture);
            self.configure(gpu);
            return Err(error);
        }
        before_present();
        gpu.checked(|| gpu.queue.present(texture))?;
        if suboptimal {
            self.configure(gpu);
        }
        Ok(true)
    }

    /// A failure here comes back as an error of the next frame.
    fn configure(&self, gpu: &Gpu) {
        if let Err(error) = gpu.checked(|| self.surface.configure(&gpu.device, &self.config)) {
            tracing::warn!("could not configure the window surface: {error}");
        }
    }
}
