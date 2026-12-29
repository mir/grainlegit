//! Takes an image through all stages: adjustments, lens, negative, and a scan or a print.

use crate::darkroom;
use crate::develop::DevelopPipeline;
use crate::edit::{Adjust, Edit, Lens, LensEffects};
use crate::emulsion::{self, Emulsion};
use crate::gain::GainMap;
use crate::gpu::{
    COLOR, Gpu, Kernel, LIGHT, LINEAR, Light, entry, sample, storage, uniform, write,
};
use crate::lens::{LensLight, LensPipeline};
use crate::memo::{Memo, Recent};
use crate::mount::{self, Region};
use crate::paper;
use crate::plate::{PlateKey, PlatePipeline};
use crate::printer::Printer;
use crate::settings::{Clouds, Negative, Printing, Scan, Settings};
use crate::source::SourcePipeline;
use bytemuck::{Pod, Zeroable};
use std::cell::RefCell;
use std::convert::Infallible;
use std::path::Path;
use std::rc::Rc;
use wgpu::{BindingResource as Resource, TextureUsages as Usage};

/// Stops of a gain map that light the lens, whatever the exposure.
const FULL_HEADROOM: f32 = 16.0;

/// Where a [Reader] leaves the picture, finds the curves for it, or leaves the negative of a print.
const RGB: u32 = 10;
const CURVES: u32 = 11;
const NEGATIVE: u32 = 12;

/// How the film becomes a picture: scanned as it is, or as a negative for the darkroom.
struct Reader {
    scan: Kernel,
    negative: Kernel,
}

impl Reader {
    fn new(
        gpu: &Gpu,
        shader: &wgpu::ShaderModule,
        [scan, negative]: [&'static str; 2],
        inputs: &[(u32, wgpu::BindingType)],
    ) -> Self {
        let kernel =
            |name, outputs: &[_]| Kernel::new(gpu, shader, name, &[inputs, outputs].concat());
        Self {
            scan: kernel(scan, &[(RGB, write(COLOR)), (CURVES, storage(true))]),
            negative: kernel(negative, &[(NEGATIVE, write(LINEAR))]),
        }
    }
}

/// What an edit is rendered for: the whole frame that an image is part of, its grain, and the light
/// of that frame in the lens.
#[derive(Clone, Copy)]
struct Shot<'a> {
    edit: &'a Edit,
    frame_size: [u32; 2],
    seed: u64,
    lens_light: Option<&'a LensLight>,
}

impl Shot<'_> {
    fn edge(&self) -> u32 {
        self.frame_size[0].max(self.frame_size[1])
    }
}

/// What a density was developed from, with the size of its frame.
type DensityKey = (Negative, Adjust, Lens, [u32; 2]);
/// What a finished negative was made from: the version of its density, its grain, and the scan.
type NegativeKey = (u64, Clouds, Scan, u64);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Optics {
    axis: u32,
    quantized: u32,
    radius: u32,
    prints: u32,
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
        radius: 0,
        prints: 0,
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
    balanced: u32,
    counts: u32,
    has_mean: u32,
    draft: u32,
    fog: f32,
    row_scale: f32,
    prints: u32,
    unused: [u32; 2],
}

/// The plates of an exact render, which live.wgsl re-develops while a slider moves.
struct GrainCache {
    film: Negative,
    clouds: Clouds,
    frame_size: [u32; 2],
    seed: u64,
    /// The density of the layers that the plate was formed for.
    exposed: Light,
    formed: Light,
    mean: Option<Light>,
    /// The formed plate holds 16-bit counts instead of light.
    counts: bool,
}

impl GrainCache {
    /// Whether these settings keep every dye cloud in place, so only its density changes.
    fn covers(&self, film: &Settings, frame_size: [u32; 2], seed: u64) -> bool {
        self.frame_size == frame_size
            && self.seed == seed
            && self.clouds == film.clouds
            && self.film.negative_width == film.negative.negative_width
            && direct_scan(film)
            && !film.bypass()
    }
}

/// Whether the negative is scanned as it is, without scanner optics.
fn direct_scan(film: &Settings) -> bool {
    film.scan.scan_blur <= 0.0 && film.scan.scan_aperture <= 1.0
}

/// Whether the grain colour, strength or tone differ from the simulated negative.
fn needs_balance(film: &Settings) -> bool {
    film.clouds.grain > 1e-6
        && (film.scan.grain_colour < 1.0
            || film.scan.grain_strength != 1.0
            || film.scan.grain_tone != 0.0)
}

