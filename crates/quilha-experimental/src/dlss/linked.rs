use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dlss_wgpu::super_resolution::{
    DlssSuperResolution, DlssSuperResolutionExposure, DlssSuperResolutionRenderParameters,
};
use dlss_wgpu::{DlssFeatureFlags, DlssPerfQualityMode, DlssSdk, FeatureSupport};
use uuid::Uuid;

use super::Picture;

/// Tells NVIDIA which program this is. Any will do, but it stays the same.
const PROJECT: Uuid = Uuid::from_u128(0x6f0c_1d52_9b7e_4c43_a4d8_51f7_2c90_e3b6);

const NOT_SUPPORTED: &str = "this GPU or its driver does not have it. It needs a GeForce RTX and \
                             a recent driver";

/// The mode decides which of its models draws, and that is all it does here: this one
/// takes any size, from half of each side to all of it. The model of the other modes is
/// faster, but the brightness of its picture lags behind the scene for half a second.
const MODE: DlssPerfQualityMode = DlssPerfQualityMode::Performance;

const CLOSED: &str = "it was already closed";

/// The library cannot be called from two threads at once, whatever the device.
static TURN: Mutex<()> = Mutex::new(());

/// Calls the library. The crate panics if the GPU is lost in the middle, which
/// whoever waits for the GPU tells better.
fn call<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    catch_unwind(AssertUnwindSafe(run))
        .unwrap_or_else(|_| Err("the library of NVIDIA stopped in the middle".to_owned()))
}

/// The library is only opened once it is used. Missing is how it most often fails,
/// and that can be told right away.
fn check_file() -> Result<(), String> {
    const NAME: &str = "nvngx_dlss.dll";
    if !cfg!(windows) {
        return Ok(());
    }
    let in_kit =
        std::env::var_os("DLSS_SDK").map(|kit| PathBuf::from(kit).join("lib/Windows_x86_64/rel"));
    let next_to_program = std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.to_owned()));
    let mut folders = [in_kit, next_to_program].into_iter().flatten();
    if folders.any(|folder| folder.join(NAME).is_file()) {
        Ok(())
    } else {
        Err(format!(
            "{NAME} is missing. Put it next to the program, or set DLSS_SDK to the folder of \
             the kit of NVIDIA"
        ))
    }
}

/// An instance of Vulkan with what DLSS needs.
pub fn create_instance(descriptor: &wgpu::InstanceDescriptor) -> Result<wgpu::Instance, String> {
    check_file()?;
    let mut support = FeatureSupport::default();
    let instance = call(|| {
        dlss_wgpu::create_instance(PROJECT, descriptor, &mut support)
            .map_err(|error| error.to_string())
    })?;
    if support.super_resolution_supported {
        Ok(instance)
    } else {
        Err(NOT_SUPPORTED.to_owned())
    }
}

/// Opens an adapter of such an instance with what DLSS needs, and the features and
/// limits of `descriptor`.
pub fn request_device(
    adapter: &wgpu::Adapter,
    descriptor: &wgpu::DeviceDescriptor<'_>,
) -> Result<(wgpu::Device, wgpu::Queue), String> {
    let mut support = FeatureSupport::default();
    let limits = Some(descriptor.required_limits.clone());
    let opened = call(|| {
        dlss_wgpu::request_device(PROJECT, adapter, descriptor, &mut support, limits)
            .map_err(|error| error.to_string())
    })?;
    if support.super_resolution_supported {
        Ok(opened)
    } else {
        Err(NOT_SUPPORTED.to_owned())
    }
}

/// The library has a single state for the whole program: opened for a second device,
/// it breaks the first.
static IS_OPEN: AtomicBool = AtomicBool::new(false);

/// Whoever has it may have the library open. Goes after what it is for.
struct Slot;

