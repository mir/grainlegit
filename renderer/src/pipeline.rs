//! Takes an image through all stages: adjustments, lens, negative, print and scan.

mod legacy;

use crate::develop::DevelopPipeline;
use crate::edit::{Adjust, Edit, LensEffects};
use crate::emulsion::{self, Emulsion, PRINT_SEED_MASK};
use crate::gain::GainMap;
use crate::gpu::{COLOR, Gpu, Kernel, LIGHT, Light, entry, sample, storage, uniform, write};
use crate::lens::{LensLight, LensPipeline};
use crate::memo::Memo;
use crate::plate::{PlateKey, PlatePipeline};
use crate::settings::Settings;
use crate::source::SourcePipeline;
use bytemuck::{Pod, Zeroable};
use legacy::Legacy;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;
use wgpu::{BindingResource as Resource, TextureUsages as Usage};

/// Stops of a gain map that light the lens, whatever the exposure.
const FULL_HEADROOM: f32 = 16.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Optics {
    axis: u32,
    quantized: u32,
    print_scan: u32,
    radius: u32,
    curve: [f32; 3],
    grain_colour: f32,
    grain_strength: f32,
    grain_tone: f32,
    fog: f32,
    row_scale: f32,
}

impl Optics {
    const NEUTRAL: Self = Self {
        axis: 0,
        quantized: 0,
        print_scan: 0,
        radius: 0,
        curve: [0.0; 3],
        grain_colour: 0.0,
        grain_strength: 1.0,
        grain_tone: 0.0,
        fog: 0.0,
        row_scale: 0.0,
    };
}

// The order is shared with live.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Live {
    curve: [f32; 3],
    grain_colour: f32,
    grain_strength: f32,
    grain_tone: f32,
    dye_contrast: f32,
    saturation: f32,
    saturation_before: f32,
    balanced: u32,
    counts: u32,
    has_mean: u32,
    draft: u32,
    fog: f32,
    row_scale: f32,
    unused: [u32; 5],
}

/// The plates of an exact render, which live.wgsl re-develops while a slider moves.
struct GrainCache {
    film: Settings,
    frame_size: [u32; 2],
    seed: u64,
    /// The light that exposed the plate, or in the current film model the density of its layers.
    exposed: Light,
    formed: Light,
    mean: Option<Light>,
    /// The formed plate holds 16-bit counts instead of light.
    counts: bool,
    /// Only in the legacy film model.
    response: Option<legacy::Response>,
}

impl GrainCache {
    /// Whether these settings keep every dye cloud in place, so only its density changes.
    fn covers(&self, film: &Settings, frame_size: [u32; 2], seed: u64) -> bool {
        let clouds = |film: &Settings| {
            let layers = film.layer_size;
            (
                [film.grain, film.grain_size, film.grain_load],
                [film.coarse_fraction, film.negative_width],
                layers,
            )
        };
        self.frame_size == frame_size
            && self.seed == seed
            && self.film.film_model == film.film_model
            && clouds(&self.film) == clouds(film)
            && direct_scan(film)
            && !film.bypass()
    }
}

/// Whether the negative is scanned as it is, without a print or scanner optics.
fn direct_scan(film: &Settings) -> bool {
    film.print_medium == 0 && film.scan_blur <= 0.0 && film.scan_aperture <= 1.0
}

/// Whether the grain colour, strength or tone differ from the simulated negative.
fn needs_balance(film: &Settings) -> bool {
    film.grain > 1e-6
        && (film.grain_colour < 1.0 || film.grain_strength != 1.0 || film.grain_tone != 0.0)
}

