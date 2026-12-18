use egui::{epaint::ClippedShape, ClippedPrimitive, Context, TexturesDelta};
use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
use wgpu::{
    Device, LoadOp, Operations, RenderPassColorAttachment, RenderPassDescriptor, StoreOp,
    TextureFormat, TextureView,
};

use crate::rendering::wgpu::{utils::CommandQueue, Pipeline};

struct EGUIRenderPipeline {
    renderer: Renderer,
    output_format: TextureFormat,
}

impl EGUIRenderPipeline {
    fn new(device: &Device, output_format: TextureFormat) -> Self {
        Self {
            renderer: Renderer::new(device, output_format, RendererOptions::default()),
            output_format,
        }
    }
}

/// A [`Pipeline`] for rendering [`EGUIScene`]
#[derive(Default)]
pub struct EGUIRenderer {
    egui_render_pipeline: Option<EGUIRenderPipeline>,
}

/// The Scene representation for the [`EGUIRenderer`]
pub struct EGUIScene {
    screen_descriptor: ScreenDescriptor,
    paint_jobs: Vec<ClippedPrimitive>,
    textures: TexturesDelta,
}

impl EGUIScene {
    /// Creates a new Instance from the for egui rendering relevant data.
    pub fn new(
        context: &Context,
        textures_delta: TexturesDelta,
        shapes: Vec<ClippedShape>,
        screen_descriptor: ScreenDescriptor,
    ) -> Self {
        let paint_jobs = context.tessellate(shapes, screen_descriptor.pixels_per_point);

        Self {
            screen_descriptor,
            paint_jobs,
            textures: textures_delta,
        }
    }
}

impl Pipeline<EGUIScene> for EGUIRenderer {
    fn render(
        &mut self,
        mut scene: EGUIScene,
        device: &Device,
        command_queue: &mut CommandQueue,
        output_format: TextureFormat,
        output_texture: &TextureView,
    ) {
        let renderer = {
            let egui_render_pipeline = self
                .egui_render_pipeline
                .get_or_insert_with(|| EGUIRenderPipeline::new(device, output_format));

            if egui_render_pipeline.output_format != output_format {
                *egui_render_pipeline = EGUIRenderPipeline::new(device, output_format);
            }

            &mut egui_render_pipeline.renderer
        };

        let queue = command_queue.queue();

        for (id, image_deltas) in scene.textures.set.drain() {
            for image_delta in &image_deltas {
                renderer.update_texture(device, queue, id, image_delta);
            }
        }

        let command_encoder = command_queue.command_encoder(device);

        // Only paint callbacks produce extra command buffers, and none are used.
        let callback_command_buffers = renderer.update_buffers(
            device,
            queue,
            command_encoder,
            &scene.paint_jobs,
            &scene.screen_descriptor,
        );
        debug_assert!(callback_command_buffers.is_empty());

        {
            let mut render_pass = command_encoder
                .begin_render_pass(&RenderPassDescriptor {
                    label: Some("egui"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: output_texture,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Load,
                            store: StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();

            renderer.render(
                &mut render_pass,
                &scene.paint_jobs,
                &scene.screen_descriptor,
            );
        }

        for id in scene.textures.free.drain() {
            renderer.free_texture(&id);
        }
    }
}
