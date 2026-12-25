//! Prepares the pixels of a photo: crops and turns them.

use crate::gpu::{COLOR, Gpu, Kernel, entry, sample, uniform, write};
use bytemuck::{Pod, Zeroable};
use wgpu::{BindingResource as Resource, TextureUsages as Usage};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Warp {
    rows: [[f32; 4]; 3],
}

pub struct SourcePipeline {
    warp: Kernel,
}

impl SourcePipeline {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::include_wgsl!("shaders/source.wgsl"));
        let filtered = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let warp = Kernel::new(
            gpu,
            &module,
            "warp",
            &[
                (0, sample(true)),
                (1, write(COLOR)),
                (2, filtered),
                (3, uniform(size_of::<Warp>(), false)),
            ],
        );
        Self { warp }
    }

    pub fn warp(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        input: Option<wgpu::Texture>,
        size: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<wgpu::Texture, String> {
        let extent = gpu.image_extent(size)?;
        const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        if let Some(input) = &input
            && input.size() == extent
            && matrix == IDENTITY
        {
            return Ok(input.clone());
        }

        let output = gpu.texture(
            extent,
            COLOR,
            "prepared source",
            Usage::STORAGE_BINDING | Usage::COPY_SRC,
        );
        if let Some(input) = input {
            let source = input.create_view(&Default::default());
            let target = output.create_view(&Default::default());
            let rows =
                std::array::from_fn(|i| [matrix[3 * i], matrix[3 * i + 1], matrix[3 * i + 2], 0.0]);
            let params = gpu.params(&Warp { rows });
            self.warp.run(
                gpu,
                encoder,
                extent,
                &[
                    entry(0, Resource::TextureView(&source)),
                    entry(1, Resource::TextureView(&target)),
                    entry(2, Resource::Sampler(&gpu.smooth)),
                    entry(3, params.as_entire_binding()),
                ],
            );
        }
        Ok(output)
    }
}