pub struct Image {
    pub extent: wgpu::Extent3d,
    pub origin: [u32; 2],
    pub source: wgpu::Texture,
    pub source_view: wgpu::TextureView,
    pub output: wgpu::Texture,
    pub output_view: wgpu::TextureView,
    pub gain: Option<GainMap>,
    /// The density of the negative's layers, and the edit it was developed for.
    density: Memo<(Edit, [u32; 2]), Light>,
    rendered: Option<(Edit, [u32; 2], u64)>,
    negative: Memo<NegativeKey, Light>,
    grain: Option<GrainCache>,
    legacy_targets: legacy::Targets,
    /// Keep the plates of exact renders for [Pipeline::encode_live].
    pub interactive: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct NegativeKey {
    plate: PlateKey,
    adjust: Adjust,
    lens: LensEffects,
    frame_size: [u32; 2],
    seed: u64,
    exposure: f64,
    grain_colour: f64,
    grain_strength: f64,
    grain_tone: f64,
}

/// How the scan of a negative finds black: its density before the grain, and [black offsets].
///
/// [black offsets]: emulsion::black_offsets
struct Black {
    density: Light,
    offsets: wgpu::Buffer,
    row_scale: f32,
}

pub struct Pipeline {
    pub gpu: Gpu,
    plates: PlatePipeline,
    develop: DevelopPipeline,
    lens: LensPipeline,
    pub source: SourcePipeline,
    blur: Kernel,
    balance: Kernel,
    read_scan: Kernel,
    live: Kernel,
    legacy: Legacy,
    no_offsets: wgpu::Buffer,
    retouch_layers: RefCell<VecDeque<(String, wgpu::Texture)>>,
}

impl Pipeline {
    pub fn new(adapter: &wgpu::Adapter, compiled: Option<&Path>) -> Result<Self, String> {
        let gpu = pollster::block_on(Gpu::new(adapter, compiled))?;
        let device = &gpu.device;
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let plates = PlatePipeline::new(&gpu);
        let optics = device.create_shader_module(wgpu::include_wgsl!("shaders/optics.wgsl"));
        let params = uniform(size_of::<Optics>(), false);
        let blur = Kernel::new(
            &gpu,
            &optics,
            "convolve",
            &[
                (0, sample(false)),
                (2, params),
                (3, storage(true)),
                (4, write(LIGHT)),
            ],
        );
        let balance = Kernel::new(
            &gpu,
            &optics,
            "balance",
            &[
                (0, sample(false)),
                (1, sample(false)),
                (2, params),
                (4, write(LIGHT)),
            ],
        );
        let read_scan = Kernel::new(
            &gpu,
            &optics,
            "read_scan",
            &[
                (0, sample(false)),
                (2, params),
                (5, write(COLOR)),
                (6, sample(false)),
                (7, storage(true)),
            ],
        );
        let adjust_shader = device.create_shader_module(wgpu::include_wgsl!("shaders/adjust.wgsl"));
        let live_shader = device.create_shader_module(wgpu::include_wgsl!("shaders/live.wgsl"));
        let develop = DevelopPipeline::new(&gpu, &adjust_shader);
        let live_layout = [
            (0, sample(false)),
            (1, sample(false)),
            (2, sample(false)),
            (3, sample(false)),
            (4, uniform(size_of::<Live>(), false)),
            (5, storage(true)),
            (6, write(COLOR)),
        ];
        let live = Kernel::new(&gpu, &live_shader, "redevelop_density", &live_layout);
        let legacy = Legacy::new(&gpu, &adjust_shader, &live_shader, &live_layout);
        let lens = LensPipeline::new(&gpu);
        let source = SourcePipeline::new(&gpu);
        let no_offsets = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("no black offsets"),
            size: 16 * emulsion::ROWS as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        if let Some(error) = pollster::block_on(errors.pop()) {
            return Err(error.to_string());
        }
        Ok(Self {
            plates,
            develop,
            lens,
            source,
            blur,
            balance,
            read_scan,
            live,
            legacy,
            no_offsets,
            retouch_layers: RefCell::default(),
            gpu,
        })
    }

