//! The names clippy.toml bans, with nothing behind them. eng-gpu proves the
//! real paths: its `#[expect]`s fail the build when one stops resolving.

pub struct Adapter;
pub struct Device;
pub struct Surface;

impl Adapter {
    pub fn request_device(&self) -> Device {
        Device
    }
}

impl Device {
    pub fn poll(&self) {}
    pub fn limits(&self) -> u32 {
        8192
    }
}

impl Surface {
    pub fn configure(&self, _device: &Device) {}
    pub fn get_current_texture(&self) {}
}
