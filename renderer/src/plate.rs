//! Exposes a negative or a print: forms its dye clouds, and scans the light that they let through.

use crate::emulsion::Emulsion;
use crate::gpu::{Gpu, INTERRUPTED, Kernel, LIGHT, Light, entry, sample, storage, uniform, write};
use crate::settings::Settings;
use crate::tune;
use bytemuck::{Pod, Zeroable};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::num::NonZeroU64;
use std::rc::Rc;
use wgpu::BindingResource as Resource;

const SCRATCH_BYTES: u64 = 32 * 1024 * 1024;
/// Limits how long one stage holds the GPU.
const BAND_ROWS: u32 = 128;
/// Sites in a row of a workgroup, as in negative.wgsl.
const LANES: u32 = 256;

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

pub struct Plate {
    pub info: Emulsion,
    tables: wgpu::Buffer,
}

impl Plate {
    fn new(gpu: &Gpu, mut emulsion: Emulsion) -> Self {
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
pub struct PlateKey {
    edge: u32,
    settings: Settings,
    print: bool,
    mean: bool,
}

impl PlateKey {
    fn emulsion(&self) -> Emulsion {
        Emulsion::new(self.edge, &self.settings, self.print, self.mean)
    }

    pub fn new(edge: u32, film: &Settings, print: bool, mean: bool) -> Self {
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
                exposure: if film.legacy() { film.exposure } else { 0.0 },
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

pub struct PlatePipeline {
    form_rows: Kernel,
    scan: Kernel,
    form_pair_rows: Kernel,
    scan_pair: Kernel,
    scratch: wgpu::Buffer,
    recent: RefCell<VecDeque<(PlateKey, Rc<Plate>)>>,
}

impl PlatePipeline {
    pub fn new(gpu: &Gpu) -> Self {
        let device = &gpu.device;
        // The grain loops are the hottest code, and bounds checks cost them up to a third of their
        // time. negative.wgsl states what keeps every index in range.
        let shader = unsafe {
            device.create_shader_module_trusted(
                tune::shader!("negative.wgsl"),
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
        let form_rows = Kernel::new(gpu, &shader, "form_rows", &plate);
        let scan = Kernel::new(gpu, &shader, "scan", &plate);
        let pair = [&plate[..], &[(5, storage(true)), (6, write(LIGHT))]].concat();
        let form_pair_rows = Kernel::new(gpu, &shader, "form_pair_rows", &pair);
        let scan_pair = Kernel::new(gpu, &shader, "scan_pair", &pair);
        let scratch = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("grain band scratch"),
            size: SCRATCH_BYTES,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        Self {
            form_rows,
            scan,
            form_pair_rows,
            scan_pair,
            scratch,
            recent: RefCell::default(),
        }
    }

    /// The tables of a plate, which are slow to make.
    pub fn get(&self, gpu: &Gpu, key: PlateKey) -> Rc<Plate> {
        let mut cache = self.recent.borrow_mut();
        if let Some(index) = cache.iter().position(|(cached, _)| *cached == key) {
            let entry = cache.remove(index).unwrap();
            let plate = Rc::clone(&entry.1);
            cache.push_front(entry);
            return plate;
        }
        cache.truncate(5);
        let _span = crate::trace::span("grain tables");
        let plate = Rc::new(Plate::new(gpu, key.emulsion()));
        cache.push_front((key, Rc::clone(&plate)));
        plate
    }

    /// Makes the tables of two plates at once, if neither exists.
    pub fn prepare(&self, gpu: &Gpu, keys: [PlateKey; 2]) {
        let mut cache = self.recent.borrow_mut();
        if cache.iter().any(|(cached, _)| keys.contains(cached)) {
            return;
        }
        cache.truncate(4);
        let _span = crate::trace::span("grain tables");
        let [first, second] = &keys;
        let made = if cfg!(target_family = "wasm") {
            // A web page has no threads.
            Ok([first.emulsion(), second.emulsion()])
        } else {
            std::thread::scope(|scope| {
                let other = scope.spawn(|| second.emulsion());
                let first = first.emulsion();
                other.join().map(|second| [first, second])
            })
        };
        let made = made.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        for (key, emulsion) in keys.into_iter().zip(made) {
            cache.push_front((key, Rc::new(Plate::new(gpu, emulsion))));
        }
    }

    /// Returns the light that a plate transmits, and that of its grain-free `mean`.
    #[allow(clippy::too_many_arguments)]
    pub fn expose(
        &self,
        gpu: &Gpu,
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
            .map(|rows| rows.min(tune::number("BAND_ROWS", BAND_ROWS)))
            .filter(|rows| *rows > 0)
            .ok_or("Image width and halo exceed the GPU scratch budget")?;
        let stride = size_of::<Band>()
            .next_multiple_of(gpu.device.limits().min_uniform_buffer_offset_alignment as usize);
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
        let uniforms = gpu.buffer("film bands", wgpu::BufferUsages::UNIFORM, &bands);
        let result = gpu.light(extent);
        let mean = mean.map(|mean| (mean, gpu.light(extent)));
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
        let bindings = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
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
                        (width * 2).div_ceil(tune::number("LANES", LANES)),
                        (band_height + emulsion.halo) * 2,
                        3,
                    ],
                ),
                (scan, [width.div_ceil(8), band_height.div_ceil(8), 1]),
            ] {
                let texels = |rows: u32| u64::from(width) * u64::from(rows);
                // Each has the scratch and its images, but only the rows of this band.
                let sites = 4 * 3 * 8 * texels(band_height + emulsion.halo);
                let images = if std::ptr::eq(pipeline, form) {
                    8 * texels(band_height)
                } else {
                    16 * texels(band_height) * if mean.is_some() { 2 } else { 1 }
                };
                pipeline.dispatch(gpu, encoder, &bindings, &[offset], groups, &|| {
                    sites + images
                });
            }
            gpu.flush(encoder);
            if gpu.interrupted() {
                return Err(INTERRUPTED.into());
            }
        }
        Ok((result, mean.map(|(_, view)| view)))
    }
}
