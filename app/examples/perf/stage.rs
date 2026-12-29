//! The app without its screen, which scenarios work on.

use crate::photos::Photos;
use crate::{doing, scenarios::Scenario};
use grainlegit_app::edit::{Edit, Tool};
use grainlegit_app::engine::{Engine, Grain};
use grainlegit_app::export::{Buffered, Format, Job};
use grainlegit_app::geometry::{Geometry, Layout};
use grainlegit_app::looks::LOOKS;
use grainlegit_app::photo::{Detail, DetailKey, Photo, load_detail};
use grainlegit_app::scene::{Item, Paint, Rect, Scene};
use grainlegit_app::ui::Ui;
use grainlegit_renderer::Export;
use grainlegit_renderer::trace;
use grainlegit_renderer::tune::{self, Settings};
use std::path::Path;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

const SCREEN: [u32; 2] = [1200, 2608];
const DENSITY: f32 = 3.0;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// What the last step made.
pub enum Output {
    Screen,
    /// RGB, and what else has to stay the same.
    Image {
        size: [u32; 2],
        rgba: Vec<u8>,
        file: Vec<u8>,
    },
}

/// A photo that is being saved.
struct Saving {
    export: Export,
    source: Buffered,
    size: [u32; 2],
    padding: u32,
}

pub struct Stage {
    engine: Engine,
    settings: Settings,
    pub scene: Scene,
    /// The scene that every scenario starts with.
    pub plain: Scene,
    screen: wgpu::Texture,
    photos: Photos,
    photo: Option<Photo>,
    /// The edit of the last frame.
    shown: Option<grainlegit_renderer::Edit>,
    saving: Option<Saving>,
    probe: Probe,
    pub output: Output,
}

