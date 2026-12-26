//! The GPU thread: draws scenes, and renders for exports in between.

use super::app::News;
use super::frames::now;
use super::{Job, log, property};
use crate::engine::{Engine, Grain};
use crate::geometry::Geometry;
use crate::photo::{self, Detail, DetailKey, Nearby, Photo, Read};
use crate::scene::Scene;
use android_activity::ndk::native_window::NativeWindow;
use grainlegit_renderer::trace::span;
use grainlegit_renderer::{Edit, Export, interrupt};
use raw_window_handle::{AndroidDisplayHandle, AndroidNdkWindowHandle};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvError, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the picture rests before the exact grain replaces the approximate one.
const REFINE_DELAY: Duration = Duration::from_millis(120);
/// How long nothing happens before a recording is saved, which would disturb it.
const SAVE_TRACE_DELAY: Duration = Duration::from_millis(500);

pub enum Message {
    Window(NativeWindow),
    /// The window goes away once this is answered.
    NoWindow(Sender<()>),
    Photo(Photo),
    /// With the time of the last touch that led to it.
    Scene(Scene, f64),
    Detail(DetailKey, Result<Detail, String>),
    /// A layer of the gallery and its picture.
    Picture(u32, Vec<u8>),
    /// Starts an export of the open photo.
    Export(Edit, Geometry, Sender<Result<(), String>>),
    /// Resamples pixels for a measurement.
    Read(Read, Sender<Result<Vec<u8>, String>>),
    /// Renders this part of the export.
    Tile([u32; 4], Detail, Sender<Result<Vec<u8>, String>>),
    EndExport,
    /// Renders a photo to show beside the open one.
    Page(PageJob),
    Quit,
}

pub struct PageJob {
    pub serial: u64,
    pub layer: u32,
    pub photo: Photo,
    pub edit: Edit,
    pub geometry: Geometry,
}

/// Has the GPU thread resample pixels.
pub fn reader(renderer: Sender<Message>) -> impl Fn(Read) -> Result<Vec<u8>, String> + Send + Sync {
    let renderer = Mutex::new(renderer);
    move |read| {
        const GONE: &str = "The renderer stopped";
        let (reply, answer) = channel();
        let renderer = renderer.lock().map_err(|_| GONE)?;
        renderer
            .send(Message::Read(read, reply))
            .map_err(|_| GONE)?;
        drop(renderer);
        answer.recv().map_err(|_| GONE)?
    }
}

struct Screen {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    // Dropped after the surface that draws to it.
    _window: NativeWindow,
}

struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    engine: Engine,
}

pub struct Renderer {
    tell: Arc<dyn Fn(News) + Send + Sync>,
    /// Whether the open photo still has to show for the first time.
    fresh: bool,
    /// Photos to render while there is nothing else to do.
    pages: VecDeque<PageJob>,
    export: Option<Export>,
    decoder: Sender<Job>,
    sender: Sender<Message>,
    source: Option<Arc<Nearby>>,
    /// The detail that the decoder is working on.
    requested: Option<DetailKey>,
    /// The detail that last failed to load.
    unavailable: Option<DetailKey>,
    /// The file for compiled shaders.
    compiled: PathBuf,
    /// The file for a recording of the CPU and the GPU, if there is one.
    recording: Option<PathBuf>,
    screen: Option<Screen>,
    gpu: Option<Gpu>,
    photo: Option<Photo>,
    scene: Option<Scene>,
    /// When the picture last changed, by a slider or a finger that moves it.
    moved: Instant,
    /// The touch that changed it, until its frame is drawn.
    touched: Option<f64>,
    timing: Timing,
}

impl Renderer {
    pub fn new(
        decoder: Sender<Job>,
        sender: Sender<Message>,
        tell: Arc<dyn Fn(News) + Send + Sync>,
        compiled: PathBuf,
        recording: Option<PathBuf>,
    ) -> Self {
        Self {
            tell,
            fresh: false,
            pages: VecDeque::new(),
            export: None,
            decoder,
            sender,
            source: None,
            requested: None,
            unavailable: None,
            compiled,
            recording,
            screen: None,
            gpu: None,
            photo: None,
            scene: None,
            moved: Instant::now(),
            touched: None,
            timing: Timing::default(),
        }
    }

