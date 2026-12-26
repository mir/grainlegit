//! The GPU device, and what every stage of the renderer needs from it.

use crate::compiled::Compiled;
use crate::timer::{self, Timer};
use crate::trace::{self, Passes, span, span_of};
use crate::tune;
use bytemuck::Pod;
use std::cell::{Cell, RefCell};
use std::num::NonZeroU64;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use wgpu::util::DeviceExt;
use wgpu::{BindingResource as Resource, TextureFormat, TextureUsages as Usage};

pub const COLOR: TextureFormat = TextureFormat::Rgba8Unorm;
pub const LIGHT: TextureFormat = TextureFormat::Rgba32Float;
/// Linear light before the film, and the density of its layers.
pub const SIGNED: TextureFormat = TextureFormat::Rgba8Snorm;
pub const LINEAR: TextureFormat = TextureFormat::Rgba16Float;
/// How much memory plates that are waiting for reuse may hold.
const SPARE_LIGHT_BYTES: u64 = 192 * 1024 * 1024;

/// Set from any thread to abandon an interruptible render at its next stage.
static INTERRUPT: AtomicBool = AtomicBool::new(false);
/// The error of a render abandoned through [interrupt].
pub const INTERRUPTED: &str = "Render interrupted";
pub const SUBMIT_FAILED: &str = "The GPU did not accept the work";

/// Blocks until the GPU has finished a submission.
pub fn wait_for(submission: wgpu::SubmissionIndex) -> wgpu::PollType {
    wgpu::PollType::Wait {
        submission_index: Some(submission),
        timeout: None,
    }
}

/// Called from any thread. Stops an exact render at its next stage, or allows the next one to run.
pub fn interrupt(stop: bool) {
    INTERRUPT.store(stop, Ordering::SeqCst);
}

/// A texture of transmitted light. The GPU works in submission order, so once nothing else holds
/// one it can be written again, even while earlier work still reads it.
pub type Light = Rc<wgpu::TextureView>;

/// An 8-bit colour texture written by one stage and read by the next.
pub type Target = (wgpu::Texture, wgpu::TextureView);

/// Work that the GPU has, and the number that a recording knows it by.
pub struct Submission {
    /// None in a browser, where nothing can wait for it.
    index: Option<wgpu::SubmissionIndex>,
    number: u64,
}

/// Pixels on their way from the GPU.
pub struct Reading {
    buffer: wgpu::Buffer,
    stride: u32,
    size: [u32; 2],
}

impl Reading {
    /// Calls back once [Self::rgb] can read them.
    pub fn when_ready(&self, ready: impl FnOnce(Result<(), String>) + wgpu::WasmNotSend + 'static) {
        self.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                ready(result.map_err(|error| error.to_string()));
            });
    }

    pub fn rgb(self) -> Result<Vec<u8>, String> {
        let rgba = self
            .buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|error| error.to_string())?;
        let _span = span_of("read back pixels", rgba.len() as u64);
        let [width, height] = self.size.map(|side| side as usize);
        let mut pixels = Vec::with_capacity(width * height * 3);
        for row in rgba.chunks_exact(self.stride as usize) {
            for pixel in row[..width * 4].chunks_exact(4) {
                pixels.extend_from_slice(&pixel[..3]);
            }
        }
        Ok(pixels)
    }
}

pub struct Kernel {
    name: &'static str,
    pub layout: wgpu::BindGroupLayout,
    pub pipeline: wgpu::ComputePipeline,
}

impl Kernel {
    pub fn new(
        gpu: &Gpu,
        module: &wgpu::ShaderModule,
        entry: &'static str,
        bindings: &[(u32, wgpu::BindingType)],
    ) -> Self {
        let device = &gpu.device;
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
            cache: gpu.cache(),
        });
        Self {
            name: entry,
            layout,
            pipeline,
        }
    }

    pub fn run(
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
        let groups = [
            extent.width.div_ceil(8),
            extent.height.div_ceil(8),
            extent.depth_or_array_layers,
        ];
        self.dispatch(gpu, encoder, &bindings, &[], groups, &|| {
            let bytes = |entry: &wgpu::BindGroupEntry| match &entry.resource {
                Resource::TextureView(view) => texture_bytes(view.texture()),
                _ => 0,
            };
            entries.iter().map(bytes).sum()
        });
    }

    /// Records a pass that reads and writes this many `bytes` of images.
    pub fn dispatch(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        bindings: &wgpu::BindGroup,
        offsets: &[u32],
        groups: [u32; 3],
        bytes: &dyn Fn() -> u64,
    ) {
        let work = Work {
            name: self.name,
            pipeline: self.pipeline.clone(),
            bindings: bindings.clone(),
            offsets: offsets.to_vec(),
            groups,
            bytes: if trace::on() { bytes() } else { 0 },
        };
        work.record(gpu, encoder, work.name, 1);
        if tune::captures(self.name) {
            // The largest one, because the others are for charts or the end of a photo.
            let mut captured = gpu.captured.borrow_mut();
            let size = |work: &Work| work.groups.iter().map(|&n| u64::from(n)).product::<u64>();
            if captured
                .as_ref()
                .is_none_or(|last| size(&work) > size(last))
            {
                *captured = Some(work);
            }
        }
    }
}

