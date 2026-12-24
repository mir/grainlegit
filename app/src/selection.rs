//! What to remove: a mask over the edited frame.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Longest side of the mask.
const EDGE: f32 = 2048.0;
const HISTORY: usize = 20;

/// How likely each part of the frame shows an object, as logits in rows of `size`.
pub struct Segmentation {
    pub size: usize,
    pub logits: Vec<f32>,
    /// Whether there is an object at all.
    pub found: bool,
}

/// Coverage from 0 to 255. Each change has another version.
#[derive(Clone, Debug)]
pub struct Mask {
    pub version: u64,
    pub extent: [u32; 2],
    pub coverage: Arc<Vec<u8>>,
}

impl PartialEq for Mask {
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
    }
}

fn version() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

struct Stroke {
    last: [f32; 2],
    radius: f32,
    add: bool,
}

pub struct Selection {
    /// Size of the edited frame.
    pub frame: [u32; 2],
    /// Pixels of the mask per pixel of the frame.
    pub scale: f32,
    pub mask: Mask,
    /// Left, top, right and bottom of what is selected, in the frame.
    pub bounds: Option<[u32; 4]>,
    history: Vec<Arc<Vec<u8>>>,
    stroke: Option<Stroke>,
}

impl Selection {
    pub fn new(frame: [u32; 2]) -> Self {
        let scale = (EDGE / frame[0].max(frame[1]) as f32).min(1.0);
        let extent = frame.map(|v| ((v as f32 * scale).round() as u32).max(1));
        Self {
            frame,
            scale,
            mask: Mask {
                version: version(),
                extent,
                coverage: Arc::new(vec![0; extent[0] as usize * extent[1] as usize]),
            },
            bounds: None,
            history: Vec::new(),
            stroke: None,
        }
    }

    fn checkpoint(&mut self) {
        self.history.push(self.mask.coverage.clone());
        if self.history.len() > HISTORY {
            self.history.remove(0);
        }
    }

