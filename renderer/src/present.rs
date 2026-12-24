//! Shows a photo in a view.

use crate::edit::{Adjust, Edit};
use crate::gpu::{Gpu, entry, sample, uniform};
use crate::lens::LensLight;
use crate::pipeline::{Image, Pipeline};
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ViewUniform {
    viewport_center: [f32; 2],
    image_center: [f32; 2],
    full_size: [f32; 2],
    texture_origin: [f32; 2],
    texture_span: [f32; 2],
    scale: f32,
    srgb_surface: u32,
    preview_to_source: [[f32; 4]; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Size of the render target.
    pub viewport: [u32; 2],
    /// Source pixel in the middle of the target.
    pub center: [f32; 2],
    /// Target pixels per source pixel.
    pub scale: f32,
    /// Show the photo without the edit.
    pub compare: bool,
    /// By rows, from pixels of `center`'s frame to those of the photo, while cropping.
    pub warp: Option<[f32; 9]>,
}

/// A frame's film processing, ready to draw to the screen.
pub struct Prepared {
    pub bindings: Option<wgpu::BindGroup>,
    /// The grain is approximate, so the frame needs an exact render once the edit settles.
    pub live: bool,
}

pub struct Photo {
    pub size: [u32; 2],
    pub seed: u64,
    pub fit: Image,
    pub detail: Option<Image>,
    /// The light map, and the adjustments and film model it was made for.
    pub lens_light: Option<((Adjust, u32), LensLight)>,
}

impl Photo {
    fn covers_viewport(&self, image: &Image, edit: &Edit, view: &View) -> bool {
        let extent = [image.extent.width, image.extent.height];
        let Ok(pad) = edit.padding(self.size) else {
            return false;
        };
        (0..2).all(|axis| {
            let half = view.viewport[axis] as f32 / (2.0 * view.scale);
            let left = (view.center[axis] - half).floor().max(0.0);
            let right = (view.center[axis] + half)
                .ceil()
                .min(self.size[axis] as f32);
            let origin = image.origin[axis];
            let end = origin + extent[axis];
            let safe_left = if origin == 0 { 0 } else { origin + pad };
            let safe_right = if end == self.size[axis] {
                end
            } else {
                end.saturating_sub(pad)
            };
            left >= safe_left as f32 && right <= safe_right as f32
        })
    }
}

pub struct Presenter {
    labels: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    srgb: bool,
}

impl Presenter {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Self {
        let device = &gpu.device;
        let binding = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let labels = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("photo presentation"),
            entries: &[
                binding(0, uniform(size_of::<ViewUniform>(), false)),
                binding(1, sample(true)),
                binding(
                    2,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("present layout"),
            bind_group_layouts: &[Some(&labels)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/present.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("photo presentation"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("triangle"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("photo"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("preview viewport"),
            size: size_of::<ViewUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            labels,
            pipeline,
            uniform: buffer,
            srgb: format.has_srgb_suffix(),
        }
    }

    /// Records the film processing for a frame. Its output is drawn to the screen with [Self::draw].
    pub fn prepare(
        &self,
        pipeline: &Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        photo: Option<&mut Photo>,
        edit: &Edit,
        view: &View,
        live: bool,
    ) -> Result<Prepared, String> {
        let gpu = &pipeline.gpu;
        let mut approximate = false;
        let bindings = if let Some(photo) = photo {
            let original = view.compare;
            let needs_light = !original && edit.needs_light();
            let light_key = (edit.adjust, edit.film.film_model);
            if needs_light
                && !photo
                    .lens_light
                    .as_ref()
                    .is_some_and(|(key, _)| *key == light_key)
            {
                let light =
                    pipeline.prepare_lens_light(encoder, &photo.fit, &light_key.0, light_key.1);
                photo.lens_light = Some((light_key, light));
            }
            let detail = view.scale == 1.0
                && view.warp.is_none()
                && photo
                    .detail
                    .as_ref()
                    .is_some_and(|image| photo.covers_viewport(image, edit, view));
            let (image, span, frame_size) = if detail {
                let image = photo.detail.as_mut().unwrap();
                let span = [image.extent.width, image.extent.height];
                (image, span, photo.size)
            } else {
                let extent = photo.fit.extent;
                (&mut photo.fit, photo.size, [extent.width, extent.height])
            };
            if !original {
                let light = photo.lens_light.as_ref().map(|(_, light)| light);
                approximate = live
                    && pipeline.encode_live(encoder, image, edit, frame_size, photo.seed, light)?;
                if !approximate {
                    pipeline.encode(encoder, image, edit, frame_size, photo.seed, light)?;
                }
            }
            let [a, b, c, d, e, f, g, h, i] = view
                .warp
                .unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
            let uniform = ViewUniform {
                viewport_center: view.viewport.map(|v| v as f32 * 0.5),
                image_center: view.center,
                full_size: photo.size.map(|v| v as f32),
                texture_origin: image.origin.map(|v| v as f32),
                texture_span: span.map(|v| v as f32),
                scale: view.scale,
                srgb_surface: u32::from(self.srgb),
                preview_to_source: [[a, b, c, 0.0], [d, e, f, 0.0], [g, h, i, 0.0]],
            };
            gpu.queue
                .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
            let texture = if original {
                &image.source_view
            } else {
                &image.output_view
            };
            Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("preview photo"),
                layout: &self.labels,
                entries: &[
                    entry(0, self.uniform.as_entire_binding()),
                    entry(1, wgpu::BindingResource::TextureView(texture)),
                    entry(2, wgpu::BindingResource::Sampler(&gpu.smooth)),
                ],
            }))
        } else {
            None
        };
        Ok(Prepared {
            bindings,
            live: approximate,
        })
    }

    /// Draws a prepared frame, or the background alone, to the screen.
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        bindings: Option<&wgpu::BindGroup>,
    ) {
        // Match the #101010 editor background where the photo does not fill the viewport.
        let grey: f64 = 16.0 / 255.0;
        let grey = if self.srgb {
            ((grey + 0.055) / 1.055).powf(2.4)
        } else {
            grey
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("present photo"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: grey,
                        g: grey,
                        b: grey,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some(bindings) = bindings {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bindings, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
