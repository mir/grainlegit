//! Where a photo's pixels come from, and which of them a view needs.

use crate::geometry::{Geometry, Layout, Matrix};
use grainlegit_renderer::trace::span_of;
use grainlegit_renderer::{Edit, Gain, Pixels, Sample, View, white_balance};
use std::sync::{Arc, Mutex};

/// Longest side of the image that the preview develops. At 1600 pixels, an upright 3:4 photo fills a screen that is 1200 pixels
/// wide without being enlarged, which would soften its grain.
pub const PREVIEW_EDGE: u32 = 1600;

pub trait Source: Send + Sync {
    /// Size of the upright photo.
    fn size(&self) -> [u32; 2];

    /// sRGB pixels of a part of the photo (left, top, right, bottom), scaled to `extent`.
    fn decode(&self, region: [u32; 4], extent: [u32; 2]) -> Result<Vec<u8>, String>;

    /// The HDR gain map of the upright photo, if it has one.
    fn gain(&self) -> Option<Gain> {
        None
    }
}

#[derive(Clone)]
pub struct Photo {
    pub source: Arc<dyn Source>,
    pub extent: [u32; 2],
    pub rgba: Arc<Vec<u8>>,
    pub gain: Option<Arc<Gain>>,
    pub seed: u64,
}

/// Shrinks a size to fit into `edge`, but never enlarges it.
pub fn fit(size: [u32; 2], edge: u32) -> [u32; 2] {
    let scale = (f64::from(edge) / f64::from(size[0].max(size[1]))).min(1.0);
    size.map(|v| ((f64::from(v) * scale).round() as u32).max(1))
}

impl Photo {
    pub fn load(source: Arc<dyn Source>, seed: u64) -> Result<Self, String> {
        let size = source.size();
        let extent = fit(size, PREVIEW_EDGE);
        let (rgba, gain) = std::thread::scope(|scope| {
            let gain = scope.spawn(|| source.gain());
            let rgba = source.decode([0, 0, size[0], size[1]], extent);
            (rgba, gain.join().ok().flatten())
        });
        let (rgba, gain) = (Arc::new(rgba?), gain.map(Arc::new));
        Ok(Self {
            source,
            extent,
            rgba,
            gain,
            seed,
        })
    }

    /// Its preview.
    pub fn pixels(&self) -> Pixels<'_> {
        let [width, height] = self.source.size();
        Pixels {
            extent: self.extent,
            rgba: &self.rgba,
            region: [0, 0, width, height],
        }
    }
}

/// From pixels of a scaled-down frame to those of the scaled-down photo.
pub fn preview_matrix(layout: &Layout, extent: [u32; 2], base: [u32; 2]) -> Matrix {
    let ratio = |a: [u32; 2], b: [u32; 2]| {
        Matrix::scale(
            f64::from(a[0]) / f64::from(b[0]),
            f64::from(a[1]) / f64::from(b[1]),
        )
    };
    ratio(layout.output, extent)
        .then(layout.to_photo)
        .then(ratio(base, layout.photo))
}

/// A part of the edited frame in full size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetailKey {
    pub geometry: Geometry,
    /// Left, top, right and bottom in the frame.
    pub area: [u32; 4],
}

pub struct Detail {
    pub key: DetailKey,
    /// Size of the pixels. There are none where the crop lies beside the photo.
    pub extent: [u32; 2],
    pub rgba: Vec<u8>,
    /// The part of the photo that they show.
    pub region: [u32; 4],
    /// From pixels of the area to those above.
    pub matrix: Matrix,
}

/// Turns an image by its EXIF orientation.
pub fn upright([w, h]: [u32; 2], rgba: &[u8], orientation: i32) -> ([u32; 2], Vec<u8>) {
    let extent = if orientation >= 5 { [h, w] } else { [w, h] };
    let mut result = Vec::with_capacity(rgba.len());
    for y in 0..extent[1] {
        for x in 0..extent[0] {
            let [x, y] = match orientation {
                2 => [w - 1 - x, y],
                3 => [w - 1 - x, h - 1 - y],
                4 => [x, h - 1 - y],
                5 => [y, x],
                6 => [y, h - 1 - x],
                7 => [w - 1 - y, h - 1 - x],
                8 => [w - 1 - y, x],
                _ => [x, y],
            };
            let index = (y as usize * w as usize + x as usize) * 4;
            result.extend_from_slice(&rgba[index..index + 4]);
        }
    }
    (extent, result)
}

pub fn load_detail(source: &dyn Source, key: DetailKey) -> Result<Detail, String> {
    let layout = Layout::new(source.size(), &key.geometry);
    let [left, top, ..] = key.area.map(f64::from);
    let Some(region) = layout.photo_region(key.area) else {
        return Ok(Detail {
            key,
            extent: [0, 0],
            rgba: Vec::new(),
            region: [0, 0, 1, 1],
            matrix: Matrix::IDENTITY,
        });
    };
    let extent = [region[2] - region[0], region[3] - region[1]];
    let bytes = u64::from(extent[0]) * u64::from(extent[1]) * 4;
    let _span = span_of("read photo", bytes);
    Ok(Detail {
        key,
        extent,
        rgba: source.decode(region, extent)?,
        region,
        matrix: Matrix::translate(left, top)
            .then(layout.to_photo)
            .then(Matrix::translate(
                -f64::from(region[0]),
                -f64::from(region[1]),
            )),
    })
}

