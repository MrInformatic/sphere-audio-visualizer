use glam::{Vec2, Vec3A};
use wgpu::{
    include_wgsl, BindGroupDescriptor, BindGroupEntry, BufferUsages, Color, ColorTargetState,
    ColorWrites, Device, FragmentState, LoadOp, Operations, PolygonMode, PrimitiveState,
    PrimitiveTopology, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline,
    RenderPipelineDescriptor, StoreOp, TextureFormat, TextureView, VertexState,
};

use crate::{
    module::Module,
    rendering::{
        scene::MetaballsScene,
        wgpu::{
            utils::{
                CommandQueue, {TypedBufferDeviceExt, TypedBufferInitDescriptor},
            },
            Pipeline,
        },
    },
};

/// The shader arguments, laid out like `Args` in metaballs.wgsl
#[repr(C, align(16))]
#[allow(dead_code, reason = "the fields are read by the shader")]
struct MetaballsArgs {
    /// Represents the color of the halo
    color: Vec3A,
    /// Represents the size of the viewport in pixels
    size: Vec2,
    /// Represents the zoom factor of the viewport
    zoom: f32,
}

struct MetaballsPipeline(RenderPipeline, TextureFormat);

impl MetaballsPipeline {
    fn new(device: &Device, target_format: TextureFormat) -> Self {
        let shader_module = device.create_shader_module(include_wgsl!("metaballs.wgsl"));

        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("sphere-visualizer-metaballs-pipeline"),
            vertex: VertexState {
                module: &shader_module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &shader_module,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: ColorWrites::COLOR,
                })],
            }),
            depth_stencil: None,
            multiview: None,
            layout: None,
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleStrip,
                polygon_mode: PolygonMode::Fill,
                ..Default::default()
            },
            multisample: Default::default(),
            cache: None,
        });

        Self(pipeline, target_format)
    }
}

/// The pipeline module for rendering metaballs scenes
#[derive(Default)]
pub struct Metaballs {
    pipeline: Option<MetaballsPipeline>,
}

/// Stores the settings of the [`Metaballs`] pipeline module
#[derive(Clone, Default)]
pub struct MetaballsSettings;

impl Module for Metaballs {
    type Settings = MetaballsSettings;

    fn set_settings(&mut self, _settings: Self::Settings) -> &mut Self {
        self
    }

    fn settings(&self) -> Self::Settings {
        MetaballsSettings
    }
}

impl Pipeline<MetaballsScene> for Metaballs {
    fn render(
        &mut self,
        scene: MetaballsScene,
        device: &Device,
        command_queue: &mut CommandQueue,
        output_format: TextureFormat,
        output_texture: &TextureView,
    ) {
        let pipeline = self
            .pipeline
            .get_or_insert_with(|| MetaballsPipeline::new(device, output_format));
        if pipeline.1 != output_format {
            *pipeline = MetaballsPipeline::new(device, output_format);
        }
        let pipeline = &pipeline.0;

        let metaballs_buffer = device.create_typed_buffer_init(&TypedBufferInitDescriptor {
            label: None,
            usage: BufferUsages::STORAGE,
            value: scene.metaballs.as_slice(),
        });

        let args = MetaballsArgs {
            color: scene.color,
            size: scene.size,
            zoom: scene.zoom,
        };

        let args_buffer = device.create_typed_buffer_init(&TypedBufferInitDescriptor {
            label: None,
            usage: BufferUsages::STORAGE,
            value: &args,
        });

        let layout = pipeline.get_bind_group_layout(0);

        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: args_buffer.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: metaballs_buffer.as_entire_binding(),
                },
            ],
            layout: &layout,
        });

        let command_encoder = command_queue.command_encoder(device);

        {
            let mut render_pass = command_encoder.begin_render_pass(&RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: output_texture,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            render_pass.set_pipeline(pipeline);
            render_pass.set_bind_group(0, &bind_group, &[]);

            render_pass.draw(0..4, 0..1);
        }
    }
}