    pub fn run(mut self, receiver: &Receiver<Message>) {
        // When to replace approximate grain, if it shows.
        let mut refine: Option<Instant> = None;
        // Whether the scene may want more thumbnails.
        let mut thumbnails = false;
        loop {
            let waits = self.gpu.is_some() && !self.fresh && !self.pages.is_empty();
            if refine.is_none()
                && !thumbnails
                && !waits
                && let Some(Gpu { engine, .. }) = &self.gpu
            {
                engine.lower_clock();
            }
            let waiting = span("wait for work");
            let first = match refine {
                Some(at) => receiver.recv_timeout(at.saturating_duration_since(Instant::now())),
                None if thumbnails || waits => receiver.recv_timeout(Duration::ZERO),
                None => self
                    .quiet(receiver)
                    .unwrap_or_else(|| receiver.recv())
                    .map_err(|_| RecvTimeoutError::Disconnected),
            };
            drop(waiting);
            let changed = match first {
                Ok(message) => {
                    interrupt(false);
                    let mut next = Some(message);
                    let mut changed = false;
                    while let Some(message) = next {
                        if matches!(message, Message::Quit) {
                            return;
                        }
                        // Exports and pictures change nothing on the screen by themselves.
                        changed |= !matches!(
                            message,
                            Message::Export(..)
                                | Message::Tile(..)
                                | Message::Read(..)
                                | Message::EndExport
                                | Message::Picture(..)
                                | Message::Page(..)
                                // A scene follows it.
                                | Message::Photo(..)
                        );
                        self.take(message);
                        next = receiver.try_recv().ok();
                    }
                    let due = refine.is_some_and(|at| at <= Instant::now());
                    if !changed && !due {
                        continue;
                    }
                    changed
                }
                Err(RecvTimeoutError::Timeout) => {
                    interrupt(false);
                    if refine.is_none() {
                        if !thumbnails {
                            // Nothing on the screen changes yet.
                            self.page();
                            continue;
                        }
                        thumbnails = self.thumbnail();
                    }
                    false
                }
                Err(RecvTimeoutError::Disconnected) => return,
            };
            refine = match self.draw() {
                // At once, if something else stopped a picture that rests.
                Ok(Some(Grain::Live | Grain::Stopped)) => Some(self.moved + REFINE_DELAY),
                Ok(_) => None,
                Err(error) => {
                    log(&format!("Frame failed: {error}"));
                    None
                }
            };
            self.request_detail();
            let sheet = self
                .scene
                .as_ref()
                .is_some_and(|scene| scene.thumbnails.is_some());
            thumbnails = sheet && (changed || thumbnails);
        }
    }

