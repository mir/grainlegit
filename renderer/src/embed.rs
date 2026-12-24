//! The film preview for the Rust app, which draws its UI on the same GPU device.

use crate::edit::Edit;
use crate::gain::GainMap;
use crate::gpu::{wait_for, Gpu, Image, INTERRUPT, INTERRUPTED, SUBMIT_FAILED};
use crate::lens::LensLight;
use crate::preview::{Frame, Photo, Presenter};
use crate::source;
use std::sync::atomic::Ordering;
use std::sync::Arc;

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

/// Grain size that makes the grain visible with a whole photo of `size` on screen.
pub fn auto_grain_size([width, height]: [u32; 2], edit: &Edit) -> f64 {
    crate::emulsion::auto_grain_size(width, height, &edit.film)
}

/// The sRGB mean of an area, and the gains that make it neutral. Takes RGB pixels.
pub fn white_balance(rgb: &[u8]) -> Result<[f32; 6], String> {
    crate::source::white_balance(rgb)
}

/// RGBA pixels to resample: `matrix` maps the result's pixels to theirs, by rows.
#[derive(Clone, Copy)]
pub struct Pixels<'a> {
    pub extent: [u32; 2],
    pub rgba: &'a [u8],
    /// The part of the photo that they show: left, top, right and bottom.
    pub region: [u32; 4],
    /// What was removed from the photo, the oldest first.
    pub patches: &'a [Patch],
}

/// Premultiplied RGBA pixels, which the GPU keeps by their name.
pub struct Layer {
    pub name: String,
    pub extent: [u32; 2],
    pub rgba: Vec<u8>,
}

/// Covers a removed object.
#[derive(Clone)]
pub struct Patch {
    /// The covered part of the photo: left, top, right and bottom.
    pub bounds: [u32; 4],
    pub fill: Arc<Layer>,
    /// An offset-128 difference to add where the photo is seen large enough.
    pub detail: Option<Arc<Layer>>,
    pub seed: u32,
    /// White noise of patches from 0.9: shadows, midtones, highlights and chroma.
    pub noise: [f32; 4],
    pub grain: Option<Grain>,
}

/// Grain to add over a patch, in byte values, as [refine] measures it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grain {
    /// Photo pixels per pixel of the finest grain.
    pub unit: f32,
    /// By size, then channel, for a patch without its detail layer.
    pub plain: [f32; 12],
    /// The same with the detail layer.
    pub detailed: [f32; 12],
    /// The lower triangle of the Cholesky factor of the channels' correlation.
    pub mix: [f32; 6],
    pub tone_mean: f32,
    pub tone_slope: f32,
}

impl Patch {
    fn seen<'a>(
        &self,
        pixels: &Pixels,
        fill: &'a wgpu::Texture,
        detail: Option<&'a wgpu::Texture>,
    ) -> source::Patch<'a> {
        let scale = pixels.scale();
        let [left, top, right, bottom] = self.bounds;
        let place = |value: u32, axis: usize| {
            (f64::from(value) - f64::from(pixels.region[axis])) as f32 * scale[axis]
        };
        let amplitudes = self.grain.map(|grain| {
            let amplitudes = if detail.is_some() {
                grain.detailed
            } else {
                grain.plain
            };
            (grain, amplitudes)
        });
        let grain = match amplitudes {
            Some((grain, amplitudes)) if amplitudes.iter().any(|&v| v >= 0.05) => {
                let [r, gr, gg, br, bg, bb] = grain.mix;
                source::PatchGrain {
                    unit: grain.unit,
                    tone_mean: grain.tone_mean,
                    tone_slope: grain.tone_slope,
                    amplitudes: std::array::from_fn(|band| {
                        let [r, g, b] = std::array::from_fn(|c| amplitudes[3 * band + c]);
                        [r, g, b, 0.0]
                    }),
                    mix: [[r, 0.0, 0.0, 0.0], [gr, gg, 0.0, 0.0], [br, bg, bb, 0.0]],
                    normalization: crate::detail::normalization(),
                }
            }
            _ => source::PatchGrain {
                normalization: [1.0; 4],
                ..Default::default()
            },
        };
        let noise = self.grain.is_none() && self.noise.iter().any(|&v| v >= 0.4);
        source::Patch {
            fill,
            detail,
            destination: [
                place(left, 0),
                place(top, 1),
                place(right, 0),
                place(bottom, 1),
            ],
            noise: if noise { self.noise } else { [0.0; 4] },
            seed: self.seed,
            grain,
        }
    }
}

