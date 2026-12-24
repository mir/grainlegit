use crate::edit::{Adjust, Edit, LensEffects};
use crate::emulsion::{self, Emulsion, PRINT_SEED_MASK};
use crate::gain::{GainMap, GainUniform};
use crate::lens::{LensLight, LensPipeline};
use crate::source::SourcePipeline;
use bytemuck::{Pod, Zeroable};
use grainlegit::Settings;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use wgpu::util::DeviceExt;
use wgpu::{BindingResource as Resource, TextureFormat, TextureUsages as Usage};

pub(crate) const COLOR: TextureFormat = TextureFormat::Rgba8Unorm;
const LIGHT: TextureFormat = TextureFormat::Rgba32Float;
/// Linear light before the film, and the density of its layers.
pub(crate) const LINEAR: TextureFormat = TextureFormat::Rgba16Float;
/// Stops of a gain map that light the lens, whatever the exposure.
const FULL_HEADROOM: f32 = 16.0;
/// How much memory plates that are waiting for reuse may hold.
const SPARE_LIGHT_BYTES: u64 = 192 * 1024 * 1024;
const SCRATCH_BYTES: u64 = 32 * 1024 * 1024;
/// Limits how long one stage holds the GPU.
const BAND_ROWS: u32 = 128;

/// Set from any thread to abandon an interruptible render at its next stage.
pub static INTERRUPT: AtomicBool = AtomicBool::new(false);
/// The error of a render abandoned through [INTERRUPT].
pub const INTERRUPTED: &str = "Render interrupted";

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Band {
    size: [u32; 2],
    first_row: u32,
    rows: u32,
    origin: [u32; 2],
    seed: [u32; 2],
    halo: u32,
    tones: u32,
    stochastic: u32,
    quantize: u32,
    saturation: f32,
    base_light: f32,
    row_scale: f32,
    unused: u32,
}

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

pub const SUBMIT_FAILED: &str = "The GPU did not accept the work";

/// Blocks until the GPU has finished a submission.
pub fn wait_for(submission: wgpu::SubmissionIndex) -> wgpu::PollType {
    wgpu::PollType::Wait {
        submission_index: Some(submission),
        timeout: None,
    }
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
}

/// A texture of transmitted light. The GPU works in submission order, so once nothing else holds
/// one it can be written again, even while earlier work still reads it.
type Light = Rc<wgpu::TextureView>;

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
    /// Tone densities and saturation of [Self::film] in the 0.19 film model.
    response: (Vec<[f32; 4]>, f32),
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

/// An 8-bit colour texture written by one stage and read by the next.
pub(crate) type Target = (wgpu::Texture, wgpu::TextureView);

pub struct Image {
    pub extent: wgpu::Extent3d,
    pub origin: [u32; 2],
    pub source: wgpu::Texture,
    pub source_view: wgpu::TextureView,
    pub output: wgpu::Texture,
    pub output_view: wgpu::TextureView,
    pub gain: Option<GainMap>,
    /// The density of the negative's layers, and the edit it was developed for.
    density: Option<(Edit, [u32; 2], Light)>,
    rendered: Option<(Edit, [u32; 2], u64)>,
    negative: Option<(NegativeKey, Light)>,
    grain: Option<GrainCache>,
    /// Reused by live renders for the graded source, the lens image and the half-size draft.
    live_targets: [Option<Target>; 3],
    /// Keep the plates of exact renders for [Gpu::encode_live].
    pub interactive: bool,
}

pub(crate) struct Kernel {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

impl Kernel {
    pub(crate) fn new(
        device: &wgpu::Device,
        module: &wgpu::ShaderModule,
        entry: &'static str,
        bindings: &[(u32, wgpu::BindingType)],
    ) -> Self {
        let entries: Vec<_> = bindings
            .iter()
            .map(|&(binding, ty)| wgpu::BindGroupLayoutEntry {
                binding,
                ty,
                visibility: wgpu::ShaderStages::COMPUTE,
                count: None,
            })
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(entry),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(entry),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: Some(&pipeline_layout),
            module,
            entry_point: Some(entry),
            // Every kernel writes its workgroup memory before reading it.
            compilation_options: wgpu::PipelineCompilationOptions {
                zero_initialize_workgroup_memory: false,
                ..Default::default()
            },
            cache: None,
        });
        Self { layout, pipeline }
    }

    pub(crate) fn run(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        entries: &[wgpu::BindGroupEntry],
    ) {
        let bindings = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries,
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(
            extent.width.div_ceil(8),
            extent.height.div_ceil(8),
            extent.depth_or_array_layers,
        );
    }
}

struct Plate {
    info: Emulsion,
    tables: wgpu::Buffer,
}