/// The part of the frame that a full-size view needs, unless `shown` has it.
pub fn missing_detail(
    photo: [u32; 2],
    edit: &Edit,
    geometry: Geometry,
    view: &View,
    shown: Option<&DetailKey>,
) -> Option<DetailKey> {
    const SPARE: u32 = 48;
    if view.scale != 1.0 || view.warp.is_some() || view.compare {
        return None;
    }
    let frame = Layout::new(photo, &geometry).output;
    // A photo no larger than its preview has no more detail.
    if frame == fit(frame, PREVIEW_EDGE) {
        return None;
    }
    let padding = edit.padding(frame).ok()?;
    let inset = edit.inset(frame) as f32;
    let area = |margin: u32| {
        let edge = |axis: usize, side: f32| {
            let most = frame[axis] as f32;
            let at = view.center[axis] - inset + side * view.viewport[axis] as f32 / 2.0;
            // A border needs at least the closest pixels of the picture.
            let at = if side < 0.0 {
                at.floor().clamp(0.0, most - 1.0) - margin as f32
            } else {
                at.ceil().clamp(1.0, most) + margin as f32
            };
            at.clamp(0.0, most) as u32
        };
        [edge(0, -1.0), edge(1, -1.0), edge(0, 1.0), edge(1, 1.0)]
    };
    let needed = area(padding);
    let covered = shown.is_some_and(|shown| {
        let area = shown.area;
        shown.geometry == geometry
            && (0..2).all(|i| area[i] <= needed[i] && area[i + 2] >= needed[i + 2])
    });
    let area = area(padding + SPARE);
    (!covered && area[0] < area[2] && area[1] < area[3]).then_some(DetailKey { geometry, area })
}

/// Reads more of a photo than a full-size view asks for, and keeps it for when the view moves on.
/// A decoder has to go through most of a file for any part of it, so more pixels cost little.
pub struct Nearby {
    source: Arc<dyn Source>,
    kept: Mutex<Option<Kept>>,
}

struct Kept {
    region: [u32; 4],
    rgba: Vec<u8>,
}

impl Nearby {
    /// How many pixels to keep, which is all of most photos.
    const LIMIT: u32 = 16_000_000;

    pub fn new(source: Arc<dyn Source>) -> Self {
        Self {
            source,
            kept: Mutex::default(),
        }
    }

    /// Frees the pixels.
    pub fn forget(&self) {
        if let Ok(mut kept) = self.kept.lock() {
            *kept = None;
        }
    }

    /// The part to read for a region: with as much around it on every side as the limit allows.
    fn around([left, top, right, bottom]: [u32; 4], [width, height]: [u32; 2]) -> [u32; 4] {
        let pixels = |w: u32, h: u32| u64::from(w) * u64::from(h);
        if pixels(width, height) <= u64::from(Self::LIMIT) {
            return [0, 0, width, height];
        }
        let [w, h] = [right - left, bottom - top];
        // Solves (w + 2 * margin) * (h + 2 * margin) = LIMIT.
        let half = f64::from(w + h) / 2.0;
        let spare = f64::from(Self::LIMIT) - pixels(w, h) as f64;
        let margin = ((half * half + spare.max(0.0)).sqrt() - half) / 2.0;
        let margin = margin as u32;
        [
            left.saturating_sub(margin),
            top.saturating_sub(margin),
            (right + margin).min(width),
            (bottom + margin).min(height),
        ]
    }
}

impl Source for Nearby {
    fn size(&self) -> [u32; 2] {
        self.source.size()
    }

    fn decode(&self, region: [u32; 4], extent: [u32; 2]) -> Result<Vec<u8>, String> {
        let [left, top, right, bottom] = region;
        if extent != [right - left, bottom - top] {
            return self.source.decode(region, extent);
        }
        let mut kept = self.kept.lock().map_err(|error| error.to_string())?;
        let covers = |[l, t, r, b]: [u32; 4]| l <= left && t <= top && r >= right && b >= bottom;
        if !kept.as_ref().is_some_and(|kept| covers(kept.region)) {
            *kept = None;
            let region = Self::around(region, self.size());
            let extent = [region[2] - region[0], region[3] - region[1]];
            let rgba = self.source.decode(region, extent)?;
            *kept = Some(Kept { region, rgba });
        }
        let Kept { region, rgba } = kept.as_ref().expect("read above");
        let stride = (region[2] - region[0]) as usize * 4;
        let [start, end] = [left, right].map(|x| (x - region[0]) as usize * 4);
        let mut part = Vec::with_capacity((end - start) * (bottom - top) as usize);
        for row in (top - region[1]) as usize..(bottom - region[1]) as usize {
            part.extend_from_slice(&rgba[row * stride..][start..end]);
        }
        Ok(part)
    }
}