pub struct Image {
    pub extent: wgpu::Extent3d,
    pub origin: [u32; 2],
    pub source: wgpu::Texture,
    pub source_view: wgpu::TextureView,
    /// The sheet that the output shows, if it is larger than the image.
    pub region: Option<Region>,
    /// Whether that may reach further than it has to; see [Edit::region].
    pub roomy: bool,
    pub output: wgpu::Texture,
    pub output_view: wgpu::TextureView,
    pub gain: Option<GainMap>,
    /// The density of the negative's layers, and what it was developed for.
    density: Memo<DensityKey, Light>,
    /// The exact negative of a print. What only changes the print uses it again.
    negative: Memo<NegativeKey, Light>,
    rendered: Option<(Edit, [u32; 2], u64)>,
    grain: Option<GrainCache>,
    /// Keep the plates of exact renders for [Pipeline::encode_live].
    pub interactive: bool,
}

pub struct Pipeline {
    pub gpu: Gpu,
    plates: PlatePipeline,
    develop: DevelopPipeline,
    lens: LensPipeline,
    pub source: SourcePipeline,
    blur: Kernel,
    balance: Kernel,
    /// Reads exact grain.
    exact: Reader,
    /// Reads the grain of an earlier render for a new density, or that of a draft.
    live: Reader,
    pub printer: Printer,
    /// Stands in for the curves of a print.
    no_print: wgpu::Buffer,
    /// How to print the photo and what shows beside it.
    prints: RefCell<Recent<(u32, Printing), Option<Rc<darkroom::Print>>, 4>>,
    offsets: RefCell<Recent<OffsetsKey, Offsets, 4>>,
}

/// [black offsets](emulsion::black_offsets), by row.
type Offsets = Rc<Vec<[f32; 4]>>;
/// Whose grain it is, how much contrast that keeps, and its colour, strength and tone.
type OffsetsKey = (PlateKey, f32, [f64; 3]);

impl Image {
    /// Size of its output.
    pub fn shown(&self) -> wgpu::Extent3d {
        self.region.map_or(self.extent, Region::size)
    }

    /// The first pixel of its output in the frame.
    pub fn corner(&self) -> [i32; 2] {
        self.region
            .map_or(self.origin.map(|v| v as i32), |region| region.origin)
    }
}

