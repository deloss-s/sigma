//! The window and the tests ask for the same graphics device.

use std::sync::Arc;

use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};

pub fn configuration() -> WgpuConfiguration {
    let mut c = WgpuConfiguration::default();
    if let WgpuSetup::CreateNew(s) = &mut c.wgpu_setup {
        with_limits(s);
    }
    c
}

pub fn with_limits(s: &mut WgpuSetupCreateNew) {
    s.device_descriptor = Arc::new(|adapter| eframe::wgpu::DeviceDescriptor {
        label: Some("sigma"),
        required_limits: crate::render::limits(adapter),
        ..Default::default()
    });
}