    /// Saves the recording if no message comes for a while, or returns the message.
    fn quiet(&self, receiver: &Receiver<Message>) -> Option<Result<Message, RecvError>> {
        let (Some(path), Some(Gpu { engine, .. })) = (&self.recording, &self.gpu) else {
            return None;
        };
        match receiver.recv_timeout(SAVE_TRACE_DELAY) {
            Ok(message) => return Some(Ok(message)),
            Err(RecvTimeoutError::Disconnected) => return Some(Err(RecvError)),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if let Err(error) = engine.save_trace(path) {
            log(&format!("Recording failed: {error}"));
        }
        None
    }

    /// Renders one more thumbnail, and returns whether there was one.
    fn thumbnail(&mut self) -> bool {
        let (Some(Gpu { engine, .. }), Some(scene)) = (&mut self.gpu, &self.scene) else {
            return false;
        };
        engine.thumbnail(scene).unwrap_or_else(|error| {
            log(&format!("Thumbnail failed: {error}"));
            false
        })
    }

    /// Renders the next photo to show beside the open one.
    fn page(&mut self) {
        let (Some(Gpu { engine, .. }), Some(job)) = (&mut self.gpu, self.pages.pop_front()) else {
            return;
        };
        let start = Instant::now();
        match engine.page(job.layer, &job.photo, &job.edit, &job.geometry) {
            Ok(()) => (self.tell)(News::Page(job.serial)),
            Err(error) => log(&format!("Page failed: {error}")),
        }
        let time = start.elapsed().as_millis();
        log(&format!("Page {} in {time} ms", job.serial));
    }

    /// Has the decoder read the part of the photo that a full-size view needs.
    fn request_detail(&mut self) {
        let (Some(Gpu { engine, .. }), Some(scene), Some(source)) =
            (&self.gpu, &self.scene, &self.source)
        else {
            return;
        };
        // One at a time: the next frame after it asks again for what it needs then.
        if self.requested.is_none()
            && let Some(key) = engine.missing_detail(scene)
            && self.unavailable != Some(key)
        {
            self.requested = Some(key);
            let (source, sender) = (source.clone(), self.sender.clone());
            let _ = self.decoder.send(Box::new(move || {
                let start = Instant::now();
                let detail = photo::load_detail(source.as_ref(), key);
                let time = start.elapsed().as_millis();
                if time > 12 {
                    log(&format!("Detail in {time} ms"));
                }
                let _ = sender.send(Message::Detail(key, detail));
            }));
        }
    }

    fn take(&mut self, message: Message) {
        match message {
            Message::Window(window) => match self.open_window(window) {
                Ok(screen) => self.screen = Some(screen),
                Err(error) => log(&format!("Window failed: {error}")),
            },
            Message::NoWindow(done) => {
                self.screen = None;
                if let Some(Gpu { engine, .. }) = &self.gpu {
                    engine.lower_clock();
                }
                if let Some(source) = &self.source {
                    source.forget();
                }
                let _ = done.send(());
            }
            Message::Photo(photo) => {
                self.source = Some(Arc::new(Nearby::new(photo.source.clone())));
                self.photo = Some(photo);
                self.upload();
            }
            Message::Scene(scene, touched) => {
                let last = self.scene.as_ref();
                if !last.is_some_and(|last| last.develops_like(&scene)) {
                    self.moved = Instant::now();
                    self.touched = Some(touched);
                }
                self.scene = Some(scene);
            }
            Message::Detail(key, detail) => {
                let Some(Gpu { engine, .. }) = &mut self.gpu else {
                    return;
                };
                self.requested = None;
                if let Err(error) = detail.and_then(|detail| engine.set_detail(&detail)) {
                    // Without this the same request would follow at once.
                    self.unavailable = Some(key);
                    log(&format!("Detail failed: {error}"));
                }
            }
            Message::Picture(layer, rgba) => {
                if let Some(Gpu { engine, .. }) = &mut self.gpu {
                    engine.set_picture(layer, &rgba);
                }
            }
            Message::Read(read, reply) => {
                let pixels = match &self.gpu {
                    Some(Gpu { engine, .. }) => engine.read(&read),
                    None => Err("The renderer is not ready".into()),
                };
                let _ = reply.send(pixels);
            }
            Message::Export(edit, geometry, reply) => {
                let export = match &mut self.gpu {
                    Some(Gpu { engine, .. }) => engine.export(edit, &geometry),
                    None => Err("The renderer is not ready".into()),
                };
                let _ = reply.send(export.map(|export| self.export = Some(export)));
            }
            Message::Tile(inner, detail, reply) => {
                let tile = match (&self.gpu, &self.export) {
                    (Some(Gpu { engine, .. }), Some(export)) => engine.tile(export, inner, &detail),
                    _ => Err("The renderer is not ready".into()),
                };
                let _ = reply.send(tile);
            }
            Message::EndExport => self.export = None,
            Message::Page(job) => {
                self.pages.retain(|other| other.layer != job.layer);
                self.pages.push_back(job);
            }
            Message::Quit => {}
        }
    }

    fn upload(&mut self) {
        if let (Some(Gpu { engine, .. }), Some(photo)) = (&mut self.gpu, &self.photo) {
            if let Err(error) = engine.open(photo) {
                log(&format!("Photo failed: {error}"));
            }
            self.photo = None;
            self.fresh = true;
        }
    }

    fn open_window(&mut self, window: NativeWindow) -> Result<Screen, String> {
        // The old surface has to go before the same window gets a new one.
        self.screen = None;
        let start = Instant::now();
        let instance = match &self.gpu {
            Some(gpu) => gpu.instance.clone(),
            None => wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::VULKAN,
                flags: wgpu::InstanceFlags::empty(),
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            }),
        };
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(AndroidDisplayHandle::new().into()),
            raw_window_handle: AndroidNdkWindowHandle::new(window.ptr().cast()).into(),
        };
        // Screen keeps the window for as long as the surface.
        let surface =
            unsafe { instance.create_surface_unsafe(target) }.map_err(|error| error.to_string())?;
        let adapter = match &self.gpu {
            Some(gpu) => gpu.adapter.clone(),
            None => pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            }))
            .map_err(|error| error.to_string())?,
        };
        let size = [window.width(), window.height()].map(|v| v.max(1) as u32);
        let mut config = surface
            .get_default_config(&adapter, size[0], size[1])
            .ok_or("The GPU cannot present to this window")?;
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 1;
        if let Some(format) = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(|format| !format.has_srgb_suffix())
        {
            config.format = format;
        }
        if self.gpu.is_none() {
            let engine = Engine::new(&adapter, config.format, Some(&self.compiled))?;
            engine.measure(property(c"debug.grainlegit.stages").as_deref() == Some("1"));
            log(&format!(
                "{}: {:?} {}x{}, clock control {}, ready in {} ms",
                adapter.get_info().name,
                config.format,
                size[0],
                size[1],
                engine.has_clock(),
                start.elapsed().as_millis()
            ));
            self.gpu = Some(Gpu {
                instance,
                adapter,
                engine,
            });
            self.upload();
        }
        let Gpu { engine, .. } = self.gpu.as_ref().expect("opened above");
        surface.configure(engine.device(), &config);
        Ok(Screen {
            surface,
            config,
            _window: window,
        })
    }

    fn draw(&mut self) -> Result<Option<Grain>, String> {
        let (Some(screen), Some(Gpu { engine, .. }), Some(scene)) =
            (&mut self.screen, &mut self.gpu, &self.scene)
        else {
            return Ok(None);
        };
        let [width, height] = scene.view.viewport;
        if [screen.config.width, screen.config.height] != [width, height] {
            [screen.config.width, screen.config.height] = [width, height];
            screen.surface.configure(engine.device(), &screen.config);
        }
        let start = Instant::now();
        // A photo appears with its real grain, as it did beside the last one.
        let live = !self.fresh && self.moved.elapsed() < REFINE_DELAY;
        let grain = engine.develop(scene, live)?;
        if grain != Grain::Stopped && scene.page.is_none() {
            self.fresh = false;
        }
        let film = start.elapsed();
        if grain != Grain::Stopped {
            use wgpu::CurrentSurfaceTexture::{Lost, Outdated, Suboptimal, Success};
            let waiting = span("wait for screen");
            let texture = match screen.surface.get_current_texture() {
                Outdated | Lost => {
                    screen.surface.configure(engine.device(), &screen.config);
                    screen.surface.get_current_texture()
                }
                texture => texture,
            };
            drop(waiting);
            let texture = match texture {
                Success(texture) | Suboptimal(texture) => texture,
                status => return Err(format!("no surface texture: {status:?}")),
            };
            engine.paint(scene, &texture.texture.create_view(&Default::default()));
            let _span = span("present");
            engine.queue().present(texture);
        }
        self.timing
            .add(grain, scene.page.is_some(), film, engine.stages());
        if grain != Grain::Stopped
            && let Some(touched) = self.touched.take()
            && grain == Grain::Live
        {
            self.timing.touch.push((now() - touched) * 1000.0);
        }
        Ok(Some(grain))
    }
}

