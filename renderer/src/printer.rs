//! Prints a negative on the GPU; see [crate::darkroom] for the physics.

use crate::darkroom::{self, DYE_NODES, Print};
use crate::emulsion::{self, PRINT_SEED_MASK};
use crate::gpu::{COLOR, Gpu, Kernel, LINEAR, Light, entry, sample, storage, uniform, write};
use crate::paper::PAPERS;
use bytemuck::{Pod, Zeroable};
use std::cell::RefCell;
use std::collections::BTreeMap;
use wgpu::{BindingResource as Resource, TextureUsages as Usage};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Spread {
    axis: [i32; 2],
    radius: i32,
    unused: i32,
}

pub struct Printer {
    direct: Kernel,
    expose: Kernel,
    spread: Kernel,
    develop: Kernel,
    look: Kernel,
    /// The colours of each paper that was used so far, by its number, whether it has chemistry, and
    /// whether that is of film model 4. No setting changes them.
    dyes: RefCell<BTreeMap<(u32, bool, bool), wgpu::TextureView>>,
}

impl Printer {
    pub fn new(gpu: &Gpu) -> Self {
        let module = gpu
            .device
            .create_shader_module(wgpu::include_wgsl!("shaders/print.wgsl"));
        let kernel = |entry, bindings: &[_]| Kernel::new(gpu, &module, entry, bindings);
        let negative = (0, sample(false));
        let light = (1, sample(false));
        let info = (3, uniform(size_of::<darkroom::Params>(), false));
        let curves = (4, storage(true));
        let dyes = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D3,
            multisampled: false,
        };
        let between = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let [dyes, between] = [(5, dyes), (6, between)];
        let output = (7, write(LINEAR));
        let rgb = (8, write(COLOR));
        Self {
            direct: kernel("direct", &[negative, info, curves, dyes, between, rgb]),
            expose: kernel("expose", &[negative, info, output]),
            spread: kernel(
                "spread",
                &[
                    light,
                    (3, uniform(size_of::<Spread>(), false)),
                    curves,
                    output,
                ],
            ),
            develop: kernel("develop", &[light, info, curves, output]),
            look: kernel(
                "look",
                &[
                    negative,
                    light,
                    (2, sample(false)),
                    info,
                    dyes,
                    between,
                    rgb,
                ],
            ),
            dyes: RefCell::default(),
        }
    }

    /// Prints a negative, given as density above its fog. `paper` is as in the settings, and
    /// `origin` the place of the image in its frame.
    #[allow(clippy::too_many_arguments)]
    pub fn print(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        origin: [u32; 2],
        seed: u64,
        negative: &Light,
        paper: u32,
        print: &Print,
        output: &wgpu::TextureView,
    ) {
        let seed = seed ^ PRINT_SEED_MASK;
        let mut params = print.params;
        params.origin = origin;
        params.seed = [seed as u32, (seed >> 32) as u32];
        let info = gpu.params(&params);
        let curves = gpu.table("paper curves", &print.curves);
        let mut papers = self.dyes.borrow_mut();
        let dyes = &*papers
            .entry((paper, print.process.is_some(), print.early))
            .or_insert_with(|| {
                let paper = &PAPERS[paper as usize - 1];
                let table = match print.process {
                    Some(process) => darkroom::iron_dyes(process, paper, print.early),
                    None => darkroom::dyes(paper),
                };
                dye_texture(gpu, &table)
            });
        let negative = entry(0, Resource::TextureView(negative));
        let info = entry(3, info.as_entire_binding());
        let curves = entry(4, curves.as_entire_binding());
        let dyes = entry(5, Resource::TextureView(dyes));
        let between = entry(6, Resource::Sampler(&gpu.smooth));
        let rgb = entry(8, Resource::TextureView(output));
        if print.spreads == [0.0; 2] {
            let entries = [negative, info, curves, dyes, between, rgb];
            self.direct.run(gpu, encoder, extent, &entries);
            return;
        }

        let [on_paper, in_paper] = print.spreads;
        let exposed = gpu.linear(extent);
        let target = entry(7, Resource::TextureView(&exposed));
        self.expose.run(
            gpu,
            encoder,
            extent,
            &[negative.clone(), info.clone(), target],
        );
        let exposed = self.blur(gpu, encoder, extent, exposed, on_paper);
        let passed = gpu.linear(extent);
        let light = entry(1, Resource::TextureView(&exposed));
        let target = entry(7, Resource::TextureView(&passed));
        self.develop
            .run(gpu, encoder, extent, &[light, info.clone(), curves, target]);
        let scattered = self.blur(gpu, encoder, extent, passed.clone(), in_paper);
        let light = entry(1, Resource::TextureView(&passed));
        let scattered = entry(2, Resource::TextureView(&scattered));
        let entries = [negative, light, scattered, info, dyes, between, rgb];
        self.look.run(gpu, encoder, extent, &entries);
    }

    fn blur(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        mut light: Light,
        sigma: f64,
    ) -> Light {
        let weights = emulsion::optics(sigma, 1.0);
        let radius = weights.len() as i32 / 2;
        let weights = gpu.buffer(
            "paper scatter",
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(&weights),
        );
        for axis in [[1, 0], [0, 1]] {
            let info = gpu.params(&Spread {
                axis,
                radius,
                unused: 0,
            });
            let blurred = gpu.linear(extent);
            self.spread.run(
                gpu,
                encoder,
                extent,
                &[
                    entry(1, Resource::TextureView(&light)),
                    entry(3, info.as_entire_binding()),
                    entry(4, weights.as_entire_binding()),
                    entry(7, Resource::TextureView(&blurred)),
                ],
            );
            light = blurred;
        }
        light
    }
}

fn dye_texture(gpu: &Gpu, table: &[[f32; 4]]) -> wgpu::TextureView {
    let side = DYE_NODES as u32;
    let size = wgpu::Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: side,
    };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("paper dyes"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: LINEAR,
        usage: Usage::TEXTURE_BINDING | Usage::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let texels: Vec<u16> = table.iter().flatten().map(|&value| half(value)).collect();
    gpu.queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&texels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(8 * side),
            rows_per_image: Some(side),
        },
        size,
    );
    texture.create_view(&Default::default())
}

/// A half float. Values too small for a normal one become zero.
fn half(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = (bits >> 16 & 0x8000) as u16;
    let magnitude = (bits & 0x7fff_ffff) + 0x1000;
    if magnitude < 0x3880_0000 {
        sign
    } else {
        sign | ((magnitude - 0x3800_0000) >> 13).min(0x7bff) as u16
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn half_floats() {
        for (value, bits) in [(1.0, 0x3c00), (-2.0, 0xc000), (0.5, 0x3800), (0.0, 0)] {
            assert_eq!(super::half(value), bits);
        }
        assert_eq!(super::half(1.0 / 3.0), 0x3555);
    }
}