/// A pass with everything it needs.
pub struct Work {
    name: &'static str,
    pipeline: wgpu::ComputePipeline,
    bindings: wgpu::BindGroup,
    offsets: Vec<u32>,
    groups: [u32; 3],
    bytes: u64,
}

impl Work {
    /// Records it, or only a `share` of its rows.
    fn record(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        name: &'static str,
        share: u32,
    ) {
        let marks = gpu.passes.pass(name, || self.bytes / u64::from(share));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(name),
            timestamp_writes: marks.as_ref().map(trace::Marks::compute),
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &self.offsets);
        let [x, y, z] = self.groups;
        pass.dispatch_workgroups(x, y.div_ceil(share), z);
    }
}

fn texture_bytes(texture: &wgpu::Texture) -> u64 {
    let size = texture.size();
    let texels =
        u64::from(size.width) * u64::from(size.height) * u64::from(size.depth_or_array_layers);
    texels * u64::from(texture.format().block_copy_size(None).unwrap_or(0))
}

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Samples between pixels, and repeats those at the edge.
    pub smooth: wgpu::Sampler,
    /// Whether the current render may stop early; see [interrupt].
    pub interruptible: Cell<bool>,
    /// Only on a GPU that can tell the time between passes.
    timer: Option<Timer>,
    pub timed: Cell<bool>,
    compiled: Option<Compiled>,
    pub passes: Rc<Passes>,
    /// The pass that [tune::captures] chose.
    captured: RefCell<Option<Work>>,
    previous_stage: Cell<Option<Submission>>,
    /// Whether [Self::flush] does nothing, because the work is small.
    pub whole: Cell<bool>,
    /// Every plate in use or waiting for reuse, the most recently used last. Allocating these
    /// large textures for each frame took longer than the film simulation itself.
    lights: RefCell<Vec<(wgpu::Extent3d, TextureFormat, Light)>>,
    #[cfg(target_os = "android")]
    clock: Option<crate::clock::Clock>,
}

impl Gpu {
    /// `compiled` is the file for compiled shaders.
    pub async fn new(adapter: &wgpu::Adapter, compiled: Option<&Path>) -> Result<Self, String> {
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
            required_features: optional_features(adapter),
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
        let smooth = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let timer = Timer::new(&device, &queue);
        let compiled = compiled.and_then(|path| Compiled::open(&device, path));
        let passes = Rc::new(Passes::new(&device, &queue));
        Ok(Self {
            device,
            queue,
            smooth,
            interruptible: Cell::new(false),
            timer,
            timed: Cell::new(false),
            compiled,
            passes,
            captured: RefCell::default(),
            previous_stage: Cell::new(None),
            whole: Cell::new(false),
            lights: RefCell::default(),
            #[cfg(target_os = "android")]
            clock,
        })
    }

    /// For every pipeline.
    pub fn cache(&self) -> Option<&wgpu::PipelineCache> {
        self.compiled.as_ref().map(Compiled::cache)
    }

    /// Keeps the shaders compiled so far for the next launch.
    pub fn save_compiled(&self) -> std::io::Result<()> {
        self.compiled.as_ref().map_or(Ok(()), Compiled::save)
    }

    pub fn texture(
        &self,
        extent: wgpu::Extent3d,
        format: TextureFormat,
        label: &str,
        usage: Usage,
    ) -> wgpu::Texture {
        let mut span = span("allocate texture");
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: tune::format(format),
            usage: Usage::TEXTURE_BINDING | usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        span.bytes(texture_bytes(&texture));
        texture
    }