impl Stage {
    pub fn new(adapter: &wgpu::Adapter, settings: Settings) -> Result<Self, String> {
        tune::choose(settings.clone());
        doing("opening the GPU and compiling shaders");
        let engine = Engine::new(adapter, FORMAT, None)?;
        let screen = engine.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("screen"),
            size: wgpu::Extent3d {
                width: SCREEN[0],
                height: SCREEN[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let mut ui = Ui::default();
        ui.resize(SCREEN, DENSITY, [90.0, 40.0]);
        ui.open(crate::photos::SMALL);
        let natural = LOOKS.iter().position(|look| look.name == "Natural");
        let natural = natural.ok_or("There is no look called Natural")?;
        // Without its border, which has scenarios of its own.
        let natural = Edit::plain().with_look(natural);
        ui.state
            .commit(natural.with(Tool::Border, 0.0).with(Tool::Dust, 1.0));
        for frame in 0..200 {
            ui.tick(f64::from(frame) * 0.016);
        }
        let plain = ui.scene();
        Ok(Self {
            probe: Probe::new(engine.device()),
            engine,
            settings,
            scene: plain.clone(),
            plain,
            screen,
            shown: None,
            photos: Photos::default(),
            photo: None,
            saving: None,
            output: Output::Screen,
        })
    }

    /// Makes the settings of this stage the current ones, and maybe keeps a pass.
    pub fn choose(&mut self, capture: Option<String>) {
        self.settings.capture = capture;
        tune::choose(self.settings.clone());
    }

    pub fn prepare(&mut self, scenario: &Scenario) -> Result<(), String> {
        doing(&format!("preparing {}", scenario.name));
        self.scene = self.plain.clone();
        self.saving = None;
        self.output = Output::Screen;
        (scenario.prepare)(self)?;
        self.frame(Grain::Exact)
    }

    /// Times some steps, in milliseconds.
    pub fn burst(
        &mut self,
        scenario: &Scenario,
        first: u32,
        count: u32,
    ) -> Result<Vec<f64>, String> {
        if scenario.live {
            // The CPU works a frame ahead of the GPU. Without a frame before the first one, that
            // would not have to wait.
            (scenario.step)(self, first + count)?;
        }
        let start = Instant::now();
        let mut times = Vec::with_capacity(count as usize);
        for index in 0..count {
            if let Some(pace) = scenario.pace {
                let _span = trace::span("wait for display");
                let due = start + pace * index;
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
            }
            let step = first + index;
            doing(&format!("{}, step {step}", scenario.name));
            trace::step();
            let start = Instant::now();
            (scenario.step)(self, step)?;
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
        if self.engine.settle()? && !scenario.live {
            return Err(format!(
                "The steps of {} return before the GPU is done, so short bursts would look too \
                 fast. It needs `live: true`",
                scenario.name
            ));
        }
        Ok(times)
    }

    /// Repeats a fixed job. It takes longer when the GPU has a lower clock or other work.
    pub fn probe(&self) -> Result<f64, String> {
        doing("timing the fixed job");
        let run = || self.probe.run(self.engine.device(), self.engine.queue());
        let mut best = run()?;
        // The clock takes a while to rise after work without the GPU.
        for _ in 0..12 {
            let time = run()?;
            let settled = time > 0.97 * best && time < 1.03 * best;
            best = best.min(time);
            if settled {
                break;
            }
        }
        Ok(best)
    }

    pub fn replay(&self, count: u32) -> Result<(), String> {
        doing("running the chosen pass alone");
        self.engine.replay(count)
    }

    pub fn save_trace(&self, path: &Path) -> Result<(), String> {
        doing("saving the recording");
        let failed = |error| format!("Could not write {}: {error}", path.display());
        self.engine.save_trace(path).map_err(failed)
    }

    /// Lets the GPU rest.
    pub fn rest(&self) {
        self.engine.lower_clock();
    }

    pub fn open(&mut self, size: [u32; 2]) -> Result<(), String> {
        let photo = self.photos.get(size)?;
        self.engine.open(&photo)?;
        self.photo = Some(photo);
        Ok(())
    }

    /// Develops and paints the scene, whose grain has to come out like this.
    pub fn frame(&mut self, wanted: Grain) -> Result<(), String> {
        let grain = self.engine.develop(&self.scene, wanted == Grain::Live)?;
        // A step that only changes the print has exact grain at once.
        let repeated = self.shown.replace(self.scene.edit) == Some(self.scene.edit);
        if grain != wanted && (wanted == Grain::Exact || repeated) {
            return Err(format!(
                "The frame has {grain:?} grain instead of {wanted:?}. Did the step repeat the edit \
                 of the one before it?"
            ));
        }
        let target = self.screen.create_view(&Default::default());
        self.engine.paint(&self.scene, &target);
        Ok(())
    }

    /// Puts the close-up where the app has it.
    pub fn show_close_up(&mut self) {
        let shown = |item: &Item| item.paint == Paint::CloseUp;
        if self.scene.items.iter().any(shown) {
            return;
        }
        let side = 148.0 * DENSITY;
        let [x, y] = [
            SCREEN[0] as f32 - side - 36.0,
            SCREEN[1] as f32 - side - 700.0,
        ];
        self.scene.items.push(Item {
            rect: Rect::new(x, y, side, side),
            radius: 60.0,
            color: [1.0; 4],
            paint: Paint::CloseUp,
            clip: (Rect::new(0.0, 0.0, SCREEN[0] as f32, SCREEN[1] as f32), 0.0),
        });
    }

    pub fn start_export(&mut self) -> Result<(), String> {
        let photo = self.photo.as_ref().ok_or("No photo is open")?;
        let geometry = Geometry::default();
        let size = Layout::new(photo.source.size(), &geometry).output;
        self.saving = Some(Saving {
            export: self.engine.export(self.scene.edit, &geometry)?,
            source: Buffered::new(photo.source.clone()),
            size,
            padding: self.scene.edit.padding(size)?,
        });
        Ok(())
    }

    /// Renders one of the inner tiles of the export.
    pub fn tile(&mut self, step: u32) -> Result<(), String> {
        const TILE: [u32; 2] = [1024, 384];
        let saving = self.saving.as_ref().ok_or("No export was started")?;
        let [columns, rows] = [0, 1].map(|i| saving.size[i] / TILE[i] - 2);
        // Neighbours follow each other, as in an export.
        let at = [step % columns + 1, step / columns % rows + 1];
        let [left, top] = [0, 1].map(|i| at[i] * TILE[i]);
        let inner = [left, top, left + TILE[0], top + TILE[1]];
        let padding = saving.padding;
        let key = DetailKey {
            geometry: Geometry::default(),
            area: [
                left.saturating_sub(padding),
                top.saturating_sub(padding),
                (inner[2] + padding).min(saving.size[0]),
                (inner[3] + padding).min(saving.size[1]),
            ],
        };
        let detail = load_detail(&saving.source, key)?;
        let inset = self.scene.edit.inset(saving.size);
        let rgba = self
            .engine
            .tile(&saving.export, inner.map(|v| v + inset), &detail)?;
        self.output = Output::Image {
            size: TILE,
            rgba,
            file: Vec::new(),
        };
        Ok(())
    }

    /// Saves the photo. As in the app, one thread has the photo and the file, and this one the GPU.
    pub fn save(&mut self) -> Result<(), String> {
        type Request = ([u32; 4], Detail, Sender<Result<Vec<u8>, String>>);
        let source = self
            .photo
            .as_ref()
            .ok_or("No photo is open")?
            .source
            .clone();
        let (edit, geometry) = (self.scene.edit, Geometry::default());
        let size = edit.framed(Layout::new(source.size(), &geometry).output);
        let export = self.engine.export(edit, &geometry)?;
        let path = std::env::temp_dir().join(format!(
            "grainlegit-perf-{}.{}",
            std::process::id(),
            Format::of(&edit).extension()
        ));
        let (sender, requests) = channel::<Request>();
        let mut rgba = vec![0; size[0] as usize * size[1] as usize * 4];
        let engine = &self.engine;
        let saved = std::thread::scope(|scope| {
            let file = &path;
            let work = move || {
                let job = Job {
                    source: &Buffered::new(source),
                    geometry,
                    edit,
                    seed: 1,
                    cancelled: &|| false,
                    progress: &|_| {},
                };
                job.run(file, &mut |inner, detail| {
                    let (reply, tile) = channel();
                    let gone = "The thread with the GPU stopped";
                    sender.send((inner, detail, reply)).map_err(|_| gone)?;
                    tile.recv().map_err(|_| gone)?
                })
            };
            let thread = std::thread::Builder::new().name("export".into());
            let saving = thread
                .spawn_scoped(scope, work)
                .map_err(|error| error.to_string())?;
            loop {
                let waiting = trace::span("wait for work");
                let Ok((inner, detail, reply)) = requests.recv() else {
                    break;
                };
                drop(waiting);
                let _span = trace::span("tile");
                let tile = engine.tile(&export, inner, &detail);
                if let Ok(tile) = &tile {
                    let bytes = (inner[2] - inner[0]) as usize * 4;
                    for (row, pixels) in tile.chunks_exact(bytes).enumerate() {
                        let at = (inner[1] as usize + row) * size[0] as usize + inner[0] as usize;
                        rgba[at * 4..at * 4 + bytes].copy_from_slice(pixels);
                    }
                }
                let _ = reply.send(tile);
            }
            // The hook for panics has already told why.
            saving.join().map_err(|_| "The export thread panicked")?
        });
        saved?;
        let file = std::fs::read(&path).map_err(|error| format!("No saved photo: {error}"))?;
        let _ = std::fs::remove_file(&path);
        self.output = Output::Image { size, rgba, file };
        Ok(())
    }

    /// The RGBA pixels of the last output with their size, and the file it was saved to.
    pub fn picture(&self) -> Result<([u32; 2], Vec<u8>, &[u8]), String> {
        doing("reading the picture");
        match &self.output {
            Output::Image { size, rgba, file } => Ok((*size, rgba.clone(), file)),
            Output::Screen => Ok((SCREEN, self.read_screen()?, &[])),
        }
    }

    fn read_screen(&self) -> Result<Vec<u8>, String> {
        let (device, queue) = (self.engine.device(), self.engine.queue());
        let row = SCREEN[0] * 4;
        let stride = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("screen readback"),
            size: u64::from(stride) * u64::from(SCREEN[1]),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.screen.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            self.screen.size(),
        );
        queue.submit([encoder.finish()]);
        readback.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        wait(device)?;
        let bytes = readback.slice(..).get_mapped_range();
        let bytes = bytes.map_err(|error| format!("Could not read the screen: {error:?}"))?;
        let rows = bytes.chunks_exact(stride as usize);
        Ok(rows
            .flat_map(|bytes| &bytes[..row as usize])
            .copied()
            .collect())
    }
}

fn wait(device: &wgpu::Device) -> Result<(), String> {
    let waited = device.poll(wgpu::PollType::wait_indefinitely());
    waited.map_err(|error| format!("The GPU did not finish: {error:?}"))?;
    Ok(())
}

/// A job that no change of the app can make faster or slower.
struct Probe {
    pipeline: wgpu::ComputePipeline,
    bindings: wgpu::BindGroup,
}

impl Probe {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("probe"),
            source: wgpu::ShaderSource::Wgsl(include_str!("probe.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("probe"),
            layout: None,
            module: &module,
            entry_point: Some("work"),
            compilation_options: Default::default(),
            cache: None,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("probe"),
            size: 4 * 64 * 1024,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("probe"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self { pipeline, bindings }
    }

    fn run(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<f64, String> {
        let start = Instant::now();
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.dispatch_workgroups(1024, 1, 1);
        drop(pass);
        queue.submit([encoder.finish()]);
        wait(device)?;
        let time: Duration = start.elapsed();
        Ok(time.as_secs_f64() * 1e3)
    }
}
