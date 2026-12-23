use crate::edit::{softness_radius, LensEffects};
use crate::gpu::{
    entry, sample, storage, uniform, write, Gpu, Image, Kernel, Target, COLOR, LINEAR,
};
use bytemuck::{Pod, Zeroable};
use std::mem::size_of;
use wgpu::{BindingResource as Resource, TextureFormat, TextureUsages as Usage};

const MAP_FORMAT: TextureFormat = TextureFormat::Rgba16Float;
const MAP_EDGE: f32 = 256.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LensUniform {
    origin: [u32; 2],
    frame_size: [u32; 2],
    effects: LensEffects,
    radius: f32,
    unused: [f32; 3],
}

pub struct LensLight {
    glow: wgpu::TextureView,
    highlight: wgpu::Buffer,
    /// Light scattered over the frame, for the haze of the current lens model.
    veil: Option<wgpu::TextureView>,
}

pub struct LensPipeline {
    overview: Kernel,
    overview_linear: Kernel,
    veil: Kernel,
    glow_x: Kernel,
    glow_y: Kernel,
    find_highlight: Kernel,
    apply: Kernel,
    apply_linear: Kernel,
    sampler: wgpu::Sampler,
    empty_highlight: wgpu::Buffer,
}

impl LensPipeline {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/lens.wgsl"));
        let sampler_type = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let map = [(0, sample(true)), (5, write(MAP_FORMAT)), (7, sampler_type)];
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            overview: Kernel::new(device, &shader, "overview", &map),
            overview_linear: Kernel::new(device, &shader, "overview_linear", &map),
            veil: Kernel::new(
                device,
                &shader,
                "veil",
                &[(0, sample(true)), (5, write(MAP_FORMAT))],
            ),
            glow_x: Kernel::new(device, &shader, "glow_x", &map),
            glow_y: Kernel::new(device, &shader, "glow_y", &map),
            find_highlight: Kernel::new(
                device,
                &shader,
                "find_highlight",
                &[(0, sample(false)), (6, storage(false))],
            ),
            apply: Kernel::new(
                device,
                &shader,
                "apply_lens",
                &[
                    (0, sample(true)),
                    (1, write(COLOR)),
                    (2, uniform(size_of::<LensUniform>(), false)),
                    (3, sample(true)),
                    (4, storage(true)),
                    (7, sampler_type),
                ],
            ),
            apply_linear: Kernel::new(
                device,
                &shader,
                "apply_lens_linear",
                &[
                    (0, sample(true)),
                    (1, write(LINEAR)),
                    (2, uniform(size_of::<LensUniform>(), false)),
                    (3, sample(true)),
                    (4, storage(true)),
                    (7, sampler_type),
                    (8, sample(true)),
                ],
            ),
            sampler,
            empty_highlight: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("no lens highlight"),
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
        }
    }

    pub fn prepare(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        source: &wgpu::TextureView,
        linear: bool,
    ) -> LensLight {
        let sized = |edge: f32| {
            let scale = (edge / extent.width.max(extent.height) as f32).min(1.0);
            wgpu::Extent3d {
                width: (extent.width as f32 * scale).round().max(1.0) as u32,
                height: (extent.height as f32 * scale).round().max(1.0) as u32,
                depth_or_array_layers: 1,
            }
        };
        let map = sized(MAP_EDGE);
        let sized_view = |map, label| {
            gpu.texture(map, MAP_FORMAT, label, Usage::STORAGE_BINDING)
                .create_view(&Default::default())
        };
        let view = |label| sized_view(map, label);
        let overview = view("lens overview");
        let horizontal = view("lens glow horizontal");
        let glow = view("lens glow");
        for (kernel, input, output) in [
            (
                if linear {
                    &self.overview_linear
                } else {
                    &self.overview
                },
                source,
                &overview,
            ),
            (&self.glow_x, &overview, &horizontal),
            (&self.glow_y, &horizontal, &glow),
        ] {
            kernel.run(
                gpu,
                encoder,
                map,
                &[
                    entry(0, Resource::TextureView(input)),
                    entry(5, Resource::TextureView(output)),
                    entry(7, Resource::Sampler(&self.sampler)),
                ],
            );
        }
        let highlight = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("brightest lens highlight"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        self.find_highlight.run(
            gpu,
            encoder,
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            &[
                entry(0, Resource::TextureView(&overview)),
                entry(6, highlight.as_entire_binding()),
            ],
        );
        let veil = linear.then(|| {
            // Each step averages four by four pixels, so no light falls between the samples.
            let mut light = overview;
            for edge in [MAP_EDGE / 4.0, MAP_EDGE / 16.0] {
                let map = sized(edge);
                let smaller = sized_view(map, "lens veil source");
                self.overview_linear.run(
                    gpu,
                    encoder,
                    map,
                    &[
                        entry(0, Resource::TextureView(&light)),
                        entry(5, Resource::TextureView(&smaller)),
                        entry(7, Resource::Sampler(&self.sampler)),
                    ],
                );
                light = smaller;
            }
            let map = sized(MAP_EDGE / 16.0);
            let veil = sized_view(map, "lens veil");
            self.veil.run(
                gpu,
                encoder,
                map,
                &[
                    entry(0, Resource::TextureView(&light)),
                    entry(5, Resource::TextureView(&veil)),
                ],
            );
            veil
        });
        LensLight {
            glow,
            highlight,
            veil,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        source: &wgpu::TextureView,
        frame_size: [u32; 2],
        effects: LensEffects,
        light: Option<&LensLight>,
        (output, view): Target,
    ) -> Target {
        let params = gpu.params(&LensUniform {
            origin: image.origin,
            frame_size,
            effects,
            radius: softness_radius(frame_size),
            unused: [0.0; 3],
        });
        let (glow, highlight) = light.map_or((source, &self.empty_highlight), |light| {
            (&light.glow, &light.highlight)
        });
        self.apply.run(
            gpu,
            encoder,
            image.extent,
            &[
                entry(0, Resource::TextureView(source)),
                entry(1, Resource::TextureView(&view)),
                entry(2, params.as_entire_binding()),
                entry(3, Resource::TextureView(glow)),
                entry(4, highlight.as_entire_binding()),
                entry(7, Resource::Sampler(&self.sampler)),
            ],
        );
        (output, view)
    }

    /// Like [Self::apply], in linear light.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_linear(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        source: &wgpu::TextureView,
        frame_size: [u32; 2],
        effects: LensEffects,
        light: Option<&LensLight>,
        output: &wgpu::TextureView,
    ) {
        let params = gpu.params(&LensUniform {
            origin: image.origin,
            frame_size,
            effects,
            radius: softness_radius(frame_size),
            unused: [0.0; 3],
        });
        let (glow, highlight) = light.map_or((source, &self.empty_highlight), |light| {
            (&light.glow, &light.highlight)
        });
        let veil = light.and_then(|light| light.veil.as_ref());
        self.apply_linear.run(
            gpu,
            encoder,
            image.extent,
            &[
                entry(0, Resource::TextureView(source)),
                entry(1, Resource::TextureView(output)),
                entry(2, params.as_entire_binding()),
                entry(3, Resource::TextureView(glow)),
                entry(4, highlight.as_entire_binding()),
                entry(7, Resource::Sampler(&self.sampler)),
                entry(8, Resource::TextureView(veil.unwrap_or(source))),
            ],
        );
    }
}