    pub fn image_extent(&self, [width, height]: [u32; 2]) -> Result<wgpu::Extent3d, String> {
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

    pub fn upload_texture(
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
        let _span = span_of("upload pixels", rgba.len() as u64);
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

    pub fn table(&self, label: &str, rows: &[[f32; 4]]) -> wgpu::Buffer {
        self.buffer(
            label,
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(rows),
        )
    }

    /// Submits the work of an encoder, and waits for a part of a texture as RGB.
    pub fn read_rgb_texture(
        &self,
        encoder: wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        area: [u32; 4],
    ) -> Result<Vec<u8>, String> {
        let (reading, submission) = self.start_reading(encoder, texture, area)?;
        let (send, receive) = std::sync::mpsc::channel();
        reading.when_ready(move |result| {
            let _ = send.send(result);
        });
        self.wait(submission)?;
        self.passes.collect_if_full();
        receive.recv().map_err(|error| error.to_string())??;
        reading.rgb()
    }

    /// Submits the work of an encoder, and copies a part of a texture (left, top, width and height)
    /// to where the CPU can read it once that is done.
    pub fn start_reading(
        &self,
        mut encoder: wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        [left, top, width, height]: [u32; 4],
    ) -> Result<(Reading, Submission), String> {
        if width == 0
            || height == 0
            || left.saturating_add(width) > texture.width()
            || top.saturating_add(height) > texture.height()
        {
            return Err("Invalid readback region".into());
        }
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes = u64::from(stride) * u64::from(height);
        let allocating = span_of("allocate readback", bytes);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("photo readback"),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        drop(allocating);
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
        let submission = self.submit(encoder).ok_or(SUBMIT_FAILED)?;
        let reading = Reading {
            buffer: readback,
            stride,
            size: [width, height],
        };
        Ok((reading, submission))
    }

    /// Hands everything recorded in an encoder to the GPU.
    pub fn submit(&self, encoder: wgpu::CommandEncoder) -> Option<Submission> {
        let _span = span("submit");
        let commands = encoder.finish();
        let number = self.passes.submit();
        let index = self.queue.submit([commands]);
        if index.is_none() && !cfg!(target_family = "wasm") {
            return None;
        }
        Some(Submission { index, number })
    }

    /// Blocks until the GPU has finished a submission, except in a browser.
    pub fn wait(&self, submission: Submission) -> Result<(), String> {
        let _span = span("wait for GPU");
        if let Some(index) = submission.index {
            self.device
                .poll(wait_for(index))
                .map_err(|error| format!("GPU completion failed {error:?}"))?;
        }
        self.passes.done(submission.number);
        Ok(())
    }

    pub fn color_target(&self, extent: wgpu::Extent3d) -> Target {
        let usage = Usage::STORAGE_BINDING | Usage::COPY_SRC;
        let texture = self.texture(extent, COLOR, "graded source", usage);
        let view = texture.create_view(&Default::default());
        (texture, view)
    }

    /// Runs the captured pass alone, whole and with a half and a quarter of its rows. A recording
    /// then has the times.
    #[cfg(feature = "tune")]
    pub fn replay(&self, count: u32) -> Result<(), String> {
        let captured = self.captured.borrow();
        let work = captured.as_ref().ok_or("Nothing ran the chosen pass")?;
        let parts = [1, 2, 4].map(|share| {
            // A bench ends soon, and there are few of these.
            let name: &'static str = format!("{} 1/{share}", work.name).leak();
            (name, share)
        });
        for (name, share) in (0..count).flat_map(|_| parts) {
            let mut encoder = self.device.create_command_encoder(&Default::default());
            work.record(self, &mut encoder, name, share);
            self.finish(encoder)?;
        }
        Ok(())
    }

    /// Submits the last work of a render, and waits until the GPU has done it.
    pub fn finish(&self, encoder: wgpu::CommandEncoder) -> Result<(), String> {
        let submission = self.submit(encoder).ok_or(SUBMIT_FAILED)?;
        self.wait(submission)?;
        self.passes.collect_if_full();
        Ok(())
    }

    /// Submits the work recorded so far, so that the GPU can begin with it.
    pub fn send(&self, encoder: &mut wgpu::CommandEncoder) {
        let next = self.device.create_command_encoder(&Default::default());
        self.submit(std::mem::replace(encoder, next));
    }

    /// Submits the work recorded so far and waits for the stage before it. An exact preview takes
    /// tens of milliseconds of GPU time, and the GPU runs work from apps in submission order, so the
    /// UI can only draw between stages that are not yet submitted. Keeping one stage queued stops
    /// the GPU from idling, and dropping its clock, between stages.
    pub fn flush(&self, encoder: &mut wgpu::CommandEncoder) {
        if self.whole.get() {
            return;
        }
        let label = Some("film stage");
        let next = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label });
        let submitted = self.submit(std::mem::replace(encoder, next));
        // A failed wait surfaces again at the final completion wait of the frame.
        if let Some(previous) = self.previous_stage.replace(submitted) {
            let _ = self.wait(previous);
        }
    }

