//! HDR gain maps, which hold the light above white.

use crate::gpu::Gpu;
use bytemuck::{Pod, Zeroable};

/// The most a photo's highlights may exceed white, in stops.
const MAX_STOPS: f32 = 4.0;

// The order is shared with adjust.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub struct GainUniform {
    pub to_map: [[f32; 4]; 3],
    pub low: [f32; 4],
    pub high: [f32; 4],
    pub exponent: [f32; 4],
    pub headroom: [f32; 4],
}

/// A photo's HDR gain map, placed over one of its images.
#[derive(Clone)]
pub struct GainMap {
    pub view: wgpu::TextureView,
    params: GainUniform,
}

impl GainMap {
    /// `to_map` maps pixels of the image to pixels of the map. `ratios` holds the lowest gain, the
    /// highest gain and the gamma of each channel, as in Android's Gainmap.
    pub fn new(map: &wgpu::Texture, to_map: [f32; 9], ratios: [f32; 9]) -> Result<Self, String> {
        let [low, high, gamma] = [0, 3, 6].map(|start| [0, 1, 2].map(|i| ratios[start + i]));
        if !to_map.iter().all(|value| value.is_finite())
            || !ratios.iter().all(|ratio| ratio.is_finite() && *ratio > 0.0)
        {
            return Err("Invalid HDR gain map".into());
        }
        let size = [map.width() as f32, map.height() as f32, 1.0];
        let wide = |[r, g, b]: [f32; 3]| [r, g, b, 0.0];
        Ok(Self {
            view: map.create_view(&Default::default()),
            params: GainUniform {
                to_map: std::array::from_fn(|row| {
                    wide([0, 1, 2].map(|column| to_map[3 * row + column] / size[row]))
                }),
                low: wide(low.map(f32::log2)),
                high: wide(high.map(|ratio| ratio.log2().min(MAX_STOPS))),
                exponent: wide(gamma.map(f32::recip)),
                headroom: [0.0; 4],
            },
        })
    }

    pub fn uniform(&self, stops: f32) -> GainUniform {
        GainUniform {
            headroom: [stops, 0.0, 0.0, 0.0],
            ..self.params
        }
    }
}

/// How much brighter than its pixels each part of an HDR photo is, over the whole upright photo.
#[derive(Clone)]
pub struct Gain {
    pub extent: [u32; 2],
    pub rgba: Vec<u8>,
    /// The lowest gain, the highest gain and the gamma of each channel, as in Android's Gainmap.
    pub ratios: [f32; 9],
}

/// A gain map on the GPU, for all images of its photo.
#[derive(Clone)]
pub struct StoredGain {
    map: wgpu::Texture,
    ratios: [f32; 9],
    photo: [u32; 2],
}

impl StoredGain {
    pub fn new(gpu: &Gpu, gain: &Gain, photo: [u32; 2]) -> Result<Self, String> {
        Ok(Self {
            map: gpu.upload_texture(gain.extent, gain.extent[0] * 4, &gain.rgba)?,
            ratios: gain.ratios,
            photo,
        })
    }

    /// The map over an image, given what turns the image's pixels into those of `region`.
    pub fn place(
        &self,
        matrix: [f32; 9],
        extent: [u32; 2],
        region: [u32; 4],
    ) -> Result<GainMap, String> {
        let map = [self.map.width(), self.map.height()];
        let mut to_map = matrix;
        for axis in 0..2 {
            let step = (region[axis + 2] - region[axis]) as f32 / extent[axis] as f32;
            let scale = map[axis] as f32 / self.photo[axis] as f32;
            for column in 0..3 {
                let place =
                    matrix[3 * axis + column] * step + region[axis] as f32 * matrix[6 + column];
                to_map[3 * axis + column] = place * scale;
            }
        }
        GainMap::new(&self.map, to_map, self.ratios)
    }
}
