use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};

use quilha_experimental::dlss;

use crate::{RenderError, WindowSurface};

/// Used when the GPU has them; nothing may depend on them.
const OPTIONAL_FEATURES: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY
    .union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
    .union(RAY_FEATURES);

/// All needed to trace rays: the queries, and any texture of the scene from one
/// shader. Useless apart, so a GPU opens with all or none of them.
const RAY_FEATURES: wgpu::Features = wgpu::Features::EXPERIMENTAL_RAY_QUERY
    .union(wgpu::Features::TEXTURE_BINDING_ARRAY)
    .union(wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING)
    .union(wgpu::Features::PARTIALLY_BOUND_BINDING_ARRAY);

/// How many a shader may read when tracing rays. The default is 8, and the ones
/// of the scene already take half of them.
const RAY_STORAGE_BUFFERS: u32 = 16;

/// Set to 0, opens every GPU as if it could not trace rays.
const RAY_VARIABLE: &str = "QUILHA_RAY_QUERY";

/// Set to 0, opens every GPU as if it had no DLSS.
const DLSS_VARIABLE: &str = "QUILHA_DLSS";

/// What [`Gpu::check_alive`] sends to the GPU and expects back. Any number but 0,
/// which is what a buffer that no one wrote to has.
const SIGN_OF_LIFE: u32 = 0x5155_494C;

/// An open GPU, with or without a window.
pub struct Gpu {
    pub(crate) instance: wgpu::Instance,
    pub(crate) adapter: wgpu::Adapter,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    /// Why it cannot trace rays, if it cannot.
    no_rays: Option<String>,
    /// Why it has no DLSS, if it does not.
    no_dlss: Option<String>,
    /// Why the device was lost, once that happens.
    lost: Arc<OnceLock<String>>,
}

/// Identification of the GPU in use.
#[derive(Debug, Clone)]
pub struct GpuInfo {
    pub name: String,
    pub backend: String,
    pub driver: String,
    pub ray_query: bool,
}

impl fmt::Display for GpuInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            name,
            backend,
            driver,
            ray_query,
        } = self;
        let ray_query = if *ray_query { "yes" } else { "no" };
        write!(f, "{name} | {backend} | {driver} | ray query: {ray_query}")
    }
}

/// Backend sets to try, in order. Vulkan comes first because it is the only
/// one where wgpu 30 documents ray query. `WGPU_BACKEND` overrides the choice.
fn backend_candidates(choice: Option<&str>) -> Result<Vec<wgpu::Backends>, RenderError> {
    match choice.map(str::trim) {
        None | Some("") if cfg!(target_vendor = "apple") => Ok(vec![wgpu::Backends::METAL]),
        None | Some("") => Ok(vec![wgpu::Backends::VULKAN, wgpu::Backends::all()]),
        Some(name) => match wgpu::Backends::from_comma_list(name) {
            backends if backends.is_empty() => Err(RenderError::UnknownBackend(name.to_owned())),
            backends => Ok(vec![backends]),
        },
    }
}

fn backend_choice() -> Option<String> {
    std::env::var("WGPU_BACKEND").ok()
}

/// Opens an instance, with what DLSS needs if it can be used, or else why not.
fn open_instance(descriptor: wgpu::InstanceDescriptor) -> (wgpu::Instance, Option<String>) {
    let variable = std::env::var(DLSS_VARIABLE).ok();
    let is_off = variable.is_some_and(|value| value.trim() == "0");
    let opened = if is_off {
        Err(format!("{DLSS_VARIABLE} is 0"))
    } else if descriptor.backends == wgpu::Backends::VULKAN {
        dlss::create_instance(&descriptor)
    } else {
        Err("Quilha only has it on Vulkan".to_owned())
    };
    match opened {
        Ok(instance) => (instance, None),
        Err(reason) => (wgpu::Instance::new(descriptor), Some(reason)),
    }
}

impl Gpu {
    /// Opens the GPU without a window, for captures and tests.
    pub fn headless() -> Result<Self, RenderError> {
        Self::headless_with(OPTIONAL_FEATURES)
    }

    pub(crate) fn headless_with(optional: wgpu::Features) -> Result<Self, RenderError> {
        let candidates = backend_candidates(backend_choice().as_deref())?;
        for &backends in &candidates {
            let mut desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
            desc.backends = backends;
            let (instance, no_dlss) = open_instance(desc);
            if let Some(adapter) = request_adapter(&instance, None) {
                return Self::open(instance, adapter, optional, no_dlss);
            }
        }
        Err(no_adapter(&candidates))
    }

