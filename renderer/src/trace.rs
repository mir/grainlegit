//! Records what the CPU and the GPU do and when, to find where one of them waits for the other.
//!
//! `scripts/perf` turns the file into a report and a timeline. While nothing is recorded, a
//! span costs one relaxed load, and passes carry no timestamps.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static ON: AtomicBool = AtomicBool::new(false);
static BEGAN: OnceLock<Instant> = OnceLock::new();
/// Counts across devices, of which a bench may have several.
static SUBMISSIONS: AtomicU64 = AtomicU64::new(0);
/// Finished lines for the file.
static LINES: Mutex<String> = Mutex::new(String::new());

/// Records from now on. Call it before the GPU is opened, or only the CPU is recorded.
pub fn start() {
    BEGAN.get_or_init(Instant::now);
    ON.store(true, Ordering::Relaxed);
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Microseconds since the start.
fn now() -> f64 {
    BEGAN.get_or_init(Instant::now).elapsed().as_secs_f64() * 1e6
}

fn line(arguments: std::fmt::Arguments) {
    if let Ok(mut lines) = LINES.lock() {
        let _ = lines.write_fmt(arguments);
        lines.push('\n');
    }
}

/// Adds everything recorded so far to a file.
pub fn save(path: &Path) -> std::io::Result<()> {
    let lines = LINES
        .lock()
        .map(|mut lines| std::mem::take(&mut *lines))
        .unwrap_or_default();
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(lines.as_bytes())
}

/// Begins a part of the recording that is reported by itself.
pub fn scenario(name: &str) {
    if on() {
        line(format_args!(r#"["scenario","{name}",{:.1}]"#, now()));
    }
}

/// Begins one of the steps that a scenario repeats.
pub fn step() {
    if on() {
        line(format_args!(r#"["step",{:.1}]"#, now()));
    }
}

/// Work of this thread until it is dropped. Names must not need escapes in JSON.
#[must_use]
pub struct Span {
    name: &'static str,
    bytes: u64,
    start: Option<f64>,
}

pub fn span(name: &'static str) -> Span {
    span_of(name, 0)
}

/// Work that moves or allocates this many bytes.
pub fn span_of(name: &'static str, bytes: u64) -> Span {
    Span {
        name,
        bytes,
        start: on().then(now),
    }
}

impl Span {
    /// Says how much it was, if that shows only later.
    pub fn bytes(&mut self, bytes: u64) {
        self.bytes = bytes;
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            let thread = std::thread::current();
            line(format_args!(
                r#"["cpu","{}","{}",{start:.1},{:.1},{}]"#,
                thread.name().unwrap_or("main"),
                self.name,
                now(),
                self.bytes
            ));
        }
    }
}

const MARKS: u32 = wgpu::QUERY_SET_MAX_QUERIES;
const BYTES: u64 = MARKS as u64 * 8;

struct Pass {
    name: &'static str,
    /// Bytes of the textures bound to it.
    bound: u64,
    submission: u64,
}

struct Recorder {
    device: wgpu::Device,
    queue: wgpu::Queue,
    marks: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    readable: wgpu::Buffer,
    /// Microseconds per tick.
    tick: f64,
    /// Passes since the last [Passes::collect], each with two marks.
    passes: Vec<Pass>,
    /// How many of them were submitted.
    sent: usize,
    lost: u64,
}

/// When the GPU works on each pass, if that is recorded.
#[derive(Default)]
pub struct Passes(Option<RefCell<Recorder>>);

/// Where a pass writes its times.
pub struct Marks {
    set: wgpu::QuerySet,
    first: u32,
}

impl Marks {
    pub fn compute(&self) -> wgpu::ComputePassTimestampWrites<'_> {
        wgpu::ComputePassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(self.first),
            end_of_pass_write_index: Some(self.first + 1),
        }
    }

    pub fn render(&self) -> wgpu::RenderPassTimestampWrites<'_> {
        wgpu::RenderPassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(self.first),
            end_of_pass_write_index: Some(self.first + 1),
        }
    }
}

