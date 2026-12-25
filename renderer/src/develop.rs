//! The steps of the current film model between the photo and the grain.

use crate::edit::Adjust;
use crate::emulsion;
use crate::gain::GainUniform;
use crate::gpu::{COLOR, Gpu, Kernel, LINEAR, Light, entry, sample, storage, uniform, write};
use crate::pipeline::Image;
use crate::settings::Settings;
use bytemuck::{Pod, Zeroable};
use wgpu::{BindingResource as Resource, TextureUsages as Usage};

// The order is shared with develop.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Develop {
    gain: f32,
    knee: f32,
    contrast: f32,
    saturation: f32,
    interlayer: f32,
    intralayer: f32,
    edges: f32,
    nodes: f32,
    radius: u32,
    unused: [u32; 3],
    /// Shares of red, green and blue in the light of a black-and-white film, then 1. Else zeros.
    spectrum: [f32; 4],
}

pub struct DevelopPipeline {
    grade: Kernel,
    expose: Kernel,
    spread: Kernel,
    couple: Kernel,
    pub encode: Kernel,
    pub halve: Kernel,
    no_gain: wgpu::TextureView,
}

impl DevelopPipeline {
    pub fn new(gpu: &Gpu, adjust: &wgpu::ShaderModule) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::include_wgsl!("shaders/develop.wgsl"));
        let params = uniform(size_of::<Develop>(), false);
        let kernel = |entry, bindings: &[_]| Kernel::new(gpu, &module, entry, bindings);
        let step = [(0, sample(false)), (1, write(LINEAR))];
        let filtered = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let no_gain = gpu.texture(
            wgpu::Extent3d::default(),
            COLOR,
            "no gain map",
            Usage::empty(),
        );
        Self {
            grade: Kernel::new(
                gpu,
                adjust,
                "grade_linear",
                &[
                    (0, sample(false)),
                    (1, write(LINEAR)),
                    (2, uniform(size_of::<Adjust>(), false)),
                    (3, uniform(size_of::<GainUniform>(), false)),
                    (4, sample(true)),
                    (5, filtered),
                ],
            ),
            expose: kernel("expose", &[&step[..], &[(2, params)]].concat()),
            spread: kernel(
                "spread",
                &[&step[..], &[(2, params), (3, storage(true))]].concat(),
            ),
            couple: kernel(
                "couple",
                &[
                    &step[..],
                    &[
                        (2, params),
                        (3, storage(true)),
                        (4, sample(false)),
                        (5, storage(true)),
                    ],
                ]
                .concat(),
            ),
            encode: kernel("encode", &[(0, sample(false)), (1, write(COLOR))]),
            halve: kernel("halve", &step),
            no_gain: no_gain.create_view(&Default::default()),
        }
    }

    /// The photo in linear light after its adjustments, with this many stops above white.
    pub fn grade(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        adjust: &Adjust,
        headroom: f32,
    ) -> Light {
        let output = gpu.linear(image.extent);
        let (map, gain) = image
            .gain
            .as_ref()
            .map_or((&self.no_gain, GainUniform::default()), |gain| {
                (&gain.view, gain.uniform(headroom))
            });
        let [adjust, gain] = [gpu.params(adjust), gpu.params(&gain)];
        self.grade.run(
            gpu,
            encoder,
            image.extent,
            &[
                entry(0, Resource::TextureView(&image.source_view)),
                entry(1, Resource::TextureView(&output)),
                entry(2, adjust.as_entire_binding()),
                entry(3, gain.as_entire_binding()),
                entry(4, Resource::TextureView(map)),
                entry(5, Resource::Sampler(&gpu.smooth)),
            ],
        );
        output
    }

    /// Density of each layer of the negative, before its grain.
    pub fn develop(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        light: &Light,
        film: &Settings,
        edge: u32,
    ) -> Light {
        let response = emulsion::response(film);
        let coupling = emulsion::coupling(edge, film);
        let weights = coupling
            .as_ref()
            .map_or(vec![1.0], |coupling| emulsion::optics(coupling.sigma, 1.0));
        let params = gpu.params(&Develop {
            gain: response.gain,
            knee: response.knee,
            contrast: response.contrast,
            saturation: response.saturation,
            interlayer: coupling.as_ref().map_or(0.0, |c| c.interlayer as f32),
            intralayer: coupling.as_ref().map_or(0.0, |c| c.intralayer as f32),
            edges: coupling.as_ref().map_or(0.0, |c| c.edges as f32),
            nodes: (emulsion::RESPONSE_NODES - 1) as f32 / response.span,
            radius: weights.len() as u32 / 2,
            unused: [0; 3],
            spectrum: film
                .spectrum()
                .map_or([0.0; 4], |[r, g, b]| [r as f32, g as f32, b as f32, 1.0]),
        });
        let weights = gpu.buffer(
            "inhibitor spread",
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(&weights),
        );
        let layers = gpu.table("layer response", &response.layers);
        let exposed = gpu.linear(extent);
        self.expose.run(
            gpu,
            encoder,
            extent,
            &[
                entry(0, Resource::TextureView(light)),
                entry(1, Resource::TextureView(&exposed)),
                entry(2, params.as_entire_binding()),
            ],
        );
        let blurred = if coupling.is_some() {
            let blurred = gpu.linear(extent);
            self.spread.run(
                gpu,
                encoder,
                extent,
                &[
                    entry(0, Resource::TextureView(&exposed)),
                    entry(1, Resource::TextureView(&blurred)),
                    entry(2, params.as_entire_binding()),
                    entry(3, weights.as_entire_binding()),
                ],
            );
            blurred
        } else {
            exposed.clone()
        };
        let density = gpu.linear(extent);
        self.couple.run(
            gpu,
            encoder,
            extent,
            &[
                entry(0, Resource::TextureView(&exposed)),
                entry(1, Resource::TextureView(&density)),
                entry(2, params.as_entire_binding()),
                entry(3, weights.as_entire_binding()),
                entry(4, Resource::TextureView(&blurred)),
                entry(5, layers.as_entire_binding()),
            ],
        );
        density
    }
}
