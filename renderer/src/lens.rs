//! The faults of a lens: falloff, glow, haze, softness and warmth.

use crate::edit::{LensEffects, softness_radius};
use crate::gpu::{Gpu, Kernel, LINEAR, entry, sample, uniform, write};
use crate::pipeline::Image;
use bytemuck::{Pod, Zeroable};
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
}

pub struct LensLight {
    glow: wgpu::TextureView,
    /// Light scattered over the frame, for the haze.
    veil: wgpu::TextureView,
}

pub struct LensPipeline {
    overview: Kernel,
    veil: Kernel,
    glow_x: Kernel,
    glow_y: Kernel,
    apply: Kernel,
}

impl LensPipeline {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(crate::tune::shader!("lens.wgsl"));
        let sampler_type = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let map = [(0, sample(true)), (5, write(MAP_FORMAT)), (7, sampler_type)];
        Self {
            overview: Kernel::new(gpu, &shader, "overview", &map),
            veil: Kernel::new(
                gpu,
                &shader,
                "veil",
                &[(0, sample(true)), (5, write(MAP_FORMAT))],
            ),
            glow_x: Kernel::new(gpu, &shader, "glow_x", &map),
            glow_y: Kernel::new(gpu, &shader, "glow_y", &map),
            apply: Kernel::new(
                gpu,
                &shader,
                "apply_lens",
                &[
                    (0, sample(true)),
                    (1, write(LINEAR)),
                    (2, uniform(size_of::<LensUniform>(), false)),
                    (3, sample(true)),
                    (7, sampler_type),
                    (8, sample(true)),
                ],
            ),
        }
    }

    pub fn prepare(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        source: &wgpu::TextureView,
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
            (&self.overview, source, &overview),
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
                    entry(7, Resource::Sampler(&gpu.smooth)),
                ],
            );
        }
        let veil = {
            // Each step averages four by four pixels, so no light falls between the samples.
            let mut light = overview;
            for edge in [MAP_EDGE / 4.0, MAP_EDGE / 16.0] {
                let map = sized(edge);
                let smaller = sized_view(map, "lens veil source");
                self.overview.run(
                    gpu,
                    encoder,
                    map,
                    &[
                        entry(0, Resource::TextureView(&light)),
                        entry(5, Resource::TextureView(&smaller)),
                        entry(7, Resource::Sampler(&gpu.smooth)),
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
        };
        LensLight { glow, veil }
    }

    /// Puts the faults of the lens on a `source` in linear light.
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
        output: &wgpu::TextureView,
    ) {
        let params = gpu.params(&LensUniform {
            origin: image.origin,
            frame_size,
            effects,
            radius: softness_radius(frame_size),
        });
        let (glow, veil) = light.map_or((source, source), |light| (&light.glow, &light.veil));
        self.apply.run(
            gpu,
            encoder,
            image.extent,
            &[
                entry(0, Resource::TextureView(source)),
                entry(1, Resource::TextureView(output)),
                entry(2, params.as_entire_binding()),
                entry(3, Resource::TextureView(glow)),
                entry(7, Resource::Sampler(&gpu.smooth)),
                entry(8, Resource::TextureView(veil)),
            ],
        );
    }
}