    /// The timer, while somebody wants to know.
    pub fn timer(&self) -> Option<&Timer> {
        self.timer.as_ref().filter(|_| self.timed.get())
    }

    /// Everything recorded since the last mark was this stage.
    pub fn mark(&self, encoder: &mut wgpu::CommandEncoder, stage: &'static str) {
        if let Some(timer) = self.timer() {
            timer.mark(encoder, stage);
        }
    }

    /// Whether the current render should stop.
    pub fn interrupted(&self) -> bool {
        self.interruptible.get() && INTERRUPT.load(Ordering::Relaxed)
    }

    pub fn light(&self, extent: wgpu::Extent3d) -> Light {
        self.pooled(extent, LIGHT)
    }

    pub fn linear(&self, extent: wgpu::Extent3d) -> Light {
        self.pooled(extent, LINEAR)
    }

    /// For shares from 0 to 1.
    pub fn color(&self, extent: wgpu::Extent3d) -> Light {
        self.pooled(extent, COLOR)
    }

    /// For how the threads of a cloth lie.
    pub fn signed(&self, extent: wgpu::Extent3d) -> Light {
        self.pooled(extent, SIGNED)
    }

    fn pooled(&self, extent: wgpu::Extent3d, format: TextureFormat) -> Light {
        let mut lights = self.lights.borrow_mut();
        let spare = |(size, kind, light): &(wgpu::Extent3d, TextureFormat, Light)| {
            *size == extent && *kind == format && Rc::strong_count(light) == 1
        };
        let found = lights.iter().position(spare);
        let item = if let Some(index) = found.filter(|_| !tune::capturing()) {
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
    fn trim(&self, limit: u64) {
        let mut kept = 0;
        let mut lights = self.lights.borrow_mut();
        for index in (0..lights.len()).rev() {
            let (size, format, light) = &lights[index];
            if Rc::strong_count(light) == 1 {
                let texel = match *format {
                    LIGHT => 16,
                    SIGNED => 4,
                    _ => 8,
                };
                let bytes = u64::from(size.width) * u64::from(size.height) * texel;
                if kept + bytes > limit {
                    lights.remove(index);
                } else {
                    kept += bytes;
                }
            }
        }
    }

    /// Holds the GPU's top clock until it is lowered again, where the GPU supports it.
    pub fn raise_clock(&self, _raised: bool) {
        #[cfg(target_os = "android")]
        if let Some(clock) = &self.clock {
            clock.raise(_raised);
        }
    }

    pub fn has_clock(&self) -> bool {
        #[cfg(target_os = "android")]
        return self.clock.is_some();
        #[cfg(not(target_os = "android"))]
        false
    }

    pub fn params(&self, values: &impl Pod) -> wgpu::Buffer {
        self.buffer(
            "render parameters",
            wgpu::BufferUsages::UNIFORM,
            bytemuck::bytes_of(values),
        )
    }

    pub fn buffer(&self, label: &str, usage: wgpu::BufferUsages, contents: &[u8]) -> wgpu::Buffer {
        let _span = span_of("upload buffer", contents.len() as u64);
        self.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                usage,
                contents,
            })
    }
}

/// What makes the renderer faster or measurable, but not every GPU has.
fn optional_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    let features = adapter.features();
    let timer = if features.contains(timer::FEATURES) {
        timer::FEATURES
    } else {
        wgpu::Features::empty()
    };
    let passes = if trace::on() {
        features & wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    };
    timer | passes | features & wgpu::Features::PIPELINE_CACHE
}

pub fn sample(filterable: bool) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}

pub fn write(format: TextureFormat) -> wgpu::BindingType {
    wgpu::BindingType::StorageTexture {
        access: wgpu::StorageTextureAccess::WriteOnly,
        format: tune::format(format),
        view_dimension: wgpu::TextureViewDimension::D2,
    }
}

pub fn uniform(size: usize, has_dynamic_offset: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset,
        min_binding_size: NonZeroU64::new(size as u64),
    }
}

pub fn storage(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

pub fn entry(binding: u32, resource: Resource<'_>) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry { binding, resource }
}
