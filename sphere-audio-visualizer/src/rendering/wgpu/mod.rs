//! Contains the WGPU Implementation for the rendering

use std::sync::Arc;

use thiserror::Error;
use wgpu::{
    CreateSurfaceError, Device, DeviceDescriptor, Instance, InstanceDescriptor, PowerPreference,
    Queue, RequestAdapterError, RequestAdapterOptions, RequestDeviceError, TextureFormat,
    TextureView,
};
use winit::window::Window;

use self::utils::CommandQueue;
pub use self::{pipeline::*, target::*};

mod pipeline;
mod target;
pub mod utils;

/// Represents the errors which could happen when initializing the WGPU
/// Rendering
#[derive(Debug, Error)]
pub enum WGPURendererInitError {
    /// The surface for the window could not be created
    #[error("surface creation failed!")]
    SurfaceCreationFailed(#[from] CreateSurfaceError),
    /// There was no compatible adapter found
    #[error("no adapter found!")]
    NoAdapterFound(#[from] RequestAdapterError),
    /// The device request failed
    #[error("device request failed!")]
    DeviceRequestFailed(#[from] RequestDeviceError),
}

/// Contains all necessary information for rendering with WGPU
pub struct WGPURenderer {
    device: Device,
    queue: Queue,
}

impl WGPURenderer {
    /// Creates a new instance which is onscreen or offscreen depending on if
    /// the window is Some or not.
    pub async fn new(
        window: Option<Arc<Window>>,
    ) -> Result<(Self, Option<SurfaceTarget>), WGPURendererInitError> {
        let instance = Instance::new(match &window {
            Some(window) => {
                InstanceDescriptor::new_with_display_handle_from_env(Box::new(window.clone()))
            }
            None => InstanceDescriptor::new_without_display_handle_from_env(),
        });

        let surface = window
            .map(|window| instance.create_surface(window))
            .transpose()?;

        let adapter = {
            let request_adapter_options = RequestAdapterOptions {
                power_preference: PowerPreference::HighPerformance,
                compatible_surface: surface.as_ref(),
                ..Default::default()
            };

            instance.request_adapter(&request_adapter_options).await?
        };

        let device_descriptor = DeviceDescriptor {
            label: Some("sphere-visualizer-device"),
            required_limits: adapter.limits(),
            ..Default::default()
        };

        let (device, queue) = adapter.request_device(&device_descriptor).await?;

        let target = surface.map(|surface| SurfaceTarget::new(surface, &adapter));

        Ok((Self { device, queue }, target))
    }

    /// Creates a instance for onscreen rendering.
    pub async fn onscreen(
        window: Arc<Window>,
    ) -> Result<(Self, SurfaceTarget), WGPURendererInitError> {
        let (this, surface) = Self::new(Some(window)).await?;

        Ok((this, surface.unwrap()))
    }

    /// Creates a instance for offscreen rendering
    pub async fn offscreen() -> Result<Self, WGPURendererInitError> {
        Ok(Self::new(None).await?.0)
    }

    /// Returns the WGPU [`Device`].
    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Returns the WGPU [`Queue`].
    pub fn queue(&self) -> &Queue {
        &self.queue
    }
}

/// A pipeline used for rendering.
pub trait Pipeline<S> {
    /// renders a new frame.
    fn render(
        &mut self,
        scene: S,
        device: &Device,
        command_queue: &mut CommandQueue,
        output_format: TextureFormat,
        output_texture: &TextureView,
    );
}