/// A pixel whose colour was multiplied with its alpha, without that.
fn divided([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    let whole = |v: u8| match a {
        0 => 0,
        255 => v,
        _ => ((u32::from(v) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
    };
    [whole(r), whole(g), whole(b), a]
}

impl Pipeline {
    pub fn new(adapter: &wgpu::Adapter, compiled: Option<&Path>) -> Result<Self, String> {
        let gpu = pollster::block_on(Gpu::new(adapter, compiled))?;
        let device = &gpu.device;
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let plates = PlatePipeline::new(&gpu);
        let optics = device.create_shader_module(crate::tune::shader!("optics.wgsl"));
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
        let exact = Reader::new(
            &gpu,
            &optics,
            ["read_scan", "read_density"],
            &[
                (0, sample(false)),
                (2, params),
                (6, sample(false)),
                (7, storage(true)),
            ],
        );
        let adjust_shader = device.create_shader_module(crate::tune::shader!("adjust.wgsl"));
        let live_shader = device.create_shader_module(crate::tune::shader!("live.wgsl"));
        let develop = DevelopPipeline::new(&gpu, &adjust_shader);
        let live = Reader::new(
            &gpu,
            &live_shader,
            ["redevelop_density", "redevelop_negative"],
            &[
                (0, sample(false)),
                (1, sample(false)),
                (2, sample(false)),
                (3, sample(false)),
                (4, uniform(size_of::<Live>(), false)),
                (5, storage(true)),
            ],
        );
        let printer = Printer::new(&gpu);
        let lens = LensPipeline::new(&gpu);
        let source = SourcePipeline::new(&gpu);
        let no_print = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("no print"),
            size: 16 * paper::NODES as u64,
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
            exact,
            live,
            printer,
            no_print,
            prints: RefCell::default(),
            offsets: RefCell::default(),
            gpu,
        })
    }

    /// How to print a frame, which only the settings of the print change.
    fn darkroom(&self, edge: u32, paper: &Printing) -> Option<Rc<darkroom::Print>> {
        let mut prints = self.prints.borrow_mut();
        let made = prints.get_or_make((edge, *paper), || {
            Ok::<_, Infallible>(darkroom::print(edge, paper).map(Rc::new))
        });
        let Ok(print) = made;
        print.clone()
    }

    /// The black offsets for the `noise` of a plate, whose contrast was scaled before.
    fn offsets(
        &self,
        plate: PlateKey,
        contrast: f32,
        scan: &Scan,
        noise: &[[f32; 4]],
        row_scale: f32,
    ) -> Offsets {
        let grain = [scan.grain_colour, scan.grain_strength, scan.grain_tone];
        let mut offsets = self.offsets.borrow_mut();
        let made = offsets.get_or_make((plate, contrast, grain), || {
            let made = emulsion::black_offsets(scan, noise, row_scale);
            Ok::<_, Infallible>(Rc::new(made))
        });
        let Ok(offsets) = made;
        offsets.clone()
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

    fn output(&self, extent: wgpu::Extent3d) -> wgpu::Texture {
        self.gpu.texture(
            extent,
            COLOR,
            "final scan",
            Usage::STORAGE_BINDING | Usage::COPY_SRC | Usage::COPY_DST,
        )
    }

    /// Makes room for the sheet of an edit around an image.
    fn make_room(&self, image: &mut Image, edit: &Edit, frame_size: [u32; 2]) {
        let extent = [image.extent.width, image.extent.height];
        let region = edit.region(image.origin, extent, frame_size, image.roomy);
        if image.region == region {
            return;
        }
        image.region = region;
        image.rendered = None;
        let extent = image.shown();
        if image.output.size() != extent {
            image.output = self.output(extent);
            image.output_view = image.output.create_view(&Default::default());
        }
    }

    pub fn image(&self, source: wgpu::Texture, origin: [u32; 2]) -> Image {
        let extent = source.size();
        let output = self.output(extent);
        Image {
            extent,
            origin,
            source_view: source.create_view(&Default::default()),
            output_view: output.create_view(&Default::default()),
            source,
            region: None,
            roomy: false,
            output,
            gain: None,
            density: Memo::default(),
            negative: Memo::default(),
            rendered: None,
            grain: None,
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
        self.gpu.raise_clock(true);
        self.make_room(image, edit, frame_size);
        let shot = Shot {
            edit,
            frame_size,
            seed,
            lens_light,
        };
        let (extent, film, edge) = (image.extent, &edit.film, shot.edge());
        emulsion::padding(edge, film)?;
        if edit.needs_light() && lens_light.is_none() {
            return Err("Missing full-frame lens light".into());
        }
        if film.bypass() {
            self.encode_without_film(encoder, image, &shot);
            image.rendered = Some(render_key);
            return Ok(());
        }
        let scan_optics = film.scan.scan_blur > 0.0 || film.scan.scan_aperture > 1.0;
        let balance = needs_balance(film);
        let quantized = scan_optics || balance;
        let exposed = self.density(encoder, image, &shot);
        if self.print_again(encoder, image, &shot) {
            image.rendered = Some(render_key);
            return Ok(());
        }
        self.gpu.flush(encoder);
        let key = PlateKey::new(edge, &film.negative, &film.clouds, false);
        let plate = self.plates.get(&self.gpu, key);
        let Emulsion {
            noise, row_scale, ..
        } = &plate.info;
        let offsets = self.offsets(key, 1.0, &film.scan, noise, *row_scale);
        let offsets = self.gpu.table("black offsets", &offsets);
        let (negative, formed, mean) = self.plate(
            encoder,
            extent,
            image.origin,
            &exposed,
            edge,
            seed,
            film,
            quantized,
            balance,
        )?;
        self.gpu.mark(encoder, "grain");
        if image.interactive && direct_scan(film) {
            image.grain = Some(GrainCache {
                film: film.negative,
                clouds: film.clouds,
                frame_size,
                seed,
                exposed: exposed.clone(),
                formed,
                mean,
                counts: quantized,
            });
        }
        let scan = if scan_optics {
            self.filter(
                encoder,
                extent,
                &negative,
                &emulsion::optics(film.scan.scan_blur, film.scan.scan_aperture),
            )
        } else {
            negative
        };
        let (prints, curves) = self.curves(&film.print);
        let uniform = self.gpu.params(&Optics {
            quantized: u32::from(quantized),
            curve: emulsion::scan_curve(),
            fog: emulsion::fog(&film.negative),
            row_scale: *row_scale,
            prints,
            ..Optics::NEUTRAL
        });
        let inputs = [
            entry(0, Resource::TextureView(&scan)),
            entry(2, uniform.as_entire_binding()),
            entry(6, Resource::TextureView(&exposed)),
            entry(7, offsets.as_entire_binding()),
        ];
        let negative = self.read(encoder, image, &shot, &self.exact, &inputs, &curves, "scan");
        if let Some(negative) = negative.filter(|_| image.interactive) {
            let key = Self::negative_key(image, &shot);
            image.negative.keep(key, negative);
        }
        image.rendered = Some(render_key);
        Ok(())
    }

    /// Turns the film into the picture: a scan, or a print of the negative that it returns.
    #[allow(clippy::too_many_arguments)]
    fn read(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        shot: &Shot,
        reader: &Reader,
        inputs: &[wgpu::BindGroupEntry],
        curves: &wgpu::Buffer,
        stage: &'static str,
    ) -> Option<Light> {
        let extent = image.extent;
        let print = self.darkroom(shot.edge(), &shot.edit.film.print);
        let Some(print) = print else {
            let output = [
                entry(RGB, Resource::TextureView(&image.output_view)),
                entry(CURVES, curves.as_entire_binding()),
            ];
            let entries = [inputs, &output].concat();
            reader.scan.run(&self.gpu, encoder, extent, &entries);
            self.gpu.mark(encoder, stage);
            return None;
        };
        let negative = self.gpu.linear(extent);
        let output = [entry(NEGATIVE, Resource::TextureView(&negative))];
        let entries = [inputs, &output].concat();
        reader.negative.run(&self.gpu, encoder, extent, &entries);
        self.gpu.mark(encoder, stage);
        self.expose_paper(encoder, image, shot, &negative, &print);
        Some(negative)
    }

    fn negative_key(image: &Image, shot: &Shot) -> NegativeKey {
        let film = &shot.edit.film;
        (image.density.version(), film.clouds, film.scan, shot.seed)
    }

    /// Prints the last exact negative, if that is still the one of this edit. It has to know its
    /// [density](Self::density) already.
    fn print_again(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &mut Image,
        shot: &Shot,
    ) -> bool {
        let key = Self::negative_key(image, shot);
        let Some(negative) = image.negative.find(&key).cloned() else {
            return false;
        };
        let Some(print) = self.darkroom(shot.edge(), &shot.edit.film.print) else {
            return false;
        };
        self.expose_paper(encoder, image, shot, &negative, &print);
        true
    }

    fn expose_paper(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        shot: &Shot,
        negative: &Light,
        print: &darkroom::Print,
    ) {
        let mounting = image
            .region
            .and_then(|region| mount::mounting(shot.edit, shot.frame_size, shot.seed, region));
        let light = match &mounting {
            Some(_) => None,
            None => mount::unmoved(shot.edit, shot.frame_size, shot.seed, image.origin),
        };
        let moved = mounting
            .as_ref()
            .and_then(|mounting| mounting.shifts.as_ref());
        self.printer.print(
            &self.gpu,
            encoder,
            image.shown(),
            image.origin,
            shot.edit.mount.sheet_seed(shot.seed),
            negative,
            shot.edit.film.print.paper,
            print,
            mounting.as_ref(),
            moved.or(light.as_ref()),
            &image.output_view,
        );
        self.gpu.mark(encoder, "print");
    }

    /// Whether the controls of the print change the scan, and its curves.
    fn curves(&self, paper: &Printing) -> (u32, wgpu::Buffer) {
        paper::curves(paper).map_or_else(
            || (0, self.no_print.clone()),
            |curves| (1, self.gpu.table("print", &curves)),
        )
    }

    /// Renders an edit that leaves the film out, but perhaps not the adjustments and the lens.
    fn encode_without_film(&self, encoder: &mut wgpu::CommandEncoder, image: &Image, shot: &Shot) {
        let edit = shot.edit;
        let untouched =
            edit.adjust == Adjust::default() && edit.lens_effects() == LensEffects::default();
        if !untouched {
            let linear = self.trace(encoder, image, shot);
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
        }
        encoder.copy_texture_to_texture(
            image.source.as_image_copy(),
            image.output.as_image_copy(),
            image.extent,
        );
    }

    /// Renders an edit fast enough to follow a slider. The grain comes from the last exact render,
    /// or from a half-size draft if the edit changes the dye clouds. Returns false, without
    /// recording any work, if the edit needs the exact render, or if that is as fast because only
    /// the print changed.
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
        if cache.is_none() && (film.clouds.grain <= 1e-6 || emulsion::padding(edge, film).is_err())
        {
            return Ok(false);
        }
        let shot = Shot {
            edit,
            frame_size,
            seed,
            lens_light,
        };
        if self.prints_again(image, &shot) {
            return Ok(false);
        }
        self.gpu.raise_clock(true);
        self.make_room(image, edit, frame_size);

        let half = wgpu::Extent3d {
            width: image.extent.width.div_ceil(2),
            height: image.extent.height.div_ceil(2),
            depth_or_array_layers: 1,
        };
        self.redevelop(encoder, image, &shot, half)?;
        image.rendered = None;
        Ok(true)
    }

    /// Records a live frame; see [Self::encode_live].
    fn redevelop(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &mut Image,
        shot: &Shot,
        half: wgpu::Extent3d,
    ) -> Result<(), String> {
        let (film, edge) = (&shot.edit.film, shot.edge());
        let (frame_size, seed) = (shot.frame_size, shot.seed);
        let exposed = self.density(encoder, image, shot);
        let cache = image
            .grain
            .as_ref()
            .filter(|cache| cache.covers(film, frame_size, seed));
        if cache.is_none() {
            // The GPU can begin while the tables for new clouds are made.
            self.gpu.send(encoder);
        }
        let half_edge = edge.div_ceil(2);
        let half_key = |mean| PlateKey::new(half_edge, &film.negative, &film.clouds, mean);
        let half_plate = |mean| self.plates.get(&self.gpu, half_key(mean));
        if cache.is_none() {
            self.plates
                .prepare(&self.gpu, [half_key(false), half_key(true)]);
        }

        // The RMS of the grain by density. A draft reads it from its own plate, because a second
        // set of tables for every frame of the Size slider would take too long.
        let (plate, row_scale, noise, dye_contrast) = if cache.is_some() {
            let key = PlateKey::new(edge, &film.negative, &film.clouds, true);
            let info = &self.plates.get(&self.gpu, key).info;
            (key, info.row_scale, info.noise.clone(), 1.0)
        } else {
            let info = &half_plate(false).info;
            let contrast = emulsion::half_size_contrast(edge, film);
            let noise = info.noise.iter().map(|rms| rms.map(|rms| rms * contrast));
            (half_key(false), info.row_scale, noise.collect(), contrast)
        };
        let offsets = self.offsets(plate, dye_contrast, &film.scan, &noise, row_scale);
        let mut grain = [&noise[..], &offsets].concat();
        let (prints, curves) = self.curves(&film.print);
        let mut settings = Live {
            curve: emulsion::scan_curve(),
            grain_colour: film.scan.grain_colour as f32,
            grain_strength: film.scan.grain_strength as f32,
            grain_tone: film.scan.grain_tone as f32,
            dye_contrast,
            balanced: u32::from(needs_balance(film)),
            counts: 1,
            has_mean: 1,
            draft: 0,
            fog: emulsion::fog(&film.negative),
            row_scale,
            prints,
            unused: [0; 2],
        };
        let (before, formed, mean) = if let Some(cache) = cache {
            let plate = self.plates.get(
                &self.gpu,
                PlateKey::new(edge, &cache.film, &cache.clouds, true),
            );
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
            // Live frames already wait for the one before them. More waits would keep the CPU from
            // preparing the next one.
            self.gpu.whole.set(true);
            let draft = self.plates.expose(
                &self.gpu,
                encoder,
                half,
                image.origin.map(|value| value / 2),
                &halved,
                seed,
                true,
                &half_plate(false),
                Some(&half_plate(true)),
            );
            self.gpu.whole.set(false);
            let (formed, mean) = draft?;
            self.gpu.mark(encoder, "draft grain");
            settings.draft = 1;
            (exposed.clone(), formed, mean.expect("grain-free draft"))
        };
        let uniform = self.gpu.params(&settings);
        let grain = self.gpu.table("grain by density", &grain);
        let inputs = [
            entry(0, Resource::TextureView(&exposed)),
            entry(1, Resource::TextureView(&before)),
            entry(2, Resource::TextureView(&formed)),
            entry(3, Resource::TextureView(&mean)),
            entry(4, uniform.as_entire_binding()),
            entry(5, grain.as_entire_binding()),
        ];
        self.read(
            encoder,
            image,
            shot,
            &self.live,
            &inputs,
            &curves,
            "redevelop",
        );
        Ok(())
    }

    fn density_key(shot: &Shot) -> DensityKey {
        let edit = shot.edit;
        (edit.film.negative, edit.adjust, edit.lens, shot.frame_size)
    }

    /// Whether only the print of an image changed since its last exact render.
    fn prints_again(&self, image: &Image, shot: &Shot) -> bool {
        shot.edit.film.print.darkroom()
            && image.density.key() == Some(&Self::density_key(shot))
            && image.negative.key() == Some(&Self::negative_key(image, shot))
    }

    /// The density of the layers for an edit. Edits that only change the grain
    /// or the print reuse it.
    fn density(&self, encoder: &mut wgpu::CommandEncoder, image: &mut Image, shot: &Shot) -> Light {
        let key = Self::density_key(shot);
        if let Some(density) = image.density.find(&key) {
            return density.clone();
        }
        let film = &shot.edit.film.negative;
        let linear = self.trace(encoder, image, shot);
        let density =
            self.develop
                .develop(&self.gpu, encoder, image.extent, &linear, film, shot.edge());
        self.gpu.mark(encoder, "density");
        image.density.keep(key, density.clone());
        density
    }

    /// The light that reaches the film, after the adjustments and the lens.
    fn trace(&self, encoder: &mut wgpu::CommandEncoder, image: &Image, shot: &Shot) -> Light {
        let edit = shot.edit;
        // Film exposure restores highlights too: both controls set how much light the film gets.
        let exposure = edit.adjust.light[0] + edit.film.negative.exposure as f32;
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
        self.lens.apply(
            &self.gpu,
            encoder,
            image,
            &graded,
            shot.frame_size,
            effects,
            shot.lens_light,
            &traced,
        );
        self.gpu.mark(encoder, "lens");
        traced
    }

    /// Reads a part of an image, as it lies on black.
    #[cfg(test)]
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

    /// The same with alpha, by which the colours are not multiplied here, as files have them.
    pub fn read_rgba(
        &self,
        image: &mut Image,
        edit: &Edit,
        frame_size: [u32; 2],
        seed: u64,
        area: [u32; 4],
        lens_light: Option<&LensLight>,
    ) -> Result<Vec<u8>, String> {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder, image, edit, frame_size, seed, lens_light)?;
        self.gpu.read_texture(encoder, &image.output, area, divided)
    }

    /// Records an edit into the corner of another texture.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: wgpu::TexelCopyTextureInfo,
        image: &mut Image,
        edit: &Edit,
        frame_size: [u32; 2],
        seed: u64,
        lens_light: Option<&LensLight>,
    ) -> Result<(), String> {
        self.encode(encoder, image, edit, frame_size, seed, lens_light)?;
        // A border may be a pixel wider than the room for it, since it has whole pixels.
        let shown = image.shown();
        let room = [target.texture.width(), target.texture.height()];
        let size = wgpu::Extent3d {
            width: shown.width.min(room[0] - target.origin.x),
            height: shown.height.min(room[1] - target.origin.y),
            ..shown
        };
        encoder.copy_texture_to_texture(image.output.as_image_copy(), target, size);
        Ok(())
    }

    pub fn prepare_lens_light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        overview: &Image,
        adjust: &Adjust,
    ) -> LensLight {
        let light = self
            .develop
            .grade(&self.gpu, encoder, overview, adjust, FULL_HEADROOM);
        self.lens
            .prepare(&self.gpu, encoder, overview.extent, &light)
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
        quantize: bool,
        balance: bool,
    ) -> Result<(Light, Light, Option<Light>), String> {
        let scan = self.plates.get(
            &self.gpu,
            PlateKey::new(edge, &film.negative, &film.clouds, false),
        );
        let mean = balance.then(|| {
            self.plates.get(
                &self.gpu,
                PlateKey::new(edge, &film.negative, &film.clouds, true),
            )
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
            curve: emulsion::scan_curve(),
            grain_colour: film.scan.grain_colour as f32,
            grain_strength: film.scan.grain_strength as f32,
            grain_tone: film.scan.grain_tone as f32,
            fog: emulsion::fog(&film.negative),
            ..Optics::NEUTRAL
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
                radius: weights.len() as u32 / 2,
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
