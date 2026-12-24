//! What was removed from a photo, and what covers it.

use crate::detail;
use crate::source::{Overlay, OverlayGrain};
use std::sync::Arc;

/// RGBA pixels of a photo.
#[derive(Clone, Copy)]
pub struct Pixels<'a> {
    pub extent: [u32; 2],
    pub rgba: &'a [u8],
    /// The part of the photo that they show: left, top, right and bottom.
    pub region: [u32; 4],
    /// What was removed from the photo, the oldest first.
    pub patches: &'a [Patch],
}

/// Premultiplied RGBA pixels, which the GPU keeps by their name.
pub struct Layer {
    pub name: String,
    pub extent: [u32; 2],
    pub rgba: Vec<u8>,
}

/// Covers a removed object.
#[derive(Clone)]
pub struct Patch {
    /// The covered part of the photo: left, top, right and bottom.
    pub bounds: [u32; 4],
    pub fill: Arc<Layer>,
    /// An offset-128 difference to add where the photo is seen large enough.
    pub detail: Option<Arc<Layer>>,
    pub seed: u32,
    /// White noise of patches from 0.9: shadows, midtones, highlights and chroma.
    pub noise: [f32; 4],
    pub grain: Option<PatchGrain>,
}

/// Grain to add over a patch, in byte values, as [crate::refine] measures it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatchGrain {
    /// Photo pixels per pixel of the finest grain.
    pub unit: f32,
    /// By size, then channel, for a patch without its detail layer.
    pub plain: [f32; 12],
    /// The same with the detail layer.
    pub detailed: [f32; 12],
    /// The lower triangle of the Cholesky factor of the channels' correlation.
    pub mix: [f32; 6],
    pub tone_mean: f32,
    pub tone_slope: f32,
}

impl Patch {
    /// Where the patch is on these pixels.
    pub fn seen<'a>(
        &self,
        pixels: &Pixels,
        fill: &'a wgpu::Texture,
        detail: Option<&'a wgpu::Texture>,
    ) -> Overlay<'a> {
        let scale = pixels.scale();
        let [left, top, right, bottom] = self.bounds;
        let place = |value: u32, axis: usize| {
            (f64::from(value) - f64::from(pixels.region[axis])) as f32 * scale[axis]
        };
        let amplitudes = self.grain.map(|grain| {
            let amplitudes = if detail.is_some() {
                grain.detailed
            } else {
                grain.plain
            };
            (grain, amplitudes)
        });
        let grain = match amplitudes {
            Some((grain, amplitudes)) if amplitudes.iter().any(|&v| v >= 0.05) => {
                let [r, gr, gg, br, bg, bb] = grain.mix;
                OverlayGrain {
                    unit: grain.unit,
                    tone_mean: grain.tone_mean,
                    tone_slope: grain.tone_slope,
                    amplitudes: std::array::from_fn(|band| {
                        let [r, g, b] = std::array::from_fn(|c| amplitudes[3 * band + c]);
                        [r, g, b, 0.0]
                    }),
                    mix: [[r, 0.0, 0.0, 0.0], [gr, gg, 0.0, 0.0], [br, bg, bb, 0.0]],
                    normalization: detail::normalization(),
                }
            }
            _ => OverlayGrain {
                normalization: [1.0; 4],
                ..Default::default()
            },
        };
        let noise = self.grain.is_none() && self.noise.iter().any(|&v| v >= 0.4);
        Overlay {
            fill,
            detail,
            destination: [
                place(left, 0),
                place(top, 1),
                place(right, 0),
                place(bottom, 1),
            ],
            noise: if noise { self.noise } else { [0.0; 4] },
            seed: self.seed,
            grain,
        }
    }
}

impl Pixels<'_> {
    /// Pixels per pixel of the photo.
    pub fn scale(&self) -> [f32; 2] {
        [0, 1].map(|i| self.extent[i] as f32 / (self.region[i + 2] - self.region[i]) as f32)
    }
}