    pub fn retouch_layer(
        &self,
        name: String,
        upload: impl FnOnce() -> Result<wgpu::Texture, String>,
    ) -> Result<wgpu::Texture, String> {
        const LIMIT: u64 = 64 * 1024 * 1024;
        let bytes =
            |texture: &wgpu::Texture| u64::from(texture.width()) * u64::from(texture.height()) * 4;
        let mut layers = self.retouch_layers.borrow_mut();
        if let Some(index) = layers.iter().position(|(key, _)| *key == name) {
            let entry = layers.remove(index).expect("cached retouch layer");
            let texture = entry.1.clone();
            layers.push_front(entry);
            return Ok(texture);
        }
        let texture = upload()?;
        let item = bytes(&texture);
        if item <= LIMIT {
            let mut total = layers.iter().map(|(_, layer)| bytes(layer)).sum::<u64>() + item;
            while total > LIMIT {
                if let Some((_, layer)) = layers.pop_back() {
                    total -= bytes(&layer);
                }
            }
            layers.push_front((name, texture.clone()));
        }
        Ok(texture)
    }

    #[cfg(test)]
    pub fn upload(
        &self,
        size: [u32; 2],
        origin: [u32; 2],
        bytes_per_row: u32,
        rgba: &[u8],
    ) -> Result<Image, String> {
        Ok(self.image(self.gpu.upload_texture(size, bytes_per_row, rgba)?, origin))
    }

    pub fn image(&self, source: wgpu::Texture, origin: [u32; 2]) -> Image {
        let extent = source.size();
        let output = self.gpu.texture(
            extent,
            COLOR,
            "final scan",
            Usage::STORAGE_BINDING | Usage::COPY_SRC | Usage::COPY_DST,
        );
        Image {
            extent,
            origin,
            source_view: source.create_view(&Default::default()),
            output_view: output.create_view(&Default::default()),
            source,
            output,
            gain: None,
            density: Memo::default(),
            rendered: None,
            negative: Memo::default(),
            grain: None,
            legacy_targets: Default::default(),
            interactive: false,
        }
    }

    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &mut Image,
        edit: &Edit,
        frame_size: [u32; 2],
        seed: u64,
        lens_light: Option<&LensLight>,
    ) -> Result<(), String> {
        let render_key = (*edit, frame_size, seed);
        if image.rendered == Some(render_key) {
            return Ok(());
        }
        let (extent, film) = (image.extent, &edit.film);
        let edge = frame_size[0].max(frame_size[1]);
        emulsion::padding(edge, film)?;
        if edit.needs_light() && lens_light.is_none() {
            return Err("Missing full-frame lens light".into());
        }
        if film.bypass() {
            self.encode_without_film(encoder, image, edit, frame_size, lens_light);
            image.rendered = Some(render_key);
            return Ok(());
        }
        let key = NegativeKey {
            plate: PlateKey::new(edge, film, false, false),
            adjust: edit.adjust,
            lens: edit.lens_effects(),
            frame_size,
            seed,
            exposure: film.exposure,
            grain_colour: film.grain_colour,
            grain_strength: film.grain_strength,
            grain_tone: film.grain_tone,
        };
        let cached_negative = image.negative.find(&key).cloned();
        let mut black = None;
        let printing = film.print_medium != 0;
        let scan_optics = film.scan_blur > 0.0 || film.scan_aperture > 1.0;
        let negative_balance = needs_balance(film);
        let negative = if let Some(view) = cached_negative {
            view
        } else {
            let counts = printing || scan_optics || negative_balance;
            let exposed = if film.legacy() {
                self.legacy_light(encoder, image, edit, frame_size, lens_light)
                    .map_or_else(
                        || Rc::new(image.source_view.clone()),
                        |(_, view)| Rc::new(view),
                    )
            } else {
                let density = self.density(encoder, image, edit, frame_size, lens_light);
                self.gpu.flush(encoder);
                density
            };
            if !film.legacy() && !printing {
                let plate = self
                    .plates
                    .get(&self.gpu, PlateKey::new(edge, film, false, false));
                let Emulsion {
                    noise, row_scale, ..
                } = &plate.info;
                let offsets = emulsion::black_offsets(film, noise, *row_scale);
                black = Some(Black {
                    density: exposed.clone(),
                    offsets: self.gpu.table("black offsets", &offsets),
                    row_scale: *row_scale,
                });
            }
            let (negative, formed, mean) = self.plate(
                encoder,
                extent,
                image.origin,
                &exposed,
                edge,
                seed,
                film,
                false,
                counts,
                negative_balance,
            )?;
            self.gpu.mark(encoder, "grain");
            if image.interactive && direct_scan(film) {
                image.grain = Some(GrainCache {
                    film: *film,
                    frame_size,
                    seed,
                    exposed,
                    formed,
                    mean,
                    counts,
                    response: film.legacy().then(|| emulsion::negative_response(film)),
                });
            }
            if printing {
                image.negative.keep(key, negative.clone());
            }
            negative
        };
        let (scan, quantized) = if printing {
            let sigma = emulsion::enlarger_sigma(edge, film);
            let enlarger = if sigma > 0.0 {
                self.filter(encoder, extent, &negative, &emulsion::optics(sigma, 1.0))
            } else {
                negative
            };
            let balance = film.grain_colour < 1.0 && film.print_grain > 1e-6;
            let (print, ..) = self.plate(
                encoder,
                extent,
                image.origin,
                &enlarger,
                edge,
                seed ^ PRINT_SEED_MASK,
                film,
                true,
                scan_optics || balance,
                balance,
            )?;
            (print, scan_optics || balance)
        } else {
            (negative, scan_optics || negative_balance)
        };
        let scan = if scan_optics {
            self.filter(
                encoder,
                extent,
                &scan,
                &emulsion::optics(film.scan_blur, film.scan_aperture),
            )
        } else {
            scan
        };
        let uniform = self.gpu.params(&Optics {
            axis: 0,
            quantized: u32::from(quantized),
            print_scan: u32::from(printing),
            radius: 0,
            curve: emulsion::scan_curve(),
            grain_colour: 0.0,
            fog: if printing { 0.0 } else { emulsion::fog(film) },
            row_scale: black.as_ref().map_or(0.0, |black| black.row_scale),
            ..Optics::NEUTRAL
        });
        let (density, offsets) = black.as_ref().map_or((&scan, &self.no_offsets), |black| {
            (&black.density, &black.offsets)
        });
        self.read_scan.run(
            &self.gpu,
            encoder,
            extent,
            &[
                entry(0, Resource::TextureView(&scan)),
                entry(2, uniform.as_entire_binding()),
                entry(5, Resource::TextureView(&image.output_view)),
                entry(6, Resource::TextureView(density)),
                entry(7, offsets.as_entire_binding()),
            ],
        );
        self.gpu.mark(encoder, "scan");
        image.rendered = Some(render_key);
        Ok(())
    }

