//! Prepares the pixels of a photo: covers what was removed, then crops and turns them.

use crate::gpu::{COLOR, Gpu, Kernel, entry, sample, uniform, write};
use bytemuck::{Pod, Zeroable};
use wgpu::{BindingResource as Resource, TextureUsages as Usage};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Warp {
    rows: [[f32; 4]; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Composite {
    destination: [f32; 4],
    area: [u32; 4],
    grid: [f32; 4],
    noise: [f32; 4],
    options: [u32; 4],
    tone: [f32; 4],
    amplitudes: [[f32; 4]; 4],
    mix: [[f32; 4]; 3],
    normalization: [f32; 4],
    lattice: [[i32; 4]; 3],
}

#[derive(Clone, Copy, Default)]
pub struct OverlayGrain {
    pub unit: f32,
    pub tone_mean: f32,
    pub tone_slope: f32,
    pub amplitudes: [[f32; 4]; 4],
    pub mix: [[f32; 4]; 3],
    pub normalization: [f32; 4],
}

/// A patch over some pixels.
#[derive(Clone, Copy)]
pub struct Overlay<'a> {
    pub fill: &'a wgpu::Texture,
    pub detail: Option<&'a wgpu::Texture>,
    /// Left, top, right, bottom in the input bitmap's pixel grid.
    pub destination: [f32; 4],
    /// Legacy per-tone luma and chroma deviations, in byte values.
    pub noise: [f32; 4],
    pub seed: u32,
    pub grain: OverlayGrain,
}

pub struct SourcePipeline {
    warp: Kernel,
    composite: Kernel,
    residual: Kernel,
    lattice_horizontal: Kernel,
    lattice_vertical: Kernel,
    empty_lattice: wgpu::TextureView,
}

impl SourcePipeline {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::include_wgsl!("shaders/source.wgsl"));
        let filtered = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let warp = Kernel::new(
            device,
            &module,
            "warp",
            &[
                (0, sample(true)),
                (1, write(COLOR)),
                (2, filtered),
                (3, uniform(size_of::<Warp>(), false)),
            ],
        );
        let lattice_read = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        };
        let lattice_write = wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: wgpu::TextureFormat::Rgba32Float,
            view_dimension: wgpu::TextureViewDimension::D2Array,
        };
        let patch_uniform = uniform(size_of::<Composite>(), false);
        let lattice_horizontal = Kernel::new(
            device,
            &module,
            "lattice_horizontal",
            &[(4, patch_uniform), (8, lattice_write)],
        );
        let lattice_vertical = Kernel::new(
            device,
            &module,
            "lattice_vertical",
            &[(4, patch_uniform), (7, lattice_read), (8, lattice_write)],
        );
        let empty_lattice = gpu
            .texture(
                wgpu::Extent3d {
                    depth_or_array_layers: 3,
                    ..Default::default()
                },
                wgpu::TextureFormat::Rgba32Float,
                "empty retouch grain lattice",
                Usage::empty(),
            )
            .create_view(&Default::default());
        let composite = Kernel::new(
            device,
            &module,
            "composite",
            &[
                (0, sample(true)),
                (1, write(COLOR)),
                (2, filtered),
                (4, patch_uniform),
                (5, sample(true)),
                (6, sample(true)),
                (7, lattice_read),
            ],
        );
        let residual = Kernel::new(
            device,
            &module,
            "grain_residual",
            &[
                (0, sample(false)),
                (1, write(COLOR)),
                (9, sample(false)),
                (10, uniform(16, false)),
            ],
        );
        Self {
            warp,
            composite,
            residual,
            lattice_horizontal,
            lattice_vertical,
            empty_lattice,
        }
    }

    pub fn warp(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        input: Option<wgpu::Texture>,
        size: [u32; 2],
        matrix: [f32; 9],
        clamp_edges: bool,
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
            let mut rows =
                std::array::from_fn(|i| [matrix[3 * i], matrix[3 * i + 1], matrix[3 * i + 2], 0.0]);
            rows[0][3] = f32::from(u8::from(clamp_edges));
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

    pub fn grain_residual(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        grainy: &wgpu::TextureView,
        clean: &wgpu::TextureView,
        [left, top, width, height]: [u32; 4],
    ) -> Result<wgpu::Texture, String> {
        let extent = gpu.image_extent([width, height])?;
        let output = gpu.texture(
            extent,
            COLOR,
            "baked grain residual",
            Usage::STORAGE_BINDING | Usage::COPY_SRC,
        );
        let target = output.create_view(&Default::default());
        let params = gpu.params(&[left, top, 0, 0]);
        self.residual.run(
            gpu,
            encoder,
            extent,
            &[
                entry(0, Resource::TextureView(grainy)),
                entry(1, Resource::TextureView(&target)),
                entry(9, Resource::TextureView(clean)),
                entry(10, params.as_entire_binding()),
            ],
        );
        Ok(output)
    }

    pub fn composite(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        base: &wgpu::Texture,
        grid: [f32; 4],
        patch: Overlay<'_>,
    ) -> Result<(), String> {
        let [left, top, right, bottom] = patch.destination;
        let x = (left.floor() as u32).min(base.width());
        let y = (top.floor() as u32).min(base.height());
        let width = (right.ceil() as u32).min(base.width()).saturating_sub(x);
        let height = (bottom.ceil() as u32).min(base.height()).saturating_sub(y);
        if width == 0 || height == 0 {
            return Ok(());
        }

        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let output = gpu.texture(
            extent,
            COLOR,
            "retouch area",
            Usage::STORAGE_BINDING | Usage::COPY_SRC,
        );
        let source = base.create_view(&Default::default());
        let target = output.create_view(&Default::default());
        let fill = patch.fill.create_view(&Default::default());
        let detail = patch
            .detail
            .unwrap_or(patch.fill)
            .create_view(&Default::default());
        let grain = if patch.grain.unit > 0.0 {
            patch.grain
        } else {
            OverlayGrain::default()
        };
        let lattice = std::array::from_fn(|i| {
            let band = i + 1;
            let spacing = (1 << band) as f64;
            if grain.amplitudes[band][..3]
                .iter()
                .all(|&amplitude| amplitude < 0.05)
                || f64::from(grain.unit) * spacing < f64::from(grid[2])
            {
                return [0; 4];
            }
            let axis = |start: u32, count: u32, origin: f32, step: f32| {
                let cells = |pixel: u32| {
                    ((f64::from(origin) + f64::from(pixel) * f64::from(step))
                        / (f64::from(grain.unit) * spacing))
                        .floor() as i32
                };
                let lower = cells(start).saturating_sub(4);
                let upper = cells(start + count).saturating_add(5);
                (lower, upper.saturating_sub(lower))
            };
            let (left, width) = axis(x, width, grid[0], grid[2]);
            let (top, height) = axis(y, height, grid[1], grid[3]);
            [left, top, width, height]
        });
        for band in lattice {
            if band[2] > 0 {
                gpu.image_extent([band[2] as u32, band[3] as u32])?;
            }
        }
        let params = gpu.params(&Composite {
            destination: patch.destination,
            area: [x, y, width, height],
            grid,
            noise: patch.noise,
            options: [patch.seed, u32::from(patch.detail.is_some()), 0, 0],
            tone: [grain.unit, grain.tone_mean, grain.tone_slope, 0.0],
            amplitudes: grain.amplitudes,
            mix: grain.mix,
            normalization: grain.normalization,
            lattice,
        });
        let lattice = self.prepare_lattice(gpu, encoder, &params, lattice);
        self.composite.run(
            gpu,
            encoder,
            extent,
            &[
                entry(0, Resource::TextureView(&source)),
                entry(1, Resource::TextureView(&target)),
                entry(2, Resource::Sampler(&gpu.smooth)),
                entry(4, params.as_entire_binding()),
                entry(5, Resource::TextureView(&fill)),
                entry(6, Resource::TextureView(&detail)),
                entry(
                    7,
                    Resource::TextureView(lattice.as_ref().unwrap_or(&self.empty_lattice)),
                ),
            ],
        );
        encoder.copy_texture_to_texture(
            output.as_image_copy(),
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z: 0 },
                ..base.as_image_copy()
            },
            extent,
        );
        Ok(())
    }

    fn prepare_lattice(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        params: &wgpu::Buffer,
        bands: [[i32; 4]; 3],
    ) -> Option<wgpu::TextureView> {
        let width = bands.iter().map(|band| band[2]).max()? as u32;
        let height = bands.iter().map(|band| band[3]).max()? as u32;
        if width == 0 || height == 0 {
            return None;
        }
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 3,
        };
        let view = |name| {
            gpu.texture(
                extent,
                wgpu::TextureFormat::Rgba32Float,
                name,
                Usage::STORAGE_BINDING,
            )
            .create_view(&Default::default())
        };
        let intermediate = view("horizontal retouch grain lattice");
        let output = view("retouch grain lattice");
        self.lattice_horizontal.run(
            gpu,
            encoder,
            extent,
            &[
                entry(4, params.as_entire_binding()),
                entry(8, Resource::TextureView(&intermediate)),
            ],
        );
        self.lattice_vertical.run(
            gpu,
            encoder,
            extent,
            &[
                entry(4, params.as_entire_binding()),
                entry(7, Resource::TextureView(&intermediate)),
                entry(8, Resource::TextureView(&output)),
            ],
        );
        Some(output)
    }
}