impl Pixels<'_> {
    /// Pixels per pixel of the photo.
    fn scale(&self) -> [f32; 2] {
        [0, 1].map(|i| self.extent[i] as f32 / (self.region[i + 2] - self.region[i]) as f32)
    }
}

/// A square around a removed object, its fill, and what to measure for [refine].
pub struct Gap<'a> {
    /// RGB of the surroundings, 512 `n` pixels wide and high.
    pub context: &'a [u8],
    pub n: usize,
    /// RGB of the fill, 512 pixels wide and high like the two below.
    pub fill: &'a [u8],
    pub hole: &'a [bool],
    pub alpha: &'a [f32],
    /// The first and last column and row where `alpha` is not zero: left, top, right, bottom.
    pub bounds: [usize; 4],
    /// Photo pixels per pixel of `context`.
    pub unit: f32,
    pub seed: i32,
}

/// Finds detail in the surroundings that suits a fill, as RGBA pixels of [Patch::detail], and the
/// grain that it lacks.
pub fn refine(gap: &Gap) -> Result<(Option<Vec<u8>>, Option<Grain>), String> {
    let pack = |rgb: &[u8]| -> Vec<i32> {
        rgb.chunks_exact(3)
            .map(|p| i32::from_be_bytes([255, p[0], p[1], p[2]]))
            .collect()
    };
    let hole: Vec<_> = gap.hole.iter().map(|&hole| u8::from(hole)).collect();
    let refined = crate::detail::refine(
        &pack(gap.context),
        &pack(gap.fill),
        &hole,
        gap.alpha,
        gap.bounds,
        gap.n,
        gap.unit,
        gap.seed,
    )?;
    let detail = refined.detail.map(|pixels| {
        let unpack = |pixel: i32| {
            let [_, r, g, b] = pixel.to_be_bytes();
            [r, g, b, 255]
        };
        pixels.into_iter().flat_map(unpack).collect()
    });
    let grain = refined.grain.map(|values| Grain {
        unit: values[0],
        plain: std::array::from_fn(|i| values[1 + i]),
        detailed: std::array::from_fn(|i| values[13 + i]),
        mix: std::array::from_fn(|i| values[25 + i]),
        tone_mean: values[31],
        tone_slope: values[32],
    });
    Ok((detail, grain))
}

/// How much brighter than its pixels each part of an HDR photo is, over the whole upright photo.
pub struct Gain<'a> {
    pub extent: [u32; 2],
    pub rgba: &'a [u8],
    /// The lowest gain, the highest gain and the gamma of each channel, as in Android's Gainmap.
    pub ratios: [f32; 9],
    /// Size of the photo.
    pub photo: [u32; 2],
}

#[derive(Clone)]
struct StoredGain {
    map: wgpu::Texture,
    ratios: [f32; 9],
    photo: [u32; 2],
}

impl StoredGain {
    /// The map over an image, given what turns the image's pixels into those of `region`.
    fn place(
        &self,
        matrix: [f32; 9],
        extent: [u32; 2],
        region: [u32; 4],
    ) -> Result<GainMap, String> {
        let map = [self.map.width(), self.map.height()];
        let mut to_map = matrix;
        for axis in 0..2 {
            let step = (region[axis + 2] - region[axis]) as f32 / extent[axis] as f32;
            let scale = map[axis] as f32 / self.photo[axis] as f32;
            for column in 0..3 {
                let place =
                    matrix[3 * axis + column] * step + region[axis] as f32 * matrix[6 + column];
                to_map[3 * axis + column] = place * scale;
            }
        }
        GainMap::new(&self.map, to_map, self.ratios)
    }
}

/// A part of an edited frame in full size, for [Film::tile].
pub struct Tile<'a> {
    /// Nothing where the frame reaches past the photo.
    pub pixels: Option<Pixels<'a>>,
    /// Left, top, width and height of the pixels to read.
    pub area: [u32; 4],
    /// The same for the pixels to develop, which reach further by [Edit::padding].
    pub outer: [u32; 4],
    /// From pixels of `outer` to `pixels`.
    pub matrix: [f32; 9],
}