impl Plate {
    fn new(gpu: &Gpu, edge: u32, settings: &Settings, print: bool, mean: bool) -> Self {
        let mut emulsion = Emulsion::new(edge, settings, print, mean);
        let tables = gpu.buffer(
            "emulsion tables",
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(&emulsion.words),
        );
        emulsion.words = Vec::new();
        Self {
            info: emulsion,
            tables,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct PlateKey {
    edge: u32,
    settings: Settings,
    print: bool,
    mean: bool,
}

impl PlateKey {
    fn new(edge: u32, film: &Settings, print: bool, mean: bool) -> Self {
        let settings = if print {
            Settings {
                negative_width: film.negative_width,
                enlargement: film.enlargement,
                print_medium: film.print_medium,
                print_exposure: film.print_exposure,
                print_lights: film.print_lights,
                print_grain: film.print_grain,
                ..Settings::default()
            }
        } else {
            let negative_stock = film.effective_negative_stock();
            Settings {
                grain: film.grain,
                grain_size: film.grain_size,
                grain_load: film.grain_load,
                coarse_fraction: film.coarse_fraction,
                layer_size: film.layer_size,
                negative_width: film.negative_width,
                // The current model's tables are indexed by density.
                exposure: if film.film_model < 2 {
                    film.exposure
                } else {
                    0.0
                },
                development: film.development,
                negative_stock,
                stock_strength: if negative_stock == 0 {
                    1.0
                } else {
                    film.stock_strength
                },
                film_model: film.film_model,
                print_medium: u32::from(film.print_medium != 0),
                ..Settings::default()
            }
        };
        Self {
            edge,
            settings,
            print,
            mean,
        }
    }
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

/// The steps of the current film model between the photo and the grain.
struct DevelopPipeline {
    grade: Kernel,
    expose: Kernel,
    spread: Kernel,
    couple: Kernel,
    encode: Kernel,
    halve: Kernel,
    sampler: wgpu::Sampler,
    no_gain: wgpu::TextureView,
}

impl DevelopPipeline {
    fn new(device: &wgpu::Device, adjust: &wgpu::ShaderModule) -> Self {
        let module = device.create_shader_module(wgpu::include_wgsl!("shaders/develop.wgsl"));
        let params = uniform(size_of::<Develop>(), false);
        let kernel = |entry, bindings: &[_]| Kernel::new(device, &module, entry, bindings);
        let step = [(0, sample(false)), (1, write(LINEAR))];
        let filtered = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let no_gain = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("no gain map"),
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR,
            usage: Usage::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Self {
            grade: Kernel::new(
                device,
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
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            no_gain: no_gain.create_view(&Default::default()),
        }
    }
}

/// How the scan of a negative finds black: its density before the grain, and [black offsets].
///
/// [black offsets]: emulsion::black_offsets
struct Black {
    density: Light,
    offsets: wgpu::Buffer,
    row_scale: f32,
}

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    form_rows: Kernel,
    scan: Kernel,
    form_pair_rows: Kernel,
    scan_pair: Kernel,
    blur: Kernel,
    balance: Kernel,
    read_scan: Kernel,
    adjust: Kernel,
    live: Kernel,
    halve: Kernel,
    develop: DevelopPipeline,
    live_density: Kernel,
    /// Whether the current render may stop early; see [INTERRUPT].
    pub interruptible: Cell<bool>,
    previous_stage: Cell<Option<wgpu::SubmissionIndex>>,
    lens: LensPipeline,
    pub source: SourcePipeline,
    retouch_layers: RefCell<VecDeque<(String, wgpu::Texture)>>,
    scratch: wgpu::Buffer,
    no_offsets: wgpu::Buffer,
    /// Every plate in use or waiting for reuse, the most recently used last. Allocating these
    /// large textures for each frame took longer than the film simulation itself.
    lights: RefCell<Vec<(wgpu::Extent3d, TextureFormat, Light)>>,
    #[cfg(target_os = "android")]
    clock: Option<crate::clock::Clock>,
    plates: RefCell<VecDeque<(PlateKey, Rc<Plate>)>>,
}

impl Gpu {
    pub async fn new(adapter: &wgpu::Adapter) -> Result<Self, String> {
        let usage = Usage::STORAGE_BINDING | Usage::TEXTURE_BINDING;
        for format in [COLOR, LIGHT, LINEAR] {
            if !adapter
                .get_texture_format_features(format)
                .allowed_usages
                .contains(usage)
            {
                return Err(format!(
                    "GPU cannot sample and write {format:?} film textures"
                ));
            }
        }
        let descriptor = wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d,
                ..Default::default()
            },
            ..Default::default()
        };
        #[cfg(target_os = "android")]
        let (opened, clock) = match crate::clock::open_device(adapter, &descriptor) {
            Some((device, queue, clock)) => (Some((device, queue)), Some(clock)),
            None => (None, None),
        };
        #[cfg(not(target_os = "android"))]
        let opened = None;
        let (device, queue) = match opened {
            Some(opened) => opened,
            None => adapter
                .request_device(&descriptor)
                .await
                .map_err(|error| error.to_string())?,
        };
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        // The grain loops are the hottest code, and bounds checks cost them up to a third of their
        // time. negative.wgsl states what keeps every index in range.
        let shader = unsafe {
            device.create_shader_module_trusted(
                wgpu::include_wgsl!("shaders/negative.wgsl"),
                wgpu::ShaderRuntimeChecks::unchecked(),
            )
        };
        let plate = [
            (0, sample(false)),
            (1, write(LIGHT)),
            (2, uniform(size_of::<Band>(), true)),
            (3, storage(false)),
            (4, storage(true)),
        ];
        let form_rows = Kernel::new(&device, &shader, "form_rows", &plate);
        let scan = Kernel::new(&device, &shader, "scan", &plate);
        let pair = [&plate[..], &[(5, storage(true)), (6, write(LIGHT))]].concat();
        let form_pair_rows = Kernel::new(&device, &shader, "form_pair_rows", &pair);
        let scan_pair = Kernel::new(&device, &shader, "scan_pair", &pair);
        // Bind groups created against the independently declared layouts have identical descriptors.
        let optics = device.create_shader_module(wgpu::include_wgsl!("shaders/optics.wgsl"));
        let params = uniform(size_of::<Optics>(), false);
        let blur = Kernel::new(
            &device,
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
            &device,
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
            &device,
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
        let adjust = Kernel::new(
            &device,
            &adjust_shader,
            "grade",
            &[
                (0, sample(false)),
                (1, write(COLOR)),
                (2, uniform(size_of::<Adjust>(), false)),
            ],
        );
        let live_shader = device.create_shader_module(wgpu::include_wgsl!("shaders/live.wgsl"));
        let develop = DevelopPipeline::new(&device, &adjust_shader);
        let [live, live_density] = ["redevelop", "redevelop_density"].map(|name| {
            Kernel::new(
                &device,
                &live_shader,
                name,
                &[
                    (0, sample(false)),
                    (1, sample(false)),
                    (2, sample(false)),
                    (3, sample(false)),
                    (4, uniform(size_of::<Live>(), false)),
                    (5, storage(true)),
                    (6, write(COLOR)),
                ],
            )
        });
        let halve = Kernel::new(
            &device,
            &live_shader,
            "halve",
            &[(0, sample(false)), (1, write(COLOR))],
        );
        let lens = LensPipeline::new(&device);
        let source = SourcePipeline::new(&device);
        let scratch = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("grain band scratch"),
            size: SCRATCH_BYTES,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let no_offsets = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("no black offsets"),
            size: 16 * emulsion::ROWS as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        if let Some(error) = errors.pop().await {
            return Err(error.to_string());
        }
        Ok(Self {
            device,
            queue,
            form_rows,
            scan,
            form_pair_rows,
            scan_pair,
            blur,
            balance,
            read_scan,
            adjust,
            live,
            halve,
            develop,
            live_density,
            interruptible: Cell::new(false),
            previous_stage: Cell::new(None),
            lens,
            source,
            retouch_layers: RefCell::default(),
            scratch,
            no_offsets,
            lights: RefCell::default(),
            #[cfg(target_os = "android")]
            clock,
            plates: RefCell::new(VecDeque::new()),
        })
    }

    pub(crate) fn texture(
        &self,
        extent: wgpu::Extent3d,
        format: TextureFormat,
        label: &str,
        usage: Usage,
    ) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: Usage::TEXTURE_BINDING | usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }

    pub(crate) fn image_extent(&self, [width, height]: [u32; 2]) -> Result<wgpu::Extent3d, String> {
        let max = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > max || height > max {
            return Err(format!("Unsupported GPU image size {width}×{height}"));
        }
        Ok(wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        })
    }

    pub(crate) fn upload_texture(
        &self,
        size: [u32; 2],
        bytes_per_row: u32,
        rgba: &[u8],
    ) -> Result<wgpu::Texture, String> {
        let extent = self.image_extent(size)?;
        if bytes_per_row < extent.width * 4
            || rgba.len() < (u64::from(bytes_per_row) * u64::from(extent.height)) as usize
        {
            return Err("Invalid RGBA row stride or pixel buffer".into());
        }
        let source = self.texture(
            extent,
            COLOR,
            "source pixels",
            Usage::COPY_DST | Usage::COPY_SRC,
        );
        self.queue.write_texture(
            source.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: None,
            },
            extent,
        );
        Ok(source)
    }