impl Passes {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        if !on() || !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return Self(None);
        }
        let buffer = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: BYTES,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self(Some(RefCell::new(Recorder {
            marks: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("pass times"),
                ty: wgpu::QueryType::Timestamp,
                count: MARKS,
            }),
            resolved: buffer(
                "pass times",
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            ),
            readable: buffer("readable pass times", wgpu::BufferUsages::MAP_READ),
            tick: f64::from(queue.get_timestamp_period()) / 1e3,
            device: device.clone(),
            queue: queue.clone(),
            passes: Vec::new(),
            sent: 0,
            lost: 0,
        })))
    }

    /// The marks for a pass that is about to be recorded.
    pub fn pass(&self, name: &'static str, bound: impl FnOnce() -> u64) -> Option<Marks> {
        let mut recorder = self.0.as_ref()?.borrow_mut();
        let first = recorder.passes.len() as u32 * 2;
        if first + 2 > MARKS {
            recorder.lost += 1;
            return None;
        }
        recorder.passes.push(Pass {
            name,
            bound: bound(),
            submission: 0,
        });
        Some(Marks {
            set: recorder.marks.clone(),
            first,
        })
    }

    /// Everything recorded since the last submission is submitted now. Returns its number.
    pub fn submit(&self) -> u64 {
        let Some(recorder) = &self.0 else {
            return 0;
        };
        let recorder = &mut *recorder.borrow_mut();
        let submission = SUBMISSIONS.fetch_add(1, Ordering::Relaxed) + 1;
        for pass in &mut recorder.passes[recorder.sent..] {
            pass.submission = submission;
        }
        recorder.sent = recorder.passes.len();
        line(format_args!(r#"["submit",{},{:.1}]"#, submission, now()));
        submission
    }

    /// The CPU knows now that the GPU has finished this submission.
    pub fn done(&self, submission: u64) {
        if self.0.is_some() {
            line(format_args!(r#"["done",{submission},{:.1}]"#, now()));
        }
    }

    /// Forgets the passes of an encoder that was dropped. Nothing wrote their marks, and a GPU may
    /// wait forever for those.
    pub fn abandon(&self) {
        if let Some(recorder) = &self.0 {
            let recorder = &mut *recorder.borrow_mut();
            recorder.passes.truncate(recorder.sent);
        }
    }

    /// Reads the times if there is not much room left for more. Call it while no encoder is open.
    pub fn collect_if_full(&self) {
        let full = |recorder: &RefCell<Recorder>| {
            recorder.borrow().passes.len() * 2 > MARKS as usize / 4 * 3
        };
        if self.0.as_ref().is_some_and(full) {
            self.collect();
        }
    }

    /// Reads the times of all submitted passes, which waits for the GPU.
    pub fn collect(&self) {
        let Some(recorder) = &self.0 else {
            return;
        };
        let recorder = &mut *recorder.borrow_mut();
        let _span = span("trace");
        if std::mem::take(&mut recorder.lost) > 0 {
            line(format_args!(r#"["lost"]"#));
        }
        let count = recorder.sent as u32 * 2;
        if count == 0 {
            return;
        }
        // Metal may read the marks before a pass that still runs has written them.
        let _ = recorder.device.poll(wgpu::PollType::wait_indefinitely());
        let mut encoder = recorder.device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(&recorder.marks, 0..count, &recorder.resolved, 0);
        encoder.copy_buffer_to_buffer(&recorder.resolved, 0, &recorder.readable, 0, BYTES);
        recorder.queue.submit([encoder.finish()]);
        let slice = recorder.readable.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = recorder.device.poll(wgpu::PollType::wait_indefinitely());
        if let Ok(bytes) = slice.get_mapped_range() {
            let ticks: Vec<u64> = bytes
                .chunks_exact(8)
                .take(count as usize)
                .map(|bytes| u64::from_le_bytes(bytes.try_into().expect("8 bytes")))
                .collect();
            for (pass, times) in recorder.passes.iter().zip(ticks.chunks_exact(2)) {
                let [start, end] = [times[0], times[1]].map(|tick| tick as f64 * recorder.tick);
                line(format_args!(
                    r#"["gpu",{},"{}",{start:.2},{end:.2},{}]"#,
                    pass.submission, pass.name, pass.bound
                ));
            }
        }
        recorder.readable.unmap();
        recorder.passes.drain(..recorder.sent);
        recorder.sent = 0;
    }
}