    /// Opens a GPU able to present to `window`.
    pub fn for_window<D, W>(
        display: D,
        window: W,
        size: (u32, u32),
    ) -> Result<(Self, WindowSurface), RenderError>
    where
        D: wgpu::wgt::WgpuHasDisplayHandle + Clone,
        W: wgpu::DisplayAndWindowHandle + Clone + 'static,
    {
        let candidates = backend_candidates(backend_choice().as_deref())?;
        let mut surface_error = None;
        for &backends in &candidates {
            let mut desc = wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(
                display.clone(),
            ));
            desc.backends = backends;
            let (instance, no_dlss) = open_instance(desc);
            let surface = match instance.create_surface(window.clone()) {
                Ok(surface) => surface,
                Err(error) => {
                    surface_error = Some(error);
                    continue;
                }
            };
            if let Some(adapter) = request_adapter(&instance, Some(&surface)) {
                let gpu = Self::open(instance, adapter, OPTIONAL_FEATURES, no_dlss)?;
                let surface = WindowSurface::new(&gpu, surface, window, size)?;
                return Ok((gpu, surface));
            }
        }
        Err(match surface_error {
            Some(error) => error.into(),
            None => no_adapter(&candidates),
        })
    }

    fn open(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        optional: wgpu::Features,
        mut no_dlss: Option<String>,
    ) -> Result<Self, RenderError> {
        let variable = std::env::var(RAY_VARIABLE).ok();
        let mut no_rays = missing_rays(
            variable.as_deref(),
            adapter.get_info().backend,
            adapter.features() & optional,
        );
        // The defaults suit old phones: 8K textures and 128 MiB per binding.
        let available = adapter.limits();
        let required_limits = wgpu::Limits {
            max_texture_dimension_2d: available.max_texture_dimension_2d,
            max_buffer_size: available.max_buffer_size,
            max_storage_buffer_binding_size: available.max_storage_buffer_binding_size,
            ..Default::default()
        };
        let mut request = |has_rays: bool| {
            let mut descriptor = wgpu::DeviceDescriptor {
                label: Some("quilha"),
                required_features: adapter.features() & (optional - RAY_FEATURES),
                required_limits: required_limits.clone(),
                ..Default::default()
            };
            if has_rays {
                descriptor.required_features |= RAY_FEATURES;
                descriptor.experimental_features = quilha_experimental::experimental_features();
                descriptor.required_limits = wgpu::Limits {
                    max_binding_array_elements_per_shader_stage: available
                        .max_binding_array_elements_per_shader_stage,
                    max_binding_array_sampler_elements_per_shader_stage: available
                        .max_binding_array_sampler_elements_per_shader_stage,
                    max_storage_buffers_per_shader_stage: available
                        .max_storage_buffers_per_shader_stage
                        .min(RAY_STORAGE_BUFFERS),
                    ..required_limits
                        .clone()
                        .using_acceleration_structure_values(available.clone())
                };
            }
            if no_dlss.is_none() {
                match dlss::request_device(&adapter, &descriptor) {
                    Ok(opened) => return Ok(opened),
                    Err(reason) => no_dlss = Some(reason),
                }
            }
            pollster::block_on(adapter.request_device(&descriptor))
        };
        let with_rays = match no_rays {
            Some(_) => None,
            // Nothing else may depend on an experimental feature.
            None => request(true)
                .inspect_err(|error| no_rays = Some(format!("the driver refused it: {error}")))
                .ok(),
        };
        let (device, queue) = match with_rays {
            Some(opened) => opened,
            None => request(false)?,
        };
        let lost = Arc::new(OnceLock::new());
        device.set_device_lost_callback({
            let lost = Arc::clone(&lost);
            move |reason, message| {
                // Only the first reason matters.
                let _ = lost.set(format!("{reason:?}: {message}"));
            }
        });
        let gpu = Self {
            instance,
            adapter,
            device,
            queue,
            no_rays,
            no_dlss,
            lost,
        };
        tracing::info!("GPU: {}", gpu.info());
        Ok(gpu)
    }

    /// Why this GPU cannot trace rays, or `None` if it can.
    pub fn no_ray_tracing(&self) -> Option<&str> {
        self.no_rays.as_deref()
    }

    /// Why this GPU cannot use [`Upscaler::Dlss`](crate::Upscaler::Dlss), or `None`
    /// if it seems to: the library of NVIDIA is only loaded once it is asked for.
    pub fn no_dlss(&self) -> Option<&str> {
        self.no_dlss.as_deref()
    }

    /// For drawing along with a [`Renderer`](crate::Renderer), as a user
    /// interface does.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Fails once the device is lost. From then on wgpu accepts any work and does
    /// none of it, without an error.
    fn check_lost(&self) -> Result<(), RenderError> {
        match self.lost.get() {
            Some(reason) => Err(RenderError::DeviceLost(reason.clone())),
            None => Ok(()),
        }
    }

    /// Explains a frame refused without details by the graphics library.
    pub(crate) fn frame_error(&self, message: &str) -> RenderError {
        self.check_lost()
            .err()
            .unwrap_or_else(|| RenderError::Validation(message.to_owned()))
    }

    /// Runs GPU work, turning its errors into a [`RenderError`]. Without this,
    /// wgpu panics on them. Only sees the work done in this thread.
    ///
    /// On an error, a [`Renderer`](crate::Renderer) used by `work` needs
    /// [`discard_frame`](crate::Renderer::discard_frame).
    pub fn checked<T>(&self, work: impl FnOnce() -> T) -> Result<T, RenderError> {
        let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        // Raised when a driver or shader compiler fails without explanation.
        let internal = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let value = work();
        let internal = pollster::block_on(internal.pop());
        let validation = pollster::block_on(validation.pop());
        let memory = pollster::block_on(memory.pop());
        // It may also cause validation errors and the loss of the device: report the
        // cause.
        if memory.is_some() {
            return Err(RenderError::OutOfMemory);
        }
        // Scopes never see it, and it may cause any of the other errors.
        self.check_lost()?;
        match validation.or(internal) {
            Some(error) => {
                // What a lost device makes is not valid, and wgpu may only tell why
                // when asked.
                let _ = self.wait();
                Err(self.frame_error(&error.to_string()))
            }
            None => Ok(value),
        }
    }

    /// Waits until the GPU finishes everything submitted to it.
    pub(crate) fn wait(&self) -> Result<(), RenderError> {
        self.check_lost()?;
        let poll = || self.device.poll(wgpu::PollType::wait_indefinitely());
        // wgpu panics if the device is lost while it waits. Nothing of ours is in
        // the middle of a change, and a lost device is of no more use.
        let polled = catch_unwind(AssertUnwindSafe(poll));
        self.check_lost()?;
        match polled {
            Ok(polled) => polled
                .map(|_| ())
                .map_err(|error| RenderError::Readback(error.to_string())),
            Err(panic) => Err(RenderError::DeviceLost(panic_message(&*panic))),
        }
    }

    /// Asks the GPU for an answer that only one that works can give.
    ///
    /// A lost device leaves zeros in what it should have written, and nothing
    /// promises that wgpu already knows: some drivers end the wait as if the work
    /// was done. Once lost it never comes back, so an answer now also vouches for
    /// all that was submitted before.
    pub(crate) fn check_alive(&self) -> Result<(), RenderError> {
        let answer = self.checked(|| {
            let buffer = |label, usage| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: size_of::<u32>() as u64,
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
            let question = buffer("question", wgpu::BufferUsages::COPY_SRC);
            let answer = buffer("answer", wgpu::BufferUsages::MAP_READ);
            self.queue
                .write_buffer(&question, 0, &SIGN_OF_LIFE.to_ne_bytes());
            let mut encoder = self.device.create_command_encoder(&Default::default());
            encoder.copy_buffer_to_buffer(&question, 0, &answer, 0, None);
            self.queue.submit([encoder.finish()]);
            answer
        })?;
        let answer = self.map_buffer(&answer, <[u8]>::to_vec)?;
        check_answer(&answer)
    }

    /// Waits for the GPU and gives `read` the contents of a buffer made with
    /// `MAP_READ`. Fails if the GPU was lost before it finished writing them.
    pub(crate) fn read_buffer<T>(
        &self,
        buffer: &wgpu::Buffer,
        read: impl FnOnce(&[u8]) -> T,
    ) -> Result<T, RenderError> {
        let value = self.map_buffer(buffer, read)?;
        self.check_alive()?;
        Ok(value)
    }

    /// Like [`Gpu::read_buffer`], but may give zeros if the GPU was lost.
    fn map_buffer<T>(
        &self,
        buffer: &wgpu::Buffer,
        read: impl FnOnce(&[u8]) -> T,
    ) -> Result<T, RenderError> {
        let failed = |error: &dyn fmt::Display| match self.check_lost() {
            Err(lost) => lost,
            Ok(()) => RenderError::Readback(error.to_string()),
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        self.checked(|| {
            buffer.map_async(wgpu::MapMode::Read, .., move |result| {
                // The receiver only disappears if this function already failed.
                let _ = sender.send(result);
            });
        })?;
        self.wait()?;
        receiver
            .recv()
            .map_err(|e| failed(&e))?
            .map_err(|e| failed(&e))?;
        let value = read(&buffer.get_mapped_range(..).map_err(|e| failed(&e))?);
        buffer.unmap();
        Ok(value)
    }

    pub fn info(&self) -> GpuInfo {
        let info = self.adapter.get_info();
        GpuInfo {
            name: info.name,
            backend: info.backend.to_string(),
            driver: format!("{} {}", info.driver, info.driver_info)
                .trim()
                .to_owned(),
            ray_query: self.no_rays.is_none(),
        }
    }
}

