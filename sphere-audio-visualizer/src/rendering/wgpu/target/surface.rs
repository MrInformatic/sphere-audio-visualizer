use wgpu::{
    Adapter, CurrentSurfaceTexture, Device, PresentMode, Surface, SurfaceConfiguration,
    SurfaceTexture, TextureAspect, TextureFormat, TextureUsages, TextureView,
    TextureViewDescriptor, TextureViewDimension,
};

use crate::rendering::wgpu::utils::CommandQueue;

use super::{RenderTarget, RenderTargetTexture};

/// A [`RenderTarget`] used for rendering on a surface
pub struct SurfaceTarget {
    surface: Surface<'static>,
    surface_configuration: SurfaceConfiguration,
}

impl SurfaceTarget {
    /// Creates a new instance
    pub fn new(surface: Surface<'static>, adapter: &Adapter) -> Self {
        let capabilities = surface.get_capabilities(adapter);
        // Mailbox avoids tearing without waiting for vsync, Fifo is always supported.
        let present_mode = if capabilities.present_modes.contains(&PresentMode::Mailbox) {
            PresentMode::Mailbox
        } else {
            PresentMode::Fifo
        };

        let surface_configuration = SurfaceConfiguration {
            // The first format is the preferred one.
            format: capabilities.formats[0],
            width: 0,
            height: 0,
            present_mode,
            usage: TextureUsages::RENDER_ATTACHMENT,
            color_space: Default::default(),
            alpha_mode: capabilities.alpha_modes[0],
            desired_maximum_frame_latency: 2,
            view_formats: vec![],
        };

        SurfaceTarget {
            surface,
            surface_configuration,
        }
    }
}

impl RenderTarget for SurfaceTarget {
    type Texture = SurfaceTargetTexture;

    fn target_format(&self) -> TextureFormat {
        self.surface_configuration.format
    }

    fn target_texture(&mut self, width: u32, height: u32, device: &Device) -> Self::Texture {
        if self.surface_configuration.width != width || self.surface_configuration.height != height
        {
            self.surface_configuration = SurfaceConfiguration {
                width,
                height,
                ..self.surface_configuration.clone()
            };

            self.surface.configure(device, &self.surface_configuration);
        }

        let texture = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(texture)
            | CurrentSurfaceTexture::Suboptimal(texture) => texture,
            other => panic!("failed to acquire surface texture: {other:?}"),
        };
        let texture_view = texture.texture.create_view(&TextureViewDescriptor {
            label: None,
            format: None,
            dimension: Some(TextureViewDimension::D2),
            aspect: TextureAspect::All,
            base_mip_level: 0,
            mip_level_count: None,
            base_array_layer: 0,
            array_layer_count: None,
            usage: None,
        });

        SurfaceTargetTexture {
            texture,
            texture_view,
        }
    }
}

/// The [`RenderTargetTexture`] of the [`SurfaceTarget`]
pub struct SurfaceTargetTexture {
    texture: SurfaceTexture,
    texture_view: TextureView,
}

impl RenderTargetTexture for SurfaceTargetTexture {
    type Output = ();

    fn texture_view(&self) -> &TextureView {
        &self.texture_view
    }

    fn present(self, _device: &Device, queue: &mut CommandQueue) -> Self::Output {
        queue.submit();

        queue.queue().present(self.texture)
    }
}