    fn set(&mut self, coverage: Arc<Vec<u8>>) {
        self.mask.coverage = coverage;
        self.mask.version = version();
        self.bounds = self.measure();
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn undo(&mut self) {
        self.stroke = None;
        if let Some(coverage) = self.history.pop() {
            self.set(coverage);
        }
    }

    pub fn clear(&mut self) {
        self.checkpoint();
        self.set(Arc::new(vec![0; self.mask.coverage.len()]));
    }

    /// Forgets everything, after its content was removed.
    pub fn reset(&mut self) {
        self.stroke = None;
        self.history.clear();
        self.set(Arc::new(vec![0; self.mask.coverage.len()]));
    }

    pub fn painting(&self) -> bool {
        self.stroke.is_some()
    }

    /// Starts a stroke at a point of the frame, with a radius in its pixels.
    pub fn begin(&mut self, at: [f32; 2], radius: f32, add: bool) {
        self.checkpoint();
        let last = at.map(|v| v * self.scale);
        let radius = radius * self.scale;
        self.stroke = Some(Stroke { last, radius, add });
        self.extend(at);
    }

    pub fn extend(&mut self, at: [f32; 2]) {
        let Some(stroke) = &mut self.stroke else {
            return;
        };
        let from = stroke.last;
        let to = at.map(|v| v * self.scale);
        stroke.last = to;
        let (radius, add) = (stroke.radius, stroke.add);
        let [width, height] = self.mask.extent.map(|v| v as usize);
        let range = |axis: usize, size: usize| {
            let low = from[axis].min(to[axis]) - radius - 1.0;
            let high = from[axis].max(to[axis]) + radius + 1.0;
            (low.max(0.0) as usize).min(size)..(high.max(0.0) as usize + 1).min(size)
        };
        let along = [to[0] - from[0], to[1] - from[1]];
        let length = (along[0] * along[0] + along[1] * along[1]).max(1e-6);
        let coverage = Arc::make_mut(&mut self.mask.coverage);
        for y in range(1, height) {
            for x in range(0, width) {
                let start = [x as f32 + 0.5 - from[0], y as f32 + 0.5 - from[1]];
                let share = ((start[0] * along[0] + start[1] * along[1]) / length).clamp(0.0, 1.0);
                let gap = (start[0] - share * along[0]).hypot(start[1] - share * along[1]);
                let painted = ((radius - gap + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                let pixel = &mut coverage[y * width + x];
                *pixel = if add {
                    painted.max(*pixel)
                } else {
                    (255 - painted).min(*pixel)
                };
            }
        }
        self.mask.version = version();
    }

    pub fn end(&mut self) {
        if self.stroke.take().is_some() {
            self.bounds = self.measure();
        }
    }

    /// Takes back a stroke that turned out to be another gesture.
    pub fn cancel(&mut self) {
        if self.stroke.is_some() {
            self.undo();
        }
    }

    /// Adds an object.
    pub fn add(&mut self, found: &Segmentation) {
        self.checkpoint();
        let size = found.size;
        let likely: Vec<f32> = found
            .logits
            .iter()
            .map(|logit| 255.0 / (1.0 + (-logit).exp()))
            .collect();
        let [width, height] = self.mask.extent.map(|v| v as usize);
        let place = |at: usize, count: usize| {
            let at = (at as f32 + 0.5) * size as f32 / count as f32 - 0.5;
            let at = at.clamp(0.0, (size - 1) as f32);
            let low = at as usize;
            (low, (low + 1).min(size - 1), at - low as f32)
        };
        let columns: Vec<_> = (0..width).map(|x| place(x, width)).collect();
        let coverage = Arc::make_mut(&mut self.mask.coverage);
        for (y, row) in coverage.chunks_exact_mut(width).enumerate() {
            let (top, bottom, down) = place(y, height);
            for (pixel, &(left, right, across)) in row.iter_mut().zip(&columns) {
                let value = |y: usize| {
                    likely[y * size + left] * (1.0 - across) + likely[y * size + right] * across
                };
                let likely = value(top) * (1.0 - down) + value(bottom) * down;
                // A soft step around one half, for a smooth outline.
                *pixel = (((likely - 112.0) * 8.0).clamp(0.0, 255.0) as u8).max(*pixel);
            }
        }
        self.mask.version = version();
        self.bounds = self.measure();
    }

    fn measure(&self) -> Option<[u32; 4]> {
        let width = self.mask.extent[0] as usize;
        let mut found: Option<[usize; 4]> = None;
        for (y, row) in self.mask.coverage.chunks_exact(width).enumerate() {
            let Some(left) = row.iter().position(|&v| v >= 128) else {
                continue;
            };
            let right = row.iter().rposition(|&v| v >= 128).unwrap_or(left);
            let [l, t, r, _] = found.unwrap_or([left, y, right, y]);
            found = Some([l.min(left), t, r.max(right), y]);
        }
        let [left, top, right, bottom] = found?;
        let low = |v: usize| (v as f32 / self.scale).floor() as u32;
        let high = |v: usize| ((v + 1) as f32 / self.scale).ceil() as u32;
        Some([
            low(left),
            low(top),
            high(right).min(self.frame[0]),
            high(bottom).min(self.frame[1]),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strokes_add_and_subtract() {
        let mut selection = Selection::new([400, 300]);
        selection.begin([100.0, 100.0], 10.0, true);
        selection.extend([200.0, 100.0]);
        selection.end();
        assert_eq!(selection.bounds, Some([90, 90, 210, 110]));
        selection.begin([200.0, 100.0], 30.0, false);
        selection.end();
        assert_eq!(selection.bounds, Some([90, 90, 172, 110]));
        selection.begin([10.0, 10.0], 5.0, true);
        selection.cancel();
        assert_eq!(selection.bounds, Some([90, 90, 172, 110]));
        selection.undo();
        assert_eq!(selection.bounds, Some([90, 90, 210, 110]));
        selection.undo();
        assert_eq!((selection.bounds, selection.can_undo()), (None, false));
    }

    #[test]
    fn an_object_scales_to_the_frame() {
        let mut selection = Selection::new([8000, 4000]);
        assert_eq!(selection.mask.extent, [2048, 1024]);
        let logits = (0..64 * 64).map(|i| {
            let inside = (16..32).contains(&(i % 64)) && (16..32).contains(&(i / 64));
            if inside { 9.0 } else { -9.0 }
        });
        selection.add(&Segmentation {
            size: 64,
            logits: logits.collect(),
            found: true,
        });
        let [left, top, right, bottom] = selection.bounds.unwrap();
        for (found, expected) in [(left, 2000), (top, 1000), (right, 4000), (bottom, 2000)] {
            assert!(found.abs_diff(expected) < 30, "{found} is not {expected}");
        }
    }
}