/// Logs how fast frames follow each other while a slider or the gallery moves.
#[derive(Default)]
struct Timing {
    last: Option<Instant>,
    film: Vec<f64>,
    interval: Vec<f64>,
    /// From the last touch until its frame is on its way to the display.
    touch: Vec<f64>,
    /// How long the GPU worked on each stage of the frames, if that is measured.
    stages: BTreeMap<&'static str, Vec<f64>>,
}

impl Timing {
    fn add(&mut self, grain: Grain, page: bool, film: Duration, stages: &[(&'static str, f64)]) {
        const STILL: Duration = Duration::from_millis(100);
        let now = Instant::now();
        if self.last.is_some_and(|last| now - last > STILL) {
            self.report();
        }
        let film = film.as_secs_f64() * 1000.0;
        if grain == Grain::Live || page {
            if let Some(last) = self.last.replace(now) {
                self.interval.push((now - last).as_secs_f64() * 1000.0);
            }
            self.film.push(film);
            for (stage, time) in stages {
                self.stages.entry(stage).or_default().push(*time);
            }
            return;
        }
        if grain == Grain::Exact && film > 12.0 {
            let stages = stages
                .iter()
                .map(|(stage, time)| format!("; {stage} {time:.1}"));
            let stages: String = stages.collect();
            log(&format!("Exact grain in {film:.1} ms{stages}"));
        }
        self.report();
    }

    fn report(&mut self) {
        self.last = None;
        if self.interval.len() >= 20 {
            let summary = |values: &mut Vec<f64>| {
                values.sort_by(f64::total_cmp);
                let at = |share: f64| values[((values.len() - 1) as f64 * share) as usize];
                format!("{:.1} ms median, {:.1} ms p95", at(0.5), at(0.95))
            };
            log(&format!(
                "{} moving frames: film {}; frame to frame {}",
                self.film.len(),
                summary(&mut self.film),
                summary(&mut self.interval)
            ));
            if !self.touch.is_empty() {
                log(&format!("  Touch to frame: {}", summary(&mut self.touch)));
            }
            for (stage, times) in &mut self.stages {
                log(&format!(
                    "  GPU {stage}: {}, {} frames",
                    summary(times),
                    times.len()
                ));
            }
        }
        self.film.clear();
        self.interval.clear();
        self.stages.clear();
        self.touch.clear();
    }
}