fn check_answer(answer: &[u8]) -> Result<(), RenderError> {
    if answer == SIGN_OF_LIFE.to_ne_bytes() {
        Ok(())
    } else {
        Err(RenderError::DeviceLost(
            "it no longer does what it is asked to, and the driver gave no reason".to_owned(),
        ))
    }
}

/// What a panic said.
fn panic_message(panic: &(dyn std::any::Any + Send)) -> String {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    text.or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("the driver gave no reason")
        .to_owned()
}

/// Why rays cannot be traced, or `None` if they can. wgpu 30 only documents ray
/// queries for Vulkan.
fn missing_rays(
    variable: Option<&str>,
    backend: wgpu::Backend,
    features: wgpu::Features,
) -> Option<String> {
    if variable.map(str::trim) == Some("0") {
        Some(format!("{RAY_VARIABLE} is 0"))
    } else if backend != wgpu::Backend::Vulkan {
        Some(format!("it needs Vulkan, and the backend is {backend}"))
    } else if !features.contains(RAY_FEATURES) {
        Some("the GPU or its driver does not have ray queries".to_owned())
    } else {
        None
    }
}

fn request_adapter(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Option<wgpu::Adapter> {
    pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: surface,
        ..Default::default()
    }))
    .inspect_err(|error| tracing::debug!("adapter request failed: {error}"))
    .ok()
}

