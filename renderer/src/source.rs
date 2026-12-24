use crate::gpu::{entry, sample, uniform, write, Gpu, Kernel, COLOR};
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
pub struct PatchGrain {
    pub unit: f32,
    pub tone_mean: f32,
    pub tone_slope: f32,
    pub amplitudes: [[f32; 4]; 4],
    pub mix: [[f32; 4]; 3],
    pub normalization: [f32; 4],
}

#[derive(Clone, Copy)]
pub struct Patch<'a> {
    pub fill: &'a wgpu::Texture,
    pub detail: Option<&'a wgpu::Texture>,
    /// Left, top, right, bottom in the input bitmap's pixel grid.
    pub destination: [f32; 4],
    /// Legacy per-tone luma and chroma deviations, in byte values.
    pub noise: [f32; 4],
    pub seed: u32,
    pub grain: PatchGrain,
}

pub(crate) struct SourcePipeline {
    warp: Kernel,
    composite: Kernel,
    residual: Kernel,
    linear: wgpu::Sampler,
    lattice_horizontal: Kernel,
    lattice_vertical: Kernel,
    empty_lattice: wgpu::TextureView,
}

impl SourcePipeline {
    pub fn new(device: &wgpu::Device) -> Self {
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
            &device,
            &module,
            "lattice_horizontal",
            &[(4, patch_uniform), (8, lattice_write)],
        );
        let lattice_vertical = Kernel::new(
            &device,
            &module,
            "lattice_vertical",
            &[(4, patch_uniform), (7, lattice_read), (8, lattice_write)],
        );
        let empty_lattice = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("empty retouch grain lattice"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 3,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: Usage::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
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
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            warp,
            composite,
            residual,
            linear,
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
        matrix: Option<[f32; 9]>,
        clamp_edges: bool,
    ) -> Result<wgpu::Texture, String> {
        let extent = gpu.image_extent(size)?;
        const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        if let Some(input) = &input {
            if input.size() == extent && matrix.unwrap_or(IDENTITY) == IDENTITY {
                return Ok(input.clone());
            }
            if matrix.is_none() {
                return Err("Missing source transform".into());
            }
        }

        let output = gpu.texture(
            extent,
            COLOR,
            "prepared source",
            Usage::STORAGE_BINDING | Usage::COPY_SRC,
        );
        if let (Some(input), Some(matrix)) = (input, matrix) {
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
                    entry(2, Resource::Sampler(&self.linear)),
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
        patch: Patch<'_>,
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
            PatchGrain::default()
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
                entry(2, Resource::Sampler(&self.linear)),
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

pub(crate) fn white_balance(rgb: &[u8]) -> Result<[f32; 6], String> {
    let pixels = rgb.len() / 3;
    if pixels == 0 || rgb.len() % 3 != 0 {
        return Err("Empty white balance sample".into());
    }
    let mut average = [0.0; 3];
    for pixel in rgb.chunks_exact(3) {
        for (sum, &value) in average.iter_mut().zip(pixel) {
            let code = f64::from(value) / 255.0;
            let linear = if code <= 0.04045 {
                code / 12.92
            } else {
                ((code + 0.055) / 1.055).powf(2.4)
            };
            *sum += linear / pixels as f64;
        }
    }
    let [red, green, blue] = average;
    let neutral = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    if neutral <= 0.003 {
        return Err("Choose a brighter neutral area".into());
    }
    let color = average.map(|v| {
        let code = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (code as f32).clamp(0.0, 1.0)
    });
    let gains = average.map(|v| ((neutral / v.max(0.001)) as f32).clamp(0.35, 3.0));
    Ok([color[0], color[1], color[2], gains[0], gains[1], gains[2]])
}