/// What every tile of an export has in common.
pub struct Export {
    edit: Edit,
    size: [u32; 2],
    seed: u64,
    gain: Option<StoredGain>,
    light: Option<LensLight>,
    patches: Arc<Vec<Patch>>,
}

impl Export {
    /// What was removed from the photo, for the pixels of each [Tile].
    pub fn patches(&self) -> &[Patch] {
        &self.patches
    }
}

pub enum Developed {
    Exact(Option<wgpu::BindGroup>),
    /// The grain is approximate, so an exact render should follow once the edit settles.
    Live(Option<wgpu::BindGroup>),
    /// [interrupt] stopped an exact render.
    Stopped,
}

/// Called from any thread. Stops an exact render at its next stage, or allows the next one to run.
pub fn interrupt(stop: bool) {
    INTERRUPT.store(stop, Ordering::SeqCst);
}

/// A photo's preview.
struct Base {
    texture: wgpu::Texture,
    /// The part of the photo that it shows.
    region: [u32; 4],
    gain: Option<StoredGain>,
    seed: u64,
}

pub struct Film {
    gpu: Gpu,
    presenter: Presenter,
    base: Option<Base>,
    photo: Option<Photo>,
}

impl Film {
    /// Opens the GPU, with control over its clock where the driver has it. `format` is that of
    /// the target of [Self::draw].
    pub fn new(adapter: &wgpu::Adapter, format: wgpu::TextureFormat) -> Result<Self, String> {
        let gpu = pollster::block_on(Gpu::new(adapter))?;
        let presenter = Presenter::new(&gpu, format);
        Ok(Self {
            gpu,
            presenter,
            base: None,
            photo: None,
        })
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.gpu.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.gpu.queue
    }

    /// Uploads an oriented sRGB photo, which [Self::frame] then crops.
    pub fn open(&mut self, pixels: Pixels, gain: Option<Gain>, seed: u64) -> Result<(), String> {
        self.photo = None;
        self.base = Some(self.base(&pixels, gain, seed)?);
        Ok(())
    }

    fn base(&self, pixels: &Pixels, gain: Option<Gain>, seed: u64) -> Result<Base, String> {
        let gain = gain
            .map(|gain| {
                Ok::<_, String>(StoredGain {
                    map: self
                        .gpu
                        .upload_texture(gain.extent, gain.extent[0] * 4, gain.rgba)?,
                    ratios: gain.ratios,
                    photo: gain.photo,
                })
            })
            .transpose()?;
        Ok(Base {
            texture: self.upload(pixels)?,
            region: pixels.region,
            gain,
            seed,
        })
    }