    /// Renders an edit that leaves the film out, but perhaps not the adjustments and the lens.
    fn encode_without_film(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        edit: &Edit,
        frame_size: [u32; 2],
        lens_light: Option<&LensLight>,
    ) {
        let untouched =
            edit.adjust == Adjust::default() && edit.lens_effects() == LensEffects::default();
        let source = if edit.film.legacy() {
            self.legacy_light(encoder, image, edit, frame_size, lens_light)
                .map_or_else(|| image.source.clone(), |(texture, _)| texture)
        } else if untouched {
            image.source.clone()
        } else {
            let linear = self.trace(encoder, image, edit, frame_size, lens_light);
            self.develop.encode.run(
                &self.gpu,
                encoder,
                image.extent,
                &[
                    entry(0, Resource::TextureView(&linear)),
                    entry(1, Resource::TextureView(&image.output_view)),
                ],
            );
            return;
        };
        encoder.copy_texture_to_texture(
            source.as_image_copy(),
            image.output.as_image_copy(),
            image.extent,
        );
    }

    /// Renders an edit fast enough to follow a slider. The grain comes from the last exact render,
    /// or from a half-size draft if the edit changes the dye clouds. Returns false, without
    /// recording any work, if the edit needs the exact render.
    pub fn encode_live(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &mut Image,
        edit: &Edit,
        frame_size: [u32; 2],
        seed: u64,
        lens_light: Option<&LensLight>,
    ) -> Result<bool, String> {
        if image.rendered == Some((*edit, frame_size, seed)) {
            return Ok(false);
        }
        let film = &edit.film;
        let edge = frame_size[0].max(frame_size[1]);
        if !image.interactive
            || !direct_scan(film)
            || film.bypass()
            || (edit.needs_light() && lens_light.is_none())
        {
            return Ok(false);
        }
        let cache = image
            .grain
            .as_ref()
            .filter(|cache| cache.covers(film, frame_size, seed));
        if cache.is_none() && (film.grain <= 1e-6 || emulsion::padding(edge, film).is_err()) {
            return Ok(false);
        }

        let half = wgpu::Extent3d {
            width: image.extent.width.div_ceil(2),
            height: image.extent.height.div_ceil(2),
            depth_or_array_layers: 1,
        };
        if film.legacy() {
            self.legacy_live(encoder, image, edit, frame_size, seed, lens_light, half)?;
        } else {
            self.redevelop(encoder, image, edit, frame_size, seed, lens_light, half)?;
        }
        self.gpu.mark(encoder, "redevelop");
        image.rendered = None;
        Ok(true)
    }