fn no_adapter(candidates: &[wgpu::Backends]) -> RenderError {
    let tried: Vec<_> = candidates.iter().map(|b| format!("{b:?}")).collect();
    RenderError::NoAdapter {
        tried: tried.join(", "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rays_need_vulkan_and_every_feature() {
        let missing = |variable, backend, features| {
            missing_rays(variable, backend, features).unwrap_or_default()
        };
        let vulkan = wgpu::Backend::Vulkan;
        assert_eq!(missing(None, vulkan, RAY_FEATURES), "");
        assert_eq!(missing(Some("1"), vulkan, RAY_FEATURES), "");
        assert!(missing(Some("0"), vulkan, RAY_FEATURES).contains("QUILHA_RAY_QUERY"));
        assert!(missing(None, wgpu::Backend::Dx12, RAY_FEATURES).contains("Vulkan"));
        let query = wgpu::Features::EXPERIMENTAL_RAY_QUERY;
        assert!(missing(None, vulkan, query).contains("driver"));
        assert!(missing(None, vulkan, RAY_FEATURES - query).contains("driver"));
    }

    #[test]
    fn an_answer_of_zeros_is_a_lost_gpu() {
        assert!(check_answer(&SIGN_OF_LIFE.to_ne_bytes()).is_ok());
        let lost = check_answer(&[0; 4]);
        assert!(matches!(lost, Err(RenderError::DeviceLost(_))), "{lost:?}");
    }

    #[test]
    fn a_panic_keeps_its_message() {
        for panic in [
            catch_unwind(|| panic!("fixed")),
            catch_unwind(|| panic!("{}", "fixed")),
        ] {
            assert_eq!(panic_message(&*panic.unwrap_err()), "fixed");
        }
    }

    #[test]
    fn backend_choice_is_validated() {
        let default = backend_candidates(None).unwrap();
        assert_eq!(backend_candidates(Some("")).unwrap(), default);
        assert_eq!(
            backend_candidates(Some("dx12")).unwrap(),
            [wgpu::Backends::DX12]
        );
        assert!(matches!(
            backend_candidates(Some("foo")),
            Err(RenderError::UnknownBackend(name)) if name == "foo"
        ));
    }
}