    pub(crate) fn retouch_layer(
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
        Ok(self.image(self.upload_texture(size, bytes_per_row, rgba)?, origin))
    }

    pub(crate) fn image(&self, source: wgpu::Texture, origin: [u32; 2]) -> Image {
        let extent = source.size();
        let output = self.texture(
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
            density: None,
            rendered: None,
            negative: None,
            grain: None,
            live_targets: [None, None, None],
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
        let current = film.film_model >= 2;
        let lens_effects = edit.lens_effects();
        if edit.needs_light() && lens_light.is_none() {
            return Err("Missing full-frame lens light".into());
        }
        let key = NegativeKey {
            plate: PlateKey::new(edge, film, false, false),
            adjust: edit.adjust,
            lens: lens_effects,
            frame_size,
            seed,
            exposure: film.exposure,
            grain_colour: film.grain_colour,
            grain_strength: film.grain_strength,
            grain_tone: film.grain_tone,
        };
        let cached_negative = image
            .negative
            .as_ref()
            .filter(|(previous, _)| *previous == key)
            .map(|(_, view)| view.clone());
        if cached_negative.is_none() {
            image.negative = None;
        }
        let mut black = None;
        let graded = if cached_negative.is_none() && !current {
            self.grade(encoder, image, &edit.adjust, None)
        } else {
            None
        };
        self.flush(encoder);
        let lens_image =
            if cached_negative.is_none() && !current && lens_effects != LensEffects::default() {
                let source = graded.as_ref().map_or(&image.source_view, |(_, view)| view);
                Some(self.lens.apply(
                    self,
                    encoder,
                    image,
                    source,
                    frame_size,
                    lens_effects,
                    lens_light,
                    self.color_target(extent),
                ))
            } else {
                None
            };
        self.flush(encoder);
        let (source, view) = lens_image
            .as_ref()
            .or(graded.as_ref())
            .map_or((&image.source, &image.source_view), |(texture, view)| {
                (texture, view)
            });
        let untouched = edit.adjust == Adjust::default() && lens_effects == LensEffects::default();
        if film.bypass() && current && !untouched {
            let linear = self.trace(encoder, image, edit, frame_size, lens_light);
            self.develop.encode.run(
                self,
                encoder,
                extent,
                &[
                    entry(0, Resource::TextureView(&linear)),
                    entry(1, Resource::TextureView(&image.output_view)),
                ],
            );
        } else if film.bypass() {
            encoder.copy_texture_to_texture(
                source.as_image_copy(),
                image.output.as_image_copy(),
                extent,
            );
        } else {
            let printing = film.print_medium != 0;
            let scan_optics = film.scan_blur > 0.0 || film.scan_aperture > 1.0;
            let negative_balance = needs_balance(film);
            let negative = if let Some(view) = cached_negative {
                view
            } else {
                let counts = printing || scan_optics || negative_balance;
                let exposed = if current {
                    let density = self.density(encoder, image, edit, frame_size, lens_light);
                    self.flush(encoder);
                    density
                } else {
                    Rc::new(view.clone())
                };
                if current && !printing {
                    let plate = self.cached_plate(PlateKey::new(edge, film, false, false));
                    let Emulsion {
                        noise, row_scale, ..
                    } = &plate.info;
                    let offsets = emulsion::black_offsets(film, noise, *row_scale);
                    black = Some(Black {
                        density: exposed.clone(),
                        offsets: self.table("black offsets", &offsets),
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
                if image.interactive && direct_scan(film) {
                    image.grain = Some(GrainCache {
                        film: *film,
                        frame_size,
                        seed,
                        exposed,
                        formed,
                        mean,
                        counts,
                        response: if current {
                            Default::default()
                        } else {
                            emulsion::negative_response(film)
                        },
                    });
                }
                if printing {
                    image.negative = Some((key, negative.clone()));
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
            let uniform = self.params(&Optics {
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
                self,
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
        }
        image.rendered = Some(render_key);
        Ok(())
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
        let current = film.film_model >= 2;
        let lens_effects = edit.lens_effects();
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

        let extent = image.extent;
        let half = wgpu::Extent3d {
            width: extent.width.div_ceil(2),
            height: extent.height.div_ceil(2),
            depth_or_array_layers: 1,
        };
        if current {
            self.redevelop(encoder, image, edit, frame_size, seed, lens_light, half)?;
            return Ok(true);
        }
        let [graded_target, lens_target, half_target] = &mut image.live_targets;
        let reuse = |target: &mut Option<Target>, extent| {
            target
                .get_or_insert_with(|| self.color_target(extent))
                .clone()
        };
        let graded_target = reuse(graded_target, extent);
        let lens_target =
            (lens_effects != LensEffects::default()).then(|| reuse(lens_target, extent));
        let half_target = cache.is_none().then(|| reuse(half_target, half));

        let graded = self.grade(encoder, image, &edit.adjust, Some(graded_target));
        let source = graded.as_ref().map_or(&image.source_view, |(_, view)| view);
        let lens_image = lens_target.map(|target| {
            self.lens.apply(
                self,
                encoder,
                image,
                source,
                frame_size,
                lens_effects,
                lens_light,
                target,
            )
        });
        let exposed = lens_image.as_ref().map_or(source, |(_, view)| view);

        let response = |film: &Settings| match cache {
            Some(cache) if cache.film == *film => cache.response.clone(),
            _ => emulsion::negative_response(film),
        };
        let (mut densities, saturation) = response(film);
        let (before, saturation_before) = match cache {
            Some(cache) => cache.response.clone(),
            None => (densities.clone(), saturation),
        };
        densities.extend(before);
        let densities = self.buffer(
            "tone densities",
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(&densities),
        );
        let mut settings = Live {
            curve: emulsion::scan_curve(),
            grain_colour: film.grain_colour as f32,
            grain_strength: film.grain_strength as f32,
            grain_tone: film.grain_tone as f32,
            dye_contrast: 1.0,
            saturation,
            saturation_before,
            balanced: u32::from(needs_balance(film)),
            counts: 1,
            has_mean: 1,
            draft: 0,
            fog: 0.0,
            row_scale: 0.0,
            unused: [0; 5],
        };
        let (exposed_before, formed, mean) = if let Some(cache) = cache {
            // Development scales the dye in each cloud by 2^(development / 3).
            settings.dye_contrast =
                ((film.development - cache.film.development) / 6.0).exp2() as f32;
            settings.counts = u32::from(cache.counts);
            settings.has_mean = u32::from(cache.mean.is_some());
            let mean = cache.mean.as_ref().unwrap_or(&cache.formed);
            (&*cache.exposed, cache.formed.clone(), mean.clone())
        } else {
            let (_, halved) = half_target.as_ref().expect("half-size target");
            self.halve.run(
                self,
                encoder,
                half,
                &[
                    entry(0, Resource::TextureView(exposed)),
                    entry(1, Resource::TextureView(halved)),
                ],
            );
            let half_edge = edge.div_ceil(2);
            let plate = |mean| self.cached_plate(PlateKey::new(half_edge, film, false, mean));
            let (formed, mean) = self.expose(
                encoder,
                half,
                image.origin.map(|value| value / 2),
                halved,
                seed,
                true,
                &plate(false),
                Some(&plate(true)),
            )?;
            settings.dye_contrast = emulsion::half_size_contrast(edge, film);
            settings.draft = 1;
            (exposed, formed, mean.expect("grain-free draft"))
        };
        let uniform = self.params(&settings);
        self.live.run(
            self,
            encoder,
            extent,
            &[
                entry(0, Resource::TextureView(exposed)),
                entry(1, Resource::TextureView(exposed_before)),
                entry(2, Resource::TextureView(&formed)),
                entry(3, Resource::TextureView(&mean)),
                entry(4, uniform.as_entire_binding()),
                entry(5, densities.as_entire_binding()),
                entry(6, Resource::TextureView(&image.output_view)),
            ],
        );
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
        let half_plate = |mean| self.cached_plate(PlateKey::new(half_edge, film, false, mean));

        // The RMS of the grain by density. A draft reads it from its own plate, because a second
        // set of tables for every frame of the Size slider would take too long.
        let (row_scale, noise, dye_contrast) = if cache.is_some() {
            let info = &self
                .cached_plate(PlateKey::new(edge, film, false, true))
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
            let plate = self.cached_plate(PlateKey::new(edge, &cache.film, false, true));
            grain.extend(&plate.info.noise);
            settings.counts = u32::from(cache.counts);
            settings.has_mean = u32::from(cache.mean.is_some());
            let mean = cache.mean.as_ref().unwrap_or(&cache.formed);
            (cache.exposed.clone(), cache.formed.clone(), mean.clone())
        } else {
            grain.extend_from_within(..emulsion::ROWS);
            let halved = self.linear(half);
            self.develop.halve.run(
                self,
                encoder,
                half,
                &[
                    entry(0, Resource::TextureView(&exposed)),
                    entry(1, Resource::TextureView(&halved)),
                ],
            );
            let (formed, mean) = self.expose(
                encoder,
                half,
                image.origin.map(|value| value / 2),
                &halved,
                seed,
                true,
                &half_plate(false),
                Some(&half_plate(true)),
            )?;
            settings.draft = 1;
            (exposed.clone(), formed, mean.expect("grain-free draft"))
        };
        let uniform = self.params(&settings);
        let grain = self.table("grain by density", &grain);
        self.live_density.run(
            self,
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
        image.rendered = None;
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
        if let Some((previous, size, density)) = &image.density {
            if *previous == key && *size == frame_size {
                return density.clone();
            }
        }
        image.density = None;
        let edge = frame_size[0].max(frame_size[1]);
        let linear = self.trace(encoder, image, edit, frame_size, lens_light);
        let density = self.develop(encoder, image.extent, &linear, &edit.film, edge);
        image.density = Some((key, frame_size, density.clone()));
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
        let graded = self.grade_linear(encoder, image, &edit.adjust, (-exposure).max(0.0));
        let effects = edit.lens_effects();
        if effects == LensEffects::default() {
            return graded;
        }
        let traced = self.linear(image.extent);
        self.lens.apply_linear(
            self, encoder, image, &graded, frame_size, effects, lens_light, &traced,
        );
        traced
    }

    fn grade_linear(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        adjust: &Adjust,
        headroom: f32,
    ) -> Light {
        let output = self.linear(image.extent);
        let (map, gain) = image
            .gain
            .as_ref()
            .map_or((&self.develop.no_gain, GainUniform::default()), |gain| {
                (&gain.view, gain.uniform(headroom))
            });
        let [adjust, gain] = [self.params(adjust), self.params(&gain)];
        self.develop.grade.run(
            self,
            encoder,
            image.extent,
            &[
                entry(0, Resource::TextureView(&image.source_view)),
                entry(1, Resource::TextureView(&output)),
                entry(2, adjust.as_entire_binding()),
                entry(3, gain.as_entire_binding()),
                entry(4, Resource::TextureView(map)),
                entry(5, Resource::Sampler(&self.develop.sampler)),
            ],
        );
        output
    }

    /// Density of each layer of the negative, before its grain.
    fn develop(
        &self,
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
        let params = self.params(&Develop {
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
        });
        let weights = self.buffer(
            "inhibitor spread",
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(&weights),
        );
        let layers = self.table("layer response", &response.layers);
        let exposed = self.linear(extent);
        self.develop.expose.run(
            self,
            encoder,
            extent,
            &[
                entry(0, Resource::TextureView(light)),
                entry(1, Resource::TextureView(&exposed)),
                entry(2, params.as_entire_binding()),
            ],
        );
        let blurred = if coupling.is_some() {
            let blurred = self.linear(extent);
            self.develop.spread.run(
                self,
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
        let density = self.linear(extent);
        self.develop.couple.run(
            self,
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

    fn table(&self, label: &str, rows: &[[f32; 4]]) -> wgpu::Buffer {
        self.buffer(
            label,
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(rows),
        )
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
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder, image, edit, frame_size, seed, lens_light)?;
        self.read_rgb_texture(encoder, &image.output, [left, top, width, height])
    }

    pub(crate) fn read_grain_residual(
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
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.encode(&mut encoder, image, edit, frame, seed, None)?;
        self.encode(&mut encoder, &mut clean, &without_grain, frame, seed, None)?;
        let residual = self.source.grain_residual(
            self,
            &mut encoder,
            &image.output_view,
            &clean.output_view,
            [left, top, width, height],
        )?;
        self.read_rgb_texture(encoder, &residual, [0, 0, width, height])
    }

    pub(crate) fn read_rgb_texture(
        &self,
        mut encoder: wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        [left, top, width, height]: [u32; 4],
    ) -> Result<Vec<u8>, String> {
        if width == 0
            || height == 0
            || left.saturating_add(width) > texture.width()
            || top.saturating_add(height) > texture.height()
        {
            return Err("Invalid readback region".into());
        }
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("photo readback"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d {
                    x: left,
                    y: top,
                    z: 0,
                },
                ..texture.as_image_copy()
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let submission = self.queue.submit([encoder.finish()]).ok_or(SUBMIT_FAILED)?;
        let (send, receive) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = send.send(result);
            });
        self.device
            .poll(wait_for(submission))
            .map_err(|error| format!("{error:?}"))?;
        receive
            .recv()
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
        let rgba = readback
            .slice(..)
            .get_mapped_range()
            .map_err(|error| error.to_string())?;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 3);
        for row in rgba.chunks_exact(stride as usize) {
            for pixel in row[..width as usize * 4].chunks_exact(4) {
                pixels.extend_from_slice(&pixel[..3]);
            }
        }
        Ok(pixels)
    }

    pub fn prepare_lens_light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        overview: &Image,
        adjust: &Adjust,
        film_model: u32,
    ) -> LensLight {
        if film_model >= 2 {
            let light = self.grade_linear(encoder, overview, adjust, FULL_HEADROOM);
            return self
                .lens
                .prepare(self, encoder, overview.extent, &light, true);
        }
        let graded = self.grade(encoder, overview, adjust, None);
        let source = graded
            .as_ref()
            .map_or(&overview.source_view, |(_, view)| view);
        self.lens
            .prepare(self, encoder, overview.extent, source, false)
    }

    pub(crate) fn color_target(&self, extent: wgpu::Extent3d) -> Target {
        let usage = Usage::STORAGE_BINDING | Usage::COPY_SRC;
        let texture = self.texture(extent, COLOR, "graded source", usage);
        let view = texture.create_view(&Default::default());
        (texture, view)
    }

    fn grade(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        image: &Image,
        adjust: &Adjust,
        target: Option<Target>,
    ) -> Option<Target> {
        if *adjust == Adjust::default() {
            return None;
        }
        let (texture, output) = target.unwrap_or_else(|| self.color_target(image.extent));
        let uniform = self.params(adjust);
        self.adjust.run(
            self,
            encoder,
            image.extent,
            &[
                entry(0, Resource::TextureView(&image.source_view)),
                entry(1, Resource::TextureView(&output)),
                entry(2, uniform.as_entire_binding()),
            ],
        );
        Some((texture, output))
    }

    fn cached_plate(&self, key: PlateKey) -> Rc<Plate> {
        let mut cache = self.plates.borrow_mut();
        if let Some(index) = cache.iter().position(|(cached, _)| *cached == key) {
            let entry = cache.remove(index).unwrap();
            let plate = Rc::clone(&entry.1);
            cache.push_front(entry);
            return plate;
        }
        cache.truncate(5);
        let plate = Rc::new(Plate::new(
            self,
            key.edge,
            &key.settings,
            key.print,
            key.mean,
        ));
        cache.push_front((key, Rc::clone(&plate)));
        plate
    }

    /// Submits the work recorded so far and waits for the stage before it. An exact preview takes
    /// tens of milliseconds of GPU time, and the GPU runs work from apps in submission order, so the
    /// UI can only draw between stages that are not yet submitted. Keeping one stage queued stops
    /// the GPU from idling, and dropping its clock, between stages.
    fn flush(&self, encoder: &mut wgpu::CommandEncoder) {
        let label = Some("film stage");
        let next = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label });
        let submitted = self
            .queue
            .submit([std::mem::replace(encoder, next).finish()]);
        // A failed wait surfaces again at the final completion wait of the frame.
        if let Some(previous) = self.previous_stage.replace(submitted) {
            let _ = self.device.poll(wait_for(previous));
        }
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
        let scan = self.cached_plate(PlateKey::new(edge, film, print, false));
        let mean = balance.then(|| self.cached_plate(PlateKey::new(edge, film, print, true)));
        let (formed, reference) = self.expose(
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
        let result = self.light(extent);
        let uniform = self.params(&Optics {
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
            self,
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

    #[allow(clippy::too_many_arguments)]
    fn expose(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        origin: [u32; 2],
        input: &wgpu::TextureView,
        seed: u64,
        quantize: bool,
        plate: &Plate,
        mean: Option<&Plate>,
    ) -> Result<(Light, Option<Light>), String> {
        let wgpu::Extent3d { width, height, .. } = extent;
        let emulsion = &plate.info;
        // Two rows of two sites in three layers, each with two floats or four half floats.
        let row_bytes = u64::from(width) * 96;
        let rows = ((SCRATCH_BYTES / row_bytes) as u32)
            .checked_sub(emulsion.halo)
            .map(|rows| rows.min(BAND_ROWS))
            .filter(|rows| *rows > 0)
            .ok_or("Image width and halo exceed the GPU scratch budget")?;
        let stride = size_of::<Band>()
            .next_multiple_of(self.device.limits().min_uniform_buffer_offset_alignment as usize);
        let mut bands = vec![0; height.div_ceil(rows) as usize * stride];
        for (index, chunk) in bands.chunks_exact_mut(stride).enumerate() {
            let first_row = index as u32 * rows;
            let band = Band {
                size: [width, height],
                first_row,
                rows: rows.min(height - first_row),
                origin,
                seed: [seed as u32, (seed >> 32) as u32],
                halo: emulsion.halo,
                tones: emulsion.tones,
                stochastic: u32::from(emulsion.stochastic),
                quantize: u32::from(quantize),
                saturation: emulsion.saturation,
                base_light: emulsion.base_light,
                row_scale: emulsion.row_scale,
                unused: 0,
            };
            chunk[..size_of::<Band>()].copy_from_slice(bytemuck::bytes_of(&band));
        }
        let uniforms = self.buffer("film bands", wgpu::BufferUsages::UNIFORM, &bands);
        let result = self.light(extent);
        let mean = mean.map(|mean| (mean, self.light(extent)));
        let (form, scan) = if mean.is_some() {
            (&self.form_pair_rows, &self.scan_pair)
        } else {
            (&self.form_rows, &self.scan)
        };
        let mut entries = vec![
            entry(0, Resource::TextureView(input)),
            entry(1, Resource::TextureView(&result)),
            entry(
                2,
                Resource::Buffer(wgpu::BufferBinding {
                    buffer: &uniforms,
                    offset: 0,
                    size: NonZeroU64::new(size_of::<Band>() as u64),
                }),
            ),
            entry(3, self.scratch.as_entire_binding()),
            entry(4, plate.tables.as_entire_binding()),
        ];
        if let Some((mean, view)) = &mean {
            entries.push(entry(5, mean.tables.as_entire_binding()));
            entries.push(entry(6, Resource::TextureView(view)));
        }
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("film plate"),
            layout: &form.layout,
            entries: &entries,
        });
        for index in 0..height.div_ceil(rows) {
            let band_height = rows.min(height - index * rows);
            let offset = index * stride as u32;
            for (pipeline, groups) in [
                (
                    form,
                    [
                        (width * 2).div_ceil(128),
                        (band_height + emulsion.halo) * 2,
                        3,
                    ],
                ),
                (scan, [width.div_ceil(8), band_height.div_ceil(8), 1]),
            ] {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline.pipeline);
                pass.set_bind_group(0, &bindings, &[offset]);
                pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
            }
            self.flush(encoder);
            if self.interruptible.get() && INTERRUPT.load(Ordering::Relaxed) {
                return Err(INTERRUPTED.into());
            }
        }
        Ok((result, mean.map(|(_, view)| view)))
    }

    fn filter(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        extent: wgpu::Extent3d,
        input: &Light,
        weights: &[f32],
    ) -> Light {
        let weights_buffer = self.buffer(
            "optical weights",
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(weights),
        );
        let horizontal = self.light(extent);
        let result = self.light(extent);
        for (axis, from, to) in [(0, input, &horizontal), (1, &horizontal, &result)] {
            let uniform = self.params(&Optics {
                axis,
                quantized: 0,
                print_scan: 0,
                radius: weights.len() as u32 / 2,
                curve: [0.0; 3],
                grain_colour: 0.0,
                ..Optics::NEUTRAL
            });
            self.blur.run(
                self,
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

    fn light(&self, extent: wgpu::Extent3d) -> Light {
        self.pooled(extent, LIGHT)
    }

    fn linear(&self, extent: wgpu::Extent3d) -> Light {
        self.pooled(extent, LINEAR)
    }

    fn pooled(&self, extent: wgpu::Extent3d, format: TextureFormat) -> Light {
        let mut lights = self.lights.borrow_mut();
        let spare = |(size, kind, light): &(wgpu::Extent3d, TextureFormat, Light)| {
            *size == extent && *kind == format && Rc::strong_count(light) == 1
        };
        let item = if let Some(index) = lights.iter().position(spare) {
            lights.remove(index)
        } else {
            let usage = Usage::STORAGE_BINDING;
            let texture = self.texture(extent, format, "transmitted light", usage);
            let view = texture.create_view(&Default::default());
            (extent, format, Rc::new(view))
        };
        let light = Rc::clone(&item.2);
        lights.push(item);
        drop(lights);
        self.trim(SPARE_LIGHT_BYTES);
        light
    }

    /// Frees the plates waiting for reuse, the least recently used first, down to a size in bytes.
    pub(crate) fn trim(&self, limit: u64) {
        let mut kept = 0;
        let mut lights = self.lights.borrow_mut();
        for index in (0..lights.len()).rev() {
            let (size, format, light) = &lights[index];
            if Rc::strong_count(light) == 1 {
                let texel = if *format == LIGHT { 16 } else { 8 };
                let bytes = u64::from(size.width) * u64::from(size.height) * texel;
                if kept + bytes > limit {
                    lights.remove(index);
                } else {
                    kept += bytes;
                }
            }
        }
    }

    /// Holds the GPU's top clock while a slider moves, where the GPU supports it.
    #[cfg(target_os = "android")]
    pub fn raise_clock(&self, raised: bool) {
        if let Some(clock) = &self.clock {
            clock.raise(raised);
        }
    }

    #[cfg(target_os = "android")]
    pub fn has_clock(&self) -> bool {
        self.clock.is_some()
    }

    pub(crate) fn params(&self, values: &impl Pod) -> wgpu::Buffer {
        self.buffer(
            "render parameters",
            wgpu::BufferUsages::UNIFORM,
            bytemuck::bytes_of(values),
        )
    }

    fn buffer(&self, label: &str, usage: wgpu::BufferUsages, contents: &[u8]) -> wgpu::Buffer {
        self.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                usage,
                contents,
            })
    }
}

pub(crate) fn sample(filterable: bool) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}

pub fn texture_binding() -> wgpu::BindingType {
    sample(true)
}

pub(crate) fn write(format: TextureFormat) -> wgpu::BindingType {
    wgpu::BindingType::StorageTexture {
        access: wgpu::StorageTextureAccess::WriteOnly,
        format,
        view_dimension: wgpu::TextureViewDimension::D2,
    }
}

pub(crate) fn uniform(size: usize, has_dynamic_offset: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset,
        min_binding_size: NonZeroU64::new(size as u64),
    }
}

pub(crate) fn storage(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

pub fn entry(binding: u32, resource: Resource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}