    /// Records a live frame of the current film model; see [Self::encode_live].
    #[allow(clippy::too_many_arguments)]
    fn redevelop(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &mut Image,
        edit: &Edit,
        frame_size: [u32; 2],
        seed: u64,
        lens_light: Option<&LensLight>,
        half: wgpu::Extent3d,
    ) -> Result<(), String> {
        let film = &edit.film;
        let edge = frame_size[0].max(frame_size[1]);
        let extent = image.extent;
        let exposed = self.density(encoder, image, edit, frame_size, lens_light);
        let cache = image
            .grain
            .as_ref()
            .filter(|cache| cache.covers(film, frame_size, seed));
        let half_edge = edge.div_ceil(2);
        let half_plate = |mean| {
            self.plates
                .get(&self.gpu, PlateKey::new(half_edge, film, false, mean))
        };

        // The RMS of the grain by density. A draft reads it from its own plate, because a second
        // set of tables for every frame of the Size slider would take too long.
        let (row_scale, noise, dye_contrast) = if cache.is_some() {
            let info = &self
                .plates
                .get(&self.gpu, PlateKey::new(edge, film, false, true))
                .info;
            (info.row_scale, info.noise.clone(), 1.0)
        } else {
            let info = &half_plate(false).info;
            let contrast = emulsion::half_size_contrast(edge, film);
            let noise = info.noise.iter().map(|rms| rms.map(|rms| rms * contrast));
            (info.row_scale, noise.collect(), contrast)
        };
        let offsets = emulsion::black_offsets(film, &noise, row_scale);
        let mut grain = [noise, offsets].concat();
        let mut settings = Live {
            curve: emulsion::scan_curve(),
            grain_colour: film.grain_colour as f32,
            grain_strength: film.grain_strength as f32,
            grain_tone: film.grain_tone as f32,
            dye_contrast,
            saturation: 1.0,
            saturation_before: 1.0,
            balanced: u32::from(needs_balance(film)),
            counts: 1,
            has_mean: 1,
            draft: 0,
            fog: emulsion::fog(film),
            row_scale,
            unused: [0; 5],
        };
        let (before, formed, mean) = if let Some(cache) = cache {
            let plate = self
                .plates
                .get(&self.gpu, PlateKey::new(edge, &cache.film, false, true));
            grain.extend(&plate.info.noise);
            settings.counts = u32::from(cache.counts);
            settings.has_mean = u32::from(cache.mean.is_some());
            let mean = cache.mean.as_ref().unwrap_or(&cache.formed);
            (cache.exposed.clone(), cache.formed.clone(), mean.clone())
        } else {
            grain.extend_from_within(..emulsion::ROWS);
            let halved = self.gpu.linear(half);
            self.develop.halve.run(
                &self.gpu,
                encoder,
                half,
                &[
                    entry(0, Resource::TextureView(&exposed)),
                    entry(1, Resource::TextureView(&halved)),
                ],
            );
            let (formed, mean) = self.plates.expose(
                &self.gpu,
                encoder,
                half,
                image.origin.map(|value| value / 2),
                &halved,
                seed,
                true,
                &half_plate(false),
                Some(&half_plate(true)),
            )?;
            self.gpu.mark(encoder, "draft grain");
            settings.draft = 1;
            (exposed.clone(), formed, mean.expect("grain-free draft"))
        };
        let uniform = self.gpu.params(&settings);
        let grain = self.gpu.table("grain by density", &grain);
        self.live.run(
            &self.gpu,
            encoder,
            extent,
            &[
                entry(0, Resource::TextureView(&exposed)),
                entry(1, Resource::TextureView(&before)),
                entry(2, Resource::TextureView(&formed)),
                entry(3, Resource::TextureView(&mean)),
                entry(4, uniform.as_entire_binding()),
                entry(5, grain.as_entire_binding()),
                entry(6, Resource::TextureView(&image.output_view)),
            ],
        );
        Ok(())
    }

