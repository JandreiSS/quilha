use std::convert::Infallible;

use super::Picture;

const MISSING: &str = "this program was built without it";

pub fn create_instance(_: &wgpu::InstanceDescriptor) -> Result<wgpu::Instance, String> {
    Err(MISSING.to_owned())
}

pub fn request_device(
    _: &wgpu::Adapter,
    _: &wgpu::DeviceDescriptor<'_>,
) -> Result<(wgpu::Device, wgpu::Queue), String> {
    Err(MISSING.to_owned())
}

/// Never exists.
pub struct Library(Infallible);

impl Library {
    pub fn open(_: &wgpu::Device) -> Result<Self, String> {
        Err(MISSING.to_owned())
    }
}

/// Never exists.
pub struct Dlss(Infallible);

impl Dlss {
    pub fn new(
        library: &Library,
        _: &wgpu::Device,
        _: &wgpu::Queue,
        _: [u32; 2],
        _: [u32; 2],
    ) -> Result<Self, String> {
        match library.0 {}
    }

    pub fn record(
        &mut self,
        _: &wgpu::Adapter,
        _: &Picture<'_>,
        _: &mut wgpu::CommandEncoder,
    ) -> Result<wgpu::CommandBuffer, String> {
        match self.0 {}
    }
}
