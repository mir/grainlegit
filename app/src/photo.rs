//! Where a photo's pixels come from, and which of them a view needs.

use crate::geometry::{Geometry, Layout, Matrix};
use crate::removal::{Baked, Read, Reader};
use crate::retouch::Retouch;
use crate::state::Sample;
use grainlegit_renderer::embed;
use std::sync::Arc;

/// Longest side of the image that the preview develops.
pub const PREVIEW_EDGE: u32 = 1536;

/// How much brighter than its pixels each part of an HDR photo is.
pub struct Gain {
    pub extent: [u32; 2],
    pub rgba: Vec<u8>,
    /// The lowest gain, the highest gain and the gamma of each channel.
    pub ratios: [f32; 9],
}

pub trait Source: Send + Sync {
    /// Size of the upright photo.
    fn size(&self) -> [u32; 2];

    /// sRGB pixels of a part of the photo (left, top, right, bottom), scaled to `extent`.
    fn decode(&self, region: [u32; 4], extent: [u32; 2]) -> Result<Vec<u8>, String>;

    /// The HDR gain map of the upright photo, if it has one.
    fn gain(&self) -> Option<Gain> {
        None
    }

    /// The grain in its pixels, if this app exported it.
    fn baked(&self) -> Option<Baked> {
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

/// Measures the area around a pixel of the edited frame.
pub fn sample(
    source: &dyn Source,
    geometry: &Geometry,
    retouches: &[Retouch],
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
    let rgb = read(Read::Photo {
        extent: detail.extent,
        rgba: detail.rgba,
        region: detail.region,
        retouches: retouches.to_vec(),
        size: [high[0] - low[0], high[1] - low[1]],
        matrix: detail.matrix,
    })?;
    let [r, g, b, red, green, blue] = embed::white_balance(&rgb)?;
    Ok(Sample {
        color: [r, g, b],
        gains: [red, green, blue],
    })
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
