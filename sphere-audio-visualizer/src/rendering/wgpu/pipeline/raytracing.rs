use wgpu::{
    BindGroup, BindGroupDescriptor, BufferUsages, Color, ColorTargetState, ColorWrites, Device,
    FragmentState, LoadOp, Operations, PolygonMode, PrimitiveState, PrimitiveTopology, Queue,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    StoreOp, TextureFormat, TextureView, VertexState,
};

use crate::{
    module::Module,
    rendering::{
        scene::{
            ConstantBackground, PerspectiveCamera, PointLight, RaytracerScene, Rect,
            ShapeCollection, Sphere, AABB,
        },
        wgpu::{
            utils::{
                load_shader, BufferExt, CommandQueue, TypedBufferDeviceExt,
                TypedBufferInitDescriptor,
            },
            Pipeline,
        },
    },
};

use super::filmic::Filmic;

/// The shader arguments, laid out like `Args` in raytracing.wesl
#[repr(C, align(16))]
#[allow(dead_code, reason = "the fields are read by the shader")]
struct RaytracingArgs {
    raytracer_args: RaytracerArgs,
    scene_args: SceneArgs,
}

/// Laid out like `RaytracerArgs` in raytracing.wesl
#[repr(C, align(16))]
#[allow(dead_code, reason = "the fields are read by the shader")]
struct RaytracerArgs {
    camera: PerspectiveCamera,
    background: ConstantBackground,
    /// Represents the amount of ray bounces that should be simulated
    bounces: u32,
}

/// Laid out like `SceneArgs` in raytracing.wesl
#[repr(C, align(16))]
#[allow(dead_code, reason = "the fields are read by the shader")]
struct SceneArgs {
    rects_bounding_box: AABB,
    spheres_bounding_box: AABB,
}

struct RaytracerPipeline {
    pipeline: RenderPipeline,
    target_format: TextureFormat,
    filmic_bind_group: BindGroup,
}

impl RaytracerPipeline {
    fn new(device: &Device, queue: &Queue, target_format: TextureFormat) -> Self {
        let filmic = Filmic::new();
        let shader_module = load_shader(device, "raytracing", ("filmic", filmic.shader()));

        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("sphere-visualizer-raytracing-pipeline"),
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
            multiview_mask: None,
            layout: None,
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleStrip,
                polygon_mode: PolygonMode::Fill,
                ..Default::default()
            },
            multisample: Default::default(),
            cache: None,
        });

        Self {
            filmic_bind_group: filmic.bind_group(device, queue, &pipeline.get_bind_group_layout(1)),
            pipeline,
            target_format,
        }
    }
}

/// The pipeline module used for raytraced rendering
#[derive(Default)]
pub struct Raytracer {
    pipeline: Option<RaytracerPipeline>,
}

/// Stores the settings of the [`Raytracer`] pipeline module
#[derive(Clone, Default)]
pub struct RaytracerSettings;

impl Module for Raytracer {
    type Settings = RaytracerSettings;

    fn set_settings(&mut self, _settings: Self::Settings) -> &mut Self {
        self
    }

    fn settings(&self) -> Self::Settings {
        RaytracerSettings
    }
}

impl Pipeline<RaytracerScene> for Raytracer {
    fn render(
        &mut self,
        mut scene: RaytracerScene,
        device: &Device,
        command_queue: &mut CommandQueue,
        output_format: TextureFormat,
        target_texture: &TextureView,
    ) {
        let pipeline = self.pipeline.get_or_insert_with(|| {
            RaytracerPipeline::new(device, command_queue.queue(), output_format)
        });
        if pipeline.target_format != output_format {
            *pipeline = RaytracerPipeline::new(device, command_queue.queue(), output_format);
        }
        let RaytracerPipeline {
            pipeline,
            filmic_bind_group,
            ..
        } = &*pipeline;

        let spheres = scene.shapes::<Sphere>();
        let spheres_bounding_box = spheres
            .map(ShapeCollection::bounding_box)
            .cloned()
            .unwrap_or_else(AABB::empty);

        let spheres_buffer = device.create_typed_buffer_init(&TypedBufferInitDescriptor {
            label: None,
            usage: BufferUsages::STORAGE,
            value: spheres.map(ShapeCollection::shapes).unwrap_or(&[]),
        });

        let rects = scene.shapes::<Rect>();
        let rects_bounding_box = rects
            .map(ShapeCollection::bounding_box)
            .cloned()
            .unwrap_or_else(AABB::empty);

        let rects_buffer = device.create_typed_buffer_init(&TypedBufferInitDescriptor {
            label: None,
            usage: BufferUsages::STORAGE,
            value: rects.map(ShapeCollection::shapes).unwrap_or(&[]),
        });

        let point_lights_buffer = device.create_typed_buffer_init(&TypedBufferInitDescriptor {
            label: None,
            usage: BufferUsages::STORAGE,
            value: scene
                .lights_mut::<PointLight>()
                .map(Vec::as_slice)
                .unwrap_or(&[]),
        });

        let args = RaytracingArgs {
            raytracer_args: RaytracerArgs {
                camera: scene.camera,
                background: scene.background,
                bounces: scene.bounces,
            },
            scene_args: SceneArgs {
                spheres_bounding_box,
                rects_bounding_box,
            },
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
                args_buffer.as_entire_bind_group_entry(0),
                spheres_buffer.as_entire_bind_group_entry(1),
                rects_buffer.as_entire_bind_group_entry(2),
                point_lights_buffer.as_entire_bind_group_entry(3),
            ],
            layout: &layout,
        });

        let command_encoder = command_queue.command_encoder(device);

        {
            let mut render_pass = command_encoder.begin_render_pass(&RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target_texture,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            render_pass.set_pipeline(pipeline);
            render_pass.set_bind_group(0, &bind_group, &[]);
            render_pass.set_bind_group(1, filmic_bind_group, &[]);

            render_pass.draw(0..4, 0..1);
        }
    }
}