impl Slot {
    fn take() -> Result<Arc<Self>, String> {
        if IS_OPEN.swap(true, Ordering::AcqRel) {
            Err("this program already uses it with another GPU, and only one can at a time".into())
        } else {
            Ok(Arc::new(Self))
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        IS_OPEN.store(false, Ordering::Release);
    }
}

/// The library of NVIDIA, for one device.
pub struct Library {
    /// `None` only while it is dropped.
    sdk: Option<Arc<Mutex<DlssSdk>>>,
    slot: Arc<Slot>,
}

impl Library {
    /// Loads it, which takes a while. It looks for a newer version of itself in the
    /// servers of NVIDIA. The device has to come from [`request_device`].
    pub fn open(device: &wgpu::Device) -> Result<Self, String> {
        let slot = Slot::take()?;
        let sdk = call(|| {
            DlssSdk::new(PROJECT, device.clone()).map_err(|error| {
                format!(
                    "the library of NVIDIA did not start: {error} Keep nvngx_dlss.dll next to \
                     the program"
                )
            })
        })?;
        Ok(Self {
            sdk: Some(sdk),
            slot,
        })
    }
}

/// DLSS for pictures of one size. Has the memory of the ones before.
pub struct Dlss {
    /// `None` only while it is dropped. Keeps the library open.
    upscaler: Option<DlssSuperResolution>,
    _slot: Arc<Slot>,
    /// A picture of one pixel that says that the color is already exposed.
    exposure: wgpu::TextureView,
    drawn: [u32; 2],
}

impl Dlss {
    /// Takes a while, and waits for the GPU when dropped. The device is the one of
    /// `library`.
    pub fn new(
        library: &Library,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        drawn: [u32; 2],
        output: [u32; 2],
    ) -> Result<Self, String> {
        let Some(sdk) = &library.sdk else {
            return Err(CLOSED.to_owned());
        };
        let flags = DlssFeatureFlags::HighDynamicRange
            | DlssFeatureFlags::LowResolutionMotionVectors
            | DlssFeatureFlags::InvertedDepth;
        let upscaler = call(|| {
            DlssSuperResolution::new(output, MODE, flags, Arc::clone(sdk), device, queue)
                .map_err(|error| error.to_string())
        })?;
        Ok(Self {
            upscaler: Some(upscaler),
            _slot: Arc::clone(&library.slot),
            exposure: one(device, queue),
            drawn,
        })
    }

    /// Records the picture. The result has to go to the queue in the same submission
    /// as `before`, right after it: the library does not check it.
    pub fn record(
        &mut self,
        adapter: &wgpu::Adapter,
        picture: &Picture<'_>,
        before: &mut wgpu::CommandEncoder,
    ) -> Result<wgpu::CommandBuffer, String> {
        let Some(upscaler) = &mut self.upscaler else {
            return Err(CLOSED.to_owned());
        };
        let [width, height] = self.drawn.map(|side| side as f32);
        let parameters = DlssSuperResolutionRenderParameters {
            color: picture.color,
            depth: picture.depth,
            motion_vectors: picture.motion,
            exposure: DlssSuperResolutionExposure::Manual {
                exposure: &self.exposure,
                exposure_scale: Some(1.0),
                pre_exposure: Some(1.0),
            },
            bias: None,
            dlss_output: picture.output,
            reset: picture.reset,
            jitter_offset: picture.jitter,
            partial_texture_size: Some(self.drawn),
            // It wants to know where each point was, in pixels.
            motion_vector_scale: Some([-width, -height]),
        };
        call(|| {
            upscaler
                .render(parameters, before, adapter)
                .map_err(|error| error.to_string())
        })
    }
}

impl Drop for Dlss {
    fn drop(&mut self) {
        close(self.upscaler.take());
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        close(self.sdk.take());
    }
}

/// The crate panics if the library refuses to close, as it does once the GPU is
/// lost. Whoever drops these already has that error to tell.
fn close<T>(parts: T) {
    let _ = call(|| {
        drop(parts);
        Ok(())
    });
}

fn one(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: 1,
        height: 1,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("dlss exposure"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &1.0_f32.to_le_bytes(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: None,
        },
        size,
    );
    texture.create_view(&Default::default())
}