/// Pixels that the GPU resamples for a measurement.
pub struct Read {
    pub extent: [u32; 2],
    pub rgba: Vec<u8>,
    /// The part of the photo that they show.
    pub region: [u32; 4],
    pub size: [u32; 2],
    /// From pixels of the result to those above.
    pub matrix: Matrix,
}

/// Answers with RGB pixels.
pub type Reader<'a> = dyn Fn(Read) -> Result<Vec<u8>, String> + 'a;

/// Measures the area around a pixel of the edited frame.
pub fn sample(
    source: &dyn Source,
    geometry: &Geometry,
    at: [u32; 2],
    read: &Reader,
) -> Result<Sample, String> {
    const REACH: u32 = 4;
    let layout = Layout::new(source.size(), geometry);
    let low = at.map(|v| v.saturating_sub(REACH));
    let high: [u32; 2] = std::array::from_fn(|i| (at[i] + 1 + REACH).min(layout.output[i]));
    let area = [low[0], low[1], high[0], high[1]];
    let detail = load_detail(
        source,
        DetailKey {
            geometry: *geometry,
            area,
        },
    )?;
    if detail.rgba.is_empty() {
        return Err("Tap on the photo".into());
    }
    let rgb = read(Read {
        extent: detail.extent,
        rgba: detail.rgba,
        region: detail.region,
        size: [high[0] - low[0], high[1] - low[1]],
        matrix: detail.matrix,
    })?;
    white_balance(&rgb)
}

/// A photo that is already in memory.
pub struct Memory {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

impl Source for Memory {
    fn size(&self) -> [u32; 2] {
        self.size
    }

    fn decode(
        &self,
        [left, top, right, bottom]: [u32; 4],
        extent: [u32; 2],
    ) -> Result<Vec<u8>, String> {
        let step = |from: u32, to: u32, count: u32, index: u32| {
            from + (u64::from(to - from) * u64::from(2 * index + 1) / u64::from(2 * count)) as u32
        };
        let mut rgba = Vec::with_capacity(extent[0] as usize * extent[1] as usize * 4);
        for y in 0..extent[1] {
            for x in 0..extent[0] {
                let [x, y] = [
                    step(left, right, extent[0], x),
                    step(top, bottom, extent[1], y),
                ];
                let index = (y as usize * self.size[0] as usize + x as usize) * 4;
                rgba.extend_from_slice(&self.rgba[index..index + 4]);
            }
        }
        Ok(rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn nearby_parts_are_read_once() {
        struct Counted(Memory, AtomicU32);
        impl Source for Counted {
            fn size(&self) -> [u32; 2] {
                self.0.size
            }
            fn decode(&self, region: [u32; 4], extent: [u32; 2]) -> Result<Vec<u8>, String> {
                self.1.fetch_add(1, Ordering::Relaxed);
                self.0.decode(region, extent)
            }
        }
        let size = [6000, 4000];
        let rgba = (0..size[0] * size[1]).flat_map(u32::to_le_bytes).collect();
        let source = Arc::new(Counted(Memory { size, rgba }, AtomicU32::new(0)));
        let nearby = Nearby::new(source.clone());
        // Each region, and how often the file was read after it.
        for (region, reads) in [
            ([1000, 1000, 2200, 3000], 1),
            ([1300, 900, 2500, 2900], 1),
            ([0, 0, 1200, 2000], 1),
            ([4800, 2000, 6000, 4000], 2),
        ] {
            let extent = [region[2] - region[0], region[3] - region[1]];
            let part = nearby.decode(region, extent).unwrap();
            assert_eq!(source.1.load(Ordering::Relaxed), reads, "{region:?}");
            assert!(
                part == source.0.decode(region, extent).unwrap(),
                "{region:?}"
            );
        }
        let kept = nearby.kept.lock().unwrap();
        assert!(kept.as_ref().unwrap().rgba.len() <= Nearby::LIMIT as usize * 4);
    }

    #[test]
    fn orientations_follow_exif() {
        // 0 1 2
        // 3 4 5
        let rgba: Vec<u8> = (0..6).flat_map(|i| [i; 4]).collect();
        let turned = |orientation| {
            let (extent, rgba) = upright([3, 2], &rgba, orientation);
            let values: Vec<u8> = rgba.iter().step_by(4).copied().collect();
            (extent, values)
        };
        assert_eq!(turned(1), ([3, 2], vec![0, 1, 2, 3, 4, 5]));
        assert_eq!(turned(3), ([3, 2], vec![5, 4, 3, 2, 1, 0]));
        // 6: the camera's top is on the right, so the photo turns clockwise.
        assert_eq!(turned(6), ([2, 3], vec![3, 0, 4, 1, 5, 2]));
        assert_eq!(turned(8), ([2, 3], vec![2, 5, 1, 4, 0, 3]));
        assert_eq!(turned(5), ([2, 3], vec![0, 3, 1, 4, 2, 5]));
        assert_eq!(turned(7), ([2, 3], vec![5, 2, 4, 1, 3, 0]));
    }
}
