//! Measures how long the GPU works on each stage of a render.
//!
//! The time until a render completes also has the wait for the frames before it, so it says little
//! about the stages.

use std::cell::{Cell, RefCell};

const MARKS: u32 = 32;
const BYTES: u64 = MARKS as u64 * 8;

/// What a device needs for this.
pub const FEATURES: wgpu::Features =
    wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);

pub struct Timer {
    marks: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    readable: wgpu::Buffer,
    /// Milliseconds per tick.
    tick: f64,
    /// The stage that ended at each mark after the first.
    stages: RefCell<Vec<&'static str>>,
    running: Cell<bool>,
}

impl Timer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(FEATURES) {
            return None;
        }
        let buffer = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: BYTES,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            marks: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("stages"),
                ty: wgpu::QueryType::Timestamp,
                count: MARKS,
            }),
            resolved: buffer(
                "stage times",
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            ),
            readable: buffer("readable stage times", wgpu::BufferUsages::MAP_READ),
            tick: f64::from(queue.get_timestamp_period()) / 1e6,
            stages: RefCell::default(),
            running: Cell::new(false),
        })
    }

    pub fn begin(&self, encoder: &mut wgpu::CommandEncoder) {
        self.stages.borrow_mut().clear();
        self.running.set(true);
        encoder.write_timestamp(&self.marks, 0);
    }

    /// Everything recorded since the last mark was this stage.
    pub fn mark(&self, encoder: &mut wgpu::CommandEncoder, stage: &'static str) {
        let mut stages = self.stages.borrow_mut();
        let index = stages.len() as u32 + 1;
        if self.running.get() && index < MARKS {
            encoder.write_timestamp(&self.marks, index);
            stages.push(stage);
        }
    }

    pub fn end(&self, encoder: &mut wgpu::CommandEncoder) {
        self.running.set(false);
        let count = self.stages.borrow().len() as u32 + 1;
        encoder.resolve_query_set(&self.marks, 0..count, &self.resolved, 0);
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &self.readable, 0, BYTES);
    }

    /// Milliseconds of each stage, once the GPU has finished the render.
    pub fn read(&self, device: &wgpu::Device) -> Vec<(&'static str, f64)> {
        let slice = self.readable.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::Poll);
        let Ok(bytes) = slice.get_mapped_range() else {
            return Vec::new();
        };
        let at = |index: usize| {
            let bytes = bytes[8 * index..][..8].try_into().expect("8 bytes");
            u64::from_le_bytes(bytes) as f64 * self.tick
        };
        let stages = self.stages.borrow();
        let times = stages
            .iter()
            .enumerate()
            .map(|(index, stage)| (*stage, at(index + 1) - at(index)))
            .collect();
        drop(bytes);
        self.readable.unmap();
        times
    }
}