    /// The density of the layers for an edit in the current model. Edits that only change the grain
    /// reuse it.
    fn density(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &mut Image,
        edit: &Edit,
        frame_size: [u32; 2],
        lens_light: Option<&LensLight>,
    ) -> Light {
        let ungrained = Settings::default();
        let key = Edit {
            film: Settings {
                grain: ungrained.grain,
                grain_size: ungrained.grain_size,
                grain_load: ungrained.grain_load,
                coarse_fraction: ungrained.coarse_fraction,
                layer_size: ungrained.layer_size,
                grain_colour: ungrained.grain_colour,
                grain_strength: ungrained.grain_strength,
                grain_tone: ungrained.grain_tone,
                ..edit.film
            },
            ..*edit
        };
        let key = (key, frame_size);
        if let Some(density) = image.density.find(&key) {
            return density.clone();
        }
        let edge = frame_size[0].max(frame_size[1]);
        let linear = self.trace(encoder, image, edit, frame_size, lens_light);
        let density =
            self.develop
                .develop(&self.gpu, encoder, image.extent, &linear, &edit.film, edge);
        self.gpu.mark(encoder, "density");
        image.density.keep(key, density.clone());
        density
    }

    /// The light that reaches the film in the current model, after the adjustments and the lens.
    fn trace(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        edit: &Edit,
        frame_size: [u32; 2],
        lens_light: Option<&LensLight>,
    ) -> Light {
        // Film exposure restores highlights too: both controls set how much light the film gets.
        let exposure = edit.adjust.light[0] + edit.film.exposure as f32;
        let graded = self.develop.grade(
            &self.gpu,
            encoder,
            image,
            &edit.adjust,
            (-exposure).max(0.0),
        );
        self.gpu.mark(encoder, "adjust");
        let effects = edit.lens_effects();
        if effects == LensEffects::default() {
            return graded;
        }
        let traced = self.gpu.linear(image.extent);
        self.lens.apply_linear(
            &self.gpu, encoder, image, &graded, frame_size, effects, lens_light, &traced,
        );
        self.gpu.mark(encoder, "lens");
        traced
    }

