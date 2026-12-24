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
        surface.configure(&gpu.device, &config);
        Ok(Self {
            surface,
            config,
            view_format,
            recreate: Box::new(move |instance| instance.create_surface(window.clone())),
            max_side,
        })
    }

    /// Format a [`Renderer`] must use to draw to this window.
    pub fn format(&self) -> wgpu::TextureFormat {
        self.view_format
    }

    /// Follows the window size. Zero, reported when minimized, is ignored.
    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width.min(self.max_side);
        self.config.height = height.min(self.max_side);
        self.surface.configure(&gpu.device, &self.config);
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
        use wgpu::CurrentSurfaceTexture as Current;

        let (texture, suboptimal) = match self.surface.get_current_texture() {
            Current::Success(texture) => (texture, false),
            Current::Suboptimal(texture) => (texture, true),
            Current::Timeout | Current::Occluded => return Ok(false),
            Current::Outdated => {
                self.surface.configure(&gpu.device, &self.config);
                return Ok(false);
            }
            Current::Lost => {
                tracing::warn!("window surface lost, recreating it");
                self.surface = (self.recreate)(&gpu.instance)?;
                self.surface.configure(&gpu.device, &self.config);
                return Ok(false);
            }
            Current::Validation => {
                return Err(gpu.frame_error("invalid window surface"));
            }
        };
        let target = texture.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.view_format),
            ..Default::default()
        });
        let size = (texture.texture.width(), texture.texture.height());
        renderer.render(gpu, &target, size, view)?;
        before_present();
        gpu.queue.present(texture);
        if suboptimal {
            self.surface.configure(&gpu.device, &self.config);
        }
        Ok(true)
    }
}