    /// Uploads pixels and draws their patches.
    fn upload(&self, pixels: &Pixels) -> Result<wgpu::Texture, String> {
        let gpu = &self.gpu;
        let texture = gpu.upload_texture(pixels.extent, pixels.extent[0] * 4, pixels.rgba)?;
        let scale = pixels.scale();
        let [left, top, right, bottom] = pixels.region;
        let grid = [left as f32, top as f32, 1.0 / scale[0], 1.0 / scale[1]];
        let layer = |layer: &Layer| {
            gpu.retouch_layer(layer.name.clone(), || {
                gpu.upload_texture(layer.extent, layer.extent[0] * 4, &layer.rgba)
            })
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        for patch in pixels.patches {
            let [l, t, r, b] = patch.bounds;
            if l >= right || t >= bottom || r <= left || b <= top {
                continue;
            }
            let fill = layer(&patch.fill)?;
            // Seen smaller than this, the detail would only flicker.
            let shown =
                |detail: &&Arc<Layer>| scale[0] * (r - l) as f32 >= 0.5 * detail.extent[0] as f32;
            let detail = patch.detail.as_ref().filter(shown);
            let detail = detail.map(|detail| layer(detail)).transpose()?;
            let seen = patch.seen(pixels, &fill, detail.as_ref());
            gpu.source
                .composite(gpu, &mut encoder, &texture, grid, seen)?;
        }
        gpu.queue.submit([encoder.finish()]);
        Ok(texture)
    }

    /// Resamples pixels with their patches, as RGB.
    pub fn source(
        &self,
        pixels: &Pixels,
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<Vec<u8>, String> {
        let base = Some(self.upload(pixels)?);
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let (gpu, matrix) = (&self.gpu, Some(matrix));
        let texture = gpu
            .source
            .warp(gpu, &mut encoder, base, extent, matrix, false)?;
        gpu.read_rgb_texture(encoder, &texture, [0, 0, extent[0], extent[1]])
    }

    /// The offset-128 difference that the grain of `edit` makes to a tile of a frame of this
    /// size. Pixels past the edge repeat it.
    pub fn residual(
        &self,
        edit: &Edit,
        size: [u32; 2],
        seed: u64,
        tile: &Tile,
    ) -> Result<Vec<u8>, String> {
        let base = self.upload(tile.pixels.as_ref().ok_or("No pixels")?)?;
        let [outer_left, outer_top, width, height] = tile.outer;
        let (gpu, matrix) = (&self.gpu, Some(tile.matrix));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let extent = [width, height];
        let texture = gpu
            .source
            .warp(gpu, &mut encoder, Some(base), extent, matrix, true)?;
        gpu.queue.submit([encoder.finish()]);
        let mut image = gpu.image(texture, [outer_left, outer_top]);
        let [left, top, width, height] = tile.area;
        let area = [left - outer_left, top - outer_top, width, height];
        gpu.read_grain_residual(&mut image, edit, size, seed, area)
    }

    fn warp(
        &self,
        base: &Base,
        extent: [u32; 2],
        matrix: [f32; 9],
        origin: [u32; 2],
    ) -> Result<Image, String> {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let texture = self.gpu.source.warp(
            &self.gpu,
            &mut encoder,
            Some(base.texture.clone()),
            extent,
            Some(matrix),
            false,
        )?;
        self.gpu.queue.submit([encoder.finish()]);
        let mut image = self.gpu.image(texture, origin);
        image.interactive = true;
        if let Some(gain) = &base.gain {
            let size = [base.texture.width(), base.texture.height()];
            image.gain = Some(gain.place(matrix, size, base.region)?);
        }
        Ok(image)
    }

    /// Prepares the edited frame, `size` pixels large, from the open photo. The preview has
    /// `extent` pixels, which `matrix` maps to those given to [Self::open].
    pub fn frame(
        &mut self,
        size: [u32; 2],
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<(), String> {
        self.photo = None;
        let base = self.base.as_ref().ok_or("No photo is open")?;
        self.photo = Some(Photo {
            size,
            seed: base.seed,
            fit: self.warp(base, extent, matrix, [0, 0])?,
            detail: None,
            lens_light: None,
        });
        Ok(())
    }

    /// Adds the part of the frame at `origin` in full size, for a view at that size.
    pub fn detail(
        &mut self,
        pixels: Pixels,
        origin: [u32; 2],
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<(), String> {
        if let Some(photo) = &mut self.photo {
            photo.detail = None;
        }
        let gain = self.base.as_ref().and_then(|base| base.gain.clone());
        let base = Base {
            texture: self.upload(&pixels)?,
            region: pixels.region,
            gain,
            seed: 0,
        };
        let image = self.warp(&base, extent, matrix, origin)?;
        if let Some(photo) = &mut self.photo {
            photo.detail = Some(image);
        }
        Ok(())
    }

    /// Renders the whole frame with another edit, as RGB pixels. `matrix` is as for [Self::frame].
    pub fn thumbnail(
        &self,
        edit: &Edit,
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<Vec<u8>, String> {
        self.whole(
            self.base.as_ref().ok_or("No photo is open")?,
            edit,
            extent,
            matrix,
        )
    }

    /// Renders a photo that is not open like [Self::frame] and [Self::develop] would.
    pub fn page(
        &self,
        pixels: Pixels,
        gain: Option<Gain>,
        seed: u64,
        edit: &Edit,
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<Vec<u8>, String> {
        self.whole(&self.base(&pixels, gain, seed)?, edit, extent, matrix)
    }

    fn whole(
        &self,
        base: &Base,
        edit: &Edit,
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<Vec<u8>, String> {
        let mut image = self.warp(base, extent, matrix, [0, 0])?;
        let light = self.light(&image, edit);
        let [width, height] = extent;
        self.gpu.read_rgb(
            &mut image,
            edit,
            extent,
            base.seed,
            [0, 0, width, height],
            light.as_ref(),
        )
    }

    fn light(&self, frame: &Image, edit: &Edit) -> Option<LensLight> {
        edit.needs_light().then(|| {
            let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
            let light = self.gpu.prepare_lens_light(
                &mut encoder,
                frame,
                &edit.adjust,
                edit.film.film_model,
            );
            self.gpu.queue.submit([encoder.finish()]);
            light
        })
    }

    /// Starts an export of the open photo, with the arguments of [Self::frame]. Another photo may
    /// open before it ends. `patches` are those that it opened with.
    pub fn export(
        &self,
        edit: Edit,
        size: [u32; 2],
        extent: [u32; 2],
        matrix: [f32; 9],
        patches: Arc<Vec<Patch>>,
    ) -> Result<Export, String> {
        let base = self.base.as_ref().ok_or("No photo is open")?;
        Ok(Export {
            edit,
            size,
            seed: base.seed,
            gain: base.gain.clone(),
            light: self.light(&self.warp(base, extent, matrix, [0, 0])?, &edit),
            patches,
        })
    }

    /// Renders a part of an export as RGB pixels.
    pub fn tile(&self, export: &Export, tile: &Tile) -> Result<Vec<u8>, String> {
        let base = tile
            .pixels
            .as_ref()
            .map(|pixels| self.upload(pixels))
            .transpose()?;
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        let [outer_left, outer_top, outer_width, outer_height] = tile.outer;
        let texture = self.gpu.source.warp(
            &self.gpu,
            &mut encoder,
            base,
            [outer_width, outer_height],
            Some(tile.matrix),
            false,
        )?;
        self.gpu.queue.submit([encoder.finish()]);
        let mut image = self.gpu.image(texture, [outer_left, outer_top]);
        if let (Some(gain), Some(pixels)) = (&export.gain, &tile.pixels) {
            image.gain = Some(gain.place(tile.matrix, pixels.extent, pixels.region)?);
        }
        let [left, top, width, height] = tile.area;
        self.gpu.read_rgb(
            &mut image,
            &export.edit,
            export.size,
            export.seed,
            [left - outer_left, top - outer_top, width, height],
            export.light.as_ref(),
        )
    }

    /// Develops the photo and waits for the GPU. A live render follows a moving slider.
    pub fn develop(&mut self, edit: Edit, view: &View, live: bool) -> Result<Developed, String> {
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("film"),
            });
        self.gpu.interruptible.set(!live);
        let prepared = self.presenter.prepare(
            &self.gpu,
            &mut encoder,
            view.viewport,
            self.photo.as_mut(),
            &Frame {
                edit,
                compare: view.compare,
                center: view.center,
                scale: view.scale,
                use_detail: view.scale == 1.0,
                preview_to_source: view.warp,
                live,
            },
        );
        self.gpu.interruptible.set(false);
        let prepared = match prepared {
            Err(error) if error == INTERRUPTED => return Ok(Developed::Stopped),
            prepared => prepared?,
        };
        let submission = self
            .gpu
            .queue
            .submit([encoder.finish()])
            .ok_or(SUBMIT_FAILED)?;
        self.gpu
            .device
            .poll(wait_for(submission))
            .map_err(|error| format!("GPU completion failed {error:?}"))?;
        Ok(if prepared.live {
            Developed::Live(prepared.bindings)
        } else {
            Developed::Exact(prepared.bindings)
        })
    }

    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        photo: Option<&wgpu::BindGroup>,
    ) {
        self.presenter.draw(encoder, target, photo);
    }

    /// Holds the GPU's top clock while a slider moves, where the GPU supports it.
    pub fn raise_clock(&self, _raised: bool) {
        #[cfg(target_os = "android")]
        self.gpu.raise_clock(_raised);
    }

    pub fn has_clock(&self) -> bool {
        #[cfg(target_os = "android")]
        return self.gpu.has_clock();
        #[cfg(not(target_os = "android"))]
        false
    }
}