    pub fn read_rgb(
        &self,
        image: &mut Image,
        edit: &Edit,
        frame_size: [u32; 2],
        seed: u64,
        [left, top, width, height]: [u32; 4],
        lens_light: Option<&LensLight>,
    ) -> Result<Vec<u8>, String> {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder, image, edit, frame_size, seed, lens_light)?;
        self.gpu
            .read_rgb_texture(encoder, &image.output, [left, top, width, height])
    }

    /// Renders an edit into the corner of another texture, and waits for the GPU.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to(
        &self,
        target: wgpu::TexelCopyTextureInfo,
        image: &mut Image,
        edit: &Edit,
        frame_size: [u32; 2],
        seed: u64,
        lens_light: Option<&LensLight>,
    ) -> Result<(), String> {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder, image, edit, frame_size, seed, lens_light)?;
        encoder.copy_texture_to_texture(image.output.as_image_copy(), target, image.extent);
        self.gpu.finish(encoder)
    }

    pub fn read_grain_residual(
        &self,
        image: &mut Image,
        edit: &Edit,
        frame: [u32; 2],
        seed: u64,
        [left, top, width, height]: [u32; 4],
    ) -> Result<Vec<u8>, String> {
        if left.saturating_add(width) > image.extent.width
            || top.saturating_add(height) > image.extent.height
        {
            return Err("Invalid baked grain crop".into());
        }
        let mut clean = self.image(image.source.clone(), image.origin);
        clean.gain = image.gain.clone();
        let mut without_grain = *edit;
        without_grain.film.grain = 0.0;
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder, image, edit, frame, seed, None)?;
        self.encode(&mut encoder, &mut clean, &without_grain, frame, seed, None)?;
        let residual = self.source.grain_residual(
            &self.gpu,
            &mut encoder,
            &image.output_view,
            &clean.output_view,
            [left, top, width, height],
        )?;
        self.gpu
            .read_rgb_texture(encoder, &residual, [0, 0, width, height])
    }

    pub fn prepare_lens_light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        overview: &Image,
        adjust: &Adjust,
        film_model: u32,
    ) -> LensLight {
        if film_model < 2 {
            return self.legacy_lens_light(encoder, overview, adjust);
        }
        let light = self
            .develop
            .grade(&self.gpu, encoder, overview, adjust, FULL_HEADROOM);
        self.lens
            .prepare(&self.gpu, encoder, overview.extent, &light, true)
    }

    /// Exposes a plate. Returns the light it transmits after the grain balance, the formed plate
    /// before it, and the grain-free plate if there was a balance.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn plate(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        origin: [u32; 2],
        input: &wgpu::TextureView,
        edge: u32,
        seed: u64,
        film: &Settings,
        print: bool,
        quantize: bool,
        balance: bool,
    ) -> Result<(Light, Light, Option<Light>), String> {
        let scan = self
            .plates
            .get(&self.gpu, PlateKey::new(edge, film, print, false));
        let mean = balance.then(|| {
            self.plates
                .get(&self.gpu, PlateKey::new(edge, film, print, true))
        });
        let (formed, reference) = self.plates.expose(
            &self.gpu,
            encoder,
            extent,
            origin,
            input,
            seed,
            quantize,
            &scan,
            mean.as_deref(),
        )?;
        let Some(reference) = reference else {
            return Ok((formed.clone(), formed, None));
        };
        let result = self.gpu.light(extent);
        let uniform = self.gpu.params(&Optics {
            axis: 0,
            quantized: 0,
            print_scan: 0,
            radius: 0,
            curve: emulsion::scan_curve(),
            grain_colour: film.grain_colour as f32,
            grain_strength: if print {
                1.0
            } else {
                film.grain_strength as f32
            },
            grain_tone: if print { 0.0 } else { film.grain_tone as f32 },
            fog: if print { 0.0 } else { emulsion::fog(film) },
            row_scale: 0.0,
        });
        self.balance.run(
            &self.gpu,
            encoder,
            extent,
            &[
                entry(0, Resource::TextureView(&formed)),
                entry(1, Resource::TextureView(&reference)),
                entry(2, uniform.as_entire_binding()),
                entry(4, Resource::TextureView(&result)),
            ],
        );
        Ok((result, formed, Some(reference)))
    }

    fn filter(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        input: &Light,
        weights: &[f32],
    ) -> Light {
        let weights_buffer = self.gpu.buffer(
            "optical weights",
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(weights),
        );
        let horizontal = self.gpu.light(extent);
        let result = self.gpu.light(extent);
        for (axis, from, to) in [(0, input, &horizontal), (1, &horizontal, &result)] {
            let uniform = self.gpu.params(&Optics {
                axis,
                quantized: 0,
                print_scan: 0,
                radius: weights.len() as u32 / 2,
                curve: [0.0; 3],
                grain_colour: 0.0,
                ..Optics::NEUTRAL
            });
            self.blur.run(
                &self.gpu,
                encoder,
                extent,
                &[
                    entry(0, Resource::TextureView(from)),
                    entry(2, uniform.as_entire_binding()),
                    entry(3, weights_buffer.as_entire_binding()),
                    entry(4, Resource::TextureView(to)),
                ],
            );
        }
        result
    }
}
