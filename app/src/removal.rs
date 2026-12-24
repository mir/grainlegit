//! Removes what is selected: fills a square around it with a model, and keeps the fill as a patch.

use crate::geometry::{Layout, Matrix};
use crate::photo::Source;
use crate::retouch::{Retouch, Store, seed};
use crate::selection::Mask;
use grainlegit_renderer::Edit;
use grainlegit_renderer::embed::{self, Gap};

/// Every model fills a square of this size.
pub const SIDE: usize = 512;
/// Longest side of the square that detail is copied from.
const DETAIL_SIDE: u32 = 3072;

/// Pixels that the GPU resamples, for a model or for measuring.
pub enum Read {
    Photo {
        extent: [u32; 2],
        rgba: Vec<u8>,
        /// The part of the photo that they show.
        region: [u32; 4],
        /// What was already removed.
        retouches: Vec<Retouch>,
        size: [u32; 2],
        /// From pixels of the result to those above.
        matrix: Matrix,
    },
    /// The difference that grain makes to a fill.
    Grain {
        film: Edit,
        seed: u64,
        /// Size of the frame that the grain belongs to.
        frame: [u32; 2],
        rgba: Vec<u8>,
        /// Left, top, width and height of the pixels to read, and of those to develop.
        area: [u32; 4],
        outer: [u32; 4],
        matrix: Matrix,
    },
}

/// Answers with RGB pixels.
pub type Reader<'a> = dyn Fn(Read) -> Result<Vec<u8>, String> + 'a;

/// Reads the whole edited frame, squeezed into a square, for finding objects.
pub fn overview(
    source: &dyn Source,
    layout: &Layout,
    retouches: &[Retouch],
    side: u32,
    read: &Reader,
) -> Result<Vec<u8>, String> {
    let [width, height] = source.size();
    let extent = crate::photo::fit(source.size(), crate::photo::PREVIEW_EDGE);
    let region = [0, 0, width, height];
    let squeeze = layout.output.map(|v| f64::from(v) / f64::from(side));
    let shrink: [f64; 2] =
        std::array::from_fn(|i| f64::from(extent[i]) / f64::from(source.size()[i]));
    read(Read::Photo {
        extent,
        rgba: source.decode(region, extent)?,
        region,
        retouches: retouches.to_vec(),
        size: [side; 2],
        matrix: Matrix::scale(squeeze[0], squeeze[1])
            .then(layout.to_photo)
            .then(Matrix::scale(shrink[0], shrink[1])),
    })
}

/// The grain that a photo was exported with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Baked {
    pub film: Edit,
    pub seed: u64,
}

pub struct Remover<'a> {
    pub source: &'a dyn Source,
    pub layout: Layout,
    pub baked: Option<Baked>,
    pub store: &'a Store,
    pub read: &'a Reader<'a>,
}

/// A square around the selection, ready for any model.
pub struct Prepared {
    /// Left, top, right and bottom in the photo.
    context: [u32; 4],
    /// RGB, [SIDE] pixels wide and high.
    pub rgb: Vec<u8>,
    /// What to fill.
    pub hole: Vec<bool>,
    existing: Vec<Retouch>,
}

impl Remover<'_> {
    /// `bounds` surround the selection in the edited frame. The fill builds on `existing`
    /// removals.
    pub fn prepare(
        &self,
        mask: &Mask,
        bounds: [u32; 4],
        existing: &[Retouch],
    ) -> Result<Prepared, String> {
        let selected = self
            .layout
            .photo_region(bounds)
            .ok_or("The selection is outside the photo")?;
        let context = context_square(selected, self.source.size());
        let hole = self.hole(mask, context);
        if !hole.contains(&true) {
            return Err("Nothing to remove".into());
        }
        // The nearest reduction by a power of two that is still large enough.
        let [width, height] = extent(context);
        let mut sample = 1;
        while width.min(height) / (2 * sample) >= SIDE as u32 {
            sample *= 2;
        }
        Ok(Prepared {
            context,
            rgb: self.surroundings(context, sample, SIDE as u32, existing)?,
            hole,
            existing: existing.to_vec(),
        })
    }

    fn surroundings(
        &self,
        context: [u32; 4],
        sample: u32,
        side: u32,
        existing: &[Retouch],
    ) -> Result<Vec<u8>, String> {
        let extent = extent(context).map(|v| v.div_ceil(sample));
        (self.read)(Read::Photo {
            extent,
            rgba: self.source.decode(context, extent)?,
            region: context,
            retouches: existing.to_vec(),
            size: [side; 2],
            matrix: Matrix::scale(
                f64::from(extent[0]) / f64::from(side),
                f64::from(extent[1]) / f64::from(side),
            ),
        })
    }

    /// The selection as the model sees it, widened to cover the soft edge of the object.
    fn hole(&self, mask: &Mask, context: [u32; 4]) -> Vec<bool> {
        let [left, top, ..] = context.map(f64::from);
        let [width, height] = extent(context).map(f64::from);
        let scale = [0, 1].map(|i| f64::from(mask.extent[i]) / f64::from(self.layout.output[i]));
        let to_mask = Matrix::scale(width / SIDE as f64, height / SIDE as f64)
            .then(Matrix::translate(left, top))
            .then(self.layout.to_photo.inverse())
            .then(Matrix::scale(scale[0], scale[1]));
        let [w, h] = mask.extent.map(i64::from);
        let covered = |x: i64, y: i64| {
            let inside = (0..w).contains(&x) && (0..h).contains(&y);
            let value = inside.then(|| mask.coverage[(y * w + x) as usize]);
            f64::from(value.unwrap_or(0))
        };
        let hole: Vec<bool> = (0..SIDE * SIDE)
            .map(|index| {
                let at = [index % SIDE, index / SIDE].map(|v| v as f64 + 0.5);
                let [x, y] = to_mask.map(at).map(|v| v - 0.5);
                let (left, top) = (x.floor(), y.floor());
                let (fx, fy) = (x - left, y - top);
                let row = |y: i64| {
                    covered(left as i64, y) * (1.0 - fx) + covered(left as i64 + 1, y) * fx
                };
                row(top as i64) * (1.0 - fy) + row(top as i64 + 1) * fy >= 63.5
            })
            .collect();
        widen(&hole, (SIDE as f32 * 0.012).round().max(3.0) as usize)
    }

    /// Keeps a model's fill, which is RGB like [Prepared::rgb]. `refine` also copies fine detail
    /// from around the hole, and measures the grain to add.
    pub fn keep(
        &self,
        prepared: &Prepared,
        fill: &[u8],
        model: &str,
        refine: bool,
    ) -> Result<Retouch, String> {
        let context = prepared.context;
        let alpha = feather(
            &prepared.hole,
            (SIDE as f32 * 0.01).round().max(2.0) as usize,
        );
        // The first and last column and row that the feathered hole touches.
        let mut bounds = [SIDE, SIDE, 0, 0];
        for index in (0..alpha.len()).filter(|&index| alpha[index] > 0.0) {
            let (x, y) = (index % SIDE, index / SIDE);
            let [left, top, right, bottom] = bounds;
            bounds = [left.min(x), top.min(y), right.max(x), bottom.max(y)];
        }
        let [left, top, right, bottom] = bounds;
        let size = [right - left + 1, bottom - top + 1];
        let mut patch = Vec::with_capacity(size[0] * size[1] * 4);
        for y in top..=bottom {
            for index in y * SIDE + left..=y * SIDE + right {
                let alpha = (alpha[index] * 255.0).round();
                let color = &fill[index * 3..index * 3 + 3];
                patch.extend(color.iter().map(|&v| f32::from(v) * alpha / 255.0));
                patch.push(alpha);
            }
        }

        // Stored at twice the model's resolution at most, as drawing scales it anyway.
        let photo = self.source.size();
        let step = extent(context).map(|v| v as f32 / SIDE as f32);
        let low = |at: usize, axis: usize| context[axis] + (at as f32 * step[axis]) as u32;
        let high = |at: usize, axis: usize| {
            let end = ((at + 1) as f32 * step[axis]).ceil() as u32;
            (context[axis] + end).min(photo[axis])
        };
        let corner = [low(left, 0), low(top, 1)];
        let covered = [high(right, 0) - corner[0], high(bottom, 1) - corner[1]];
        let longest = extent(context).into_iter().max().unwrap_or(1) as f32;
        let scale = (2.0 * SIDE as f32 / longest).min(1.0);
        let stored = covered.map(|v| ((v as f32 * scale).round() as u32).max(1));
        let patch = resize(&patch, size.map(|v| v as u32), stored);
        let name = self.store.save(stored, patch)?;
        let mut retouch = Retouch {
            patch: name,
            area: [corner[0], corner[1], covered[0], covered[1]],
            model: model.into(),
            noise: None,
            detail: None,
            grain: None,
            use_detail: true,
            use_grain: true,
        };
        if refine {
            self.refine(prepared, fill, &alpha, bounds, &mut retouch)?;
        }
        Ok(retouch)
    }

    fn refine(
        &self,
        prepared: &Prepared,
        fill: &[u8],
        alpha: &[f32],
        bounds: [usize; 4],
        retouch: &mut Retouch,
    ) -> Result<(), String> {
        let context = prepared.context;
        let [width, height] = extent(context);
        let mut sample = 1;
        while width.max(height) > sample * DETAIL_SIDE {
            sample *= 2;
        }
        let model = SIDE as u32;
        let n = (width.min(height) / sample / model).clamp(1, DETAIL_SIDE / model);
        let unit = (width + height) as f32 / (2 * model * n) as f32;
        let seed = seed(&retouch.patch);
        let [left, top, right, bottom] = bounds;
        let extent = [right - left + 1, bottom - top + 1].map(|v| v as u32 * n);
        if let Some(baked) = &self.baked {
            let corner = [left, top].map(|v| v as u32 * n);
            let rgb = self.baked_grain(baked, fill, context, corner, extent, n, unit, seed)?;
            let rgba = rgb.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]);
            retouch.detail = Some(self.store.save(extent, rgba.collect())?);
            return Ok(());
        }
        let around = self.surroundings(context, sample, model * n, &prepared.existing)?;
        let (detail, grain) = embed::refine(&Gap {
            context: &around,
            n: n as usize,
            fill,
            hole: &prepared.hole,
            alpha,
            bounds,
            unit,
            seed,
        })?;
        retouch.grain = grain;
        retouch.detail = detail
            .map(|rgba| self.store.save(extent, rgba))
            .transpose()?;
        Ok(())
    }

    /// Grain for a fill on an export: the difference between the fill developed with the export's
    /// grain and without. That leaves out the film's tones, which the export already has.
    #[allow(clippy::too_many_arguments)]
    fn baked_grain(
        &self,
        baked: &Baked,
        fill: &[u8],
        context: [u32; 4],
        corner: [u32; 2],
        extent: [u32; 2],
        n: u32,
        unit: f32,
        seed: i32,
    ) -> Result<Vec<u8>, String> {
        let photo = self.source.size();
        let edge = (photo[0].max(photo[1]) as f32 / unit).round().max(1.0) as u32;
        let padding = baked.film.padding([edge; 2])?;
        let local = corner.map(|v| f64::from(v) - f64::from(padding));
        // Grain belongs to a place, so the tile lies where it is in the photo.
        let outer = [0, 1].map(|i| {
            let place = f64::from((context[i] as f32 / unit).round()) + local[i];
            place.max(0.0) as u32
        });
        let size = extent.map(|v| v + 2 * padding);
        let mix = i64::from(seed).wrapping_mul(0x9e37_79b9_7f4a_7c15_u64 as i64) as u64;
        (self.read)(Read::Grain {
            film: baked.film,
            seed: baked.seed ^ mix,
            frame: [edge; 2],
            rgba: fill
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            area: [outer[0] + padding, outer[1] + padding, extent[0], extent[1]],
            outer: [outer[0], outer[1], size[0], size[1]],
            matrix: Matrix::translate(local[0], local[1])
                .then(Matrix::scale(1.0 / f64::from(n), 1.0 / f64::from(n))),
        })
    }
}

fn extent([left, top, right, bottom]: [u32; 4]) -> [u32; 2] {
    [right - left, bottom - top]
}

/// A square around `selected` with room for its surroundings, inside the photo where possible.
fn context_square(selected: [u32; 4], photo: [u32; 2]) -> [u32; 4] {
    let longest = photo[0].max(photo[1]);
    let [width, height] = extent(selected);
    let span = (width.max(height) as f32 * 2.2).round() as u32;
    let mut side = span.max(longest.min(SIDE as u32)).min(longest);
    // Best is a side that shrinks to a multiple of the model's, as resampling would soften the
    // finest grain. It may grow by a third for that, or shrink by a tenth.
    let near = side * 9 / 10..=side * 4 / 3;
    let fits = |v: &u32| near.contains(v) && *v <= photo[0].min(photo[1]);
    if let Some(better) = whole_sides(side).into_iter().flatten().find(fits) {
        side = better;
    }
    let place = |axis: usize| {
        let length = side.min(photo[axis]);
        let center = (selected[axis] + selected[axis + 2]) / 2;
        let start = center.saturating_sub(length / 2).min(photo[axis] - length);
        (start, start + length)
    };
    let ((left, right), (top, bottom)) = (place(0), place(1));
    [left, top, right, bottom]
}

/// Sides near `side` that a reduction by a power of two turns into at least two, and at most six
/// times the model's: the next one up, then the next one down.
fn whole_sides(side: u32) -> [Option<u32>; 2] {
    let model = SIDE as u32;
    if side <= model {
        return [None; 2];
    }
    let mut sample = 1;
    while side > sample * DETAIL_SIDE {
        sample *= 2;
    }
    let cell = model * sample;
    let up = side.div_ceil(cell).max(2) * cell;
    let down = side / cell * cell;
    [Some(up), (down < up && down >= 2 * cell).then_some(down)]
}

/// Widens a mask by a square of this radius.
fn widen(mask: &[bool], radius: usize) -> Vec<bool> {
    let pass = |mask: &[bool], step: usize, across: usize| {
        let mut result = vec![false; mask.len()];
        for line in 0..SIDE {
            // Pixels left to mark after the last one that is set.
            for forward in [true, false] {
                let mut left = 0;
                for i in 0..SIDE {
                    let i = if forward { i } else { SIDE - 1 - i };
                    let index = line * across + i * step;
                    left = if mask[index] {
                        radius + 1
                    } else {
                        left.saturating_sub(1)
                    };
                    result[index] |= left > 0;
                }
            }
        }
        result
    };
    pass(&pass(mask, 1, SIDE), SIDE, 1)
}

/// One in the hole, and falling to zero over `radius` pixels around it.
fn feather(hole: &[bool], radius: usize) -> Vec<f32> {
    let far = (radius + 1) as f32;
    let mut distance: Vec<f32> = hole
        .iter()
        .map(|&hole| if hole { 0.0 } else { far })
        .collect();
    let diagonal = std::f32::consts::SQRT_2;
    let side = SIDE as i32;
    let near = [
        (-1, 0, 1.0),
        (0, -1, 1.0),
        (-1, -1, diagonal),
        (1, -1, diagonal),
    ];
    for direction in [1, -1] {
        for step in 0..side * side {
            let index = if direction > 0 {
                step
            } else {
                side * side - 1 - step
            };
            let (x, y) = (index % side, index / side);
            for (dx, dy, weight) in near {
                let (x, y) = (x + direction * dx, y + direction * dy);
                if (0..side).contains(&x) && (0..side).contains(&y) {
                    let next = distance[(y * side + x) as usize] + weight;
                    let distance = &mut distance[index as usize];
                    *distance = distance.min(next);
                }
            }
        }
    }
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    distance
        .iter()
        .map(|distance| smooth((1.0 - distance / far).max(0.0)))
        .collect()
}

/// Scales premultiplied pixels, and rounds them.
fn resize(pixels: &[f32], from: [u32; 2], to: [u32; 2]) -> Vec<u8> {
    let place = |at: u32, axis: usize| {
        let at = (at as f32 + 0.5) * from[axis] as f32 / to[axis] as f32 - 0.5;
        let at = at.clamp(0.0, (from[axis] - 1) as f32);
        let low = at as usize;
        (low, (low + 1).min(from[axis] as usize - 1), at - low as f32)
    };
    let width = from[0] as usize;
    let mut result = Vec::with_capacity(to[0] as usize * to[1] as usize * 4);
    for y in 0..to[1] {
        let (top, bottom, down) = place(y, 1);
        for x in 0..to[0] {
            let (left, right, across) = place(x, 0);
            for c in 0..4 {
                let value = |x: usize, y: usize| pixels[(y * width + x) * 4 + c];
                let row = |y: usize| value(left, y) * (1.0 - across) + value(right, y) * across;
                result.push((row(top) * (1.0 - down) + row(bottom) * down).round() as u8);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_square_is_a_multiple_of_the_model() {
        // As in the Kotlin app's tests: 2.2 times the object, then up to a whole multiple.
        let photo = [4000, 3000];
        let [left, top, right, bottom] = context_square([1000, 1000, 1500, 1400], photo);
        assert_eq!([right - left, bottom - top], [1024; 2]);
        assert!(left < 1000 && right > 1500 && top < 1000 && bottom > 1400);
        // At the corner it stays inside.
        assert_eq!(context_square([0, 0, 50, 50], photo), [0, 0, 512, 512]);
        // An object as large as the photo gets all of it.
        assert_eq!(
            context_square([0, 0, 4000, 3000], photo),
            [0, 0, 4000, 3000]
        );
        assert_eq!(
            context_square([10, 10, 60, 60], [300, 200]),
            [0, 0, 300, 200]
        );
    }

    #[test]
    fn masks_widen_and_fade() {
        let mut hole = vec![false; SIDE * SIDE];
        hole[100 * SIDE + 100] = true;
        let wide = widen(&hole, 3);
        assert_eq!(wide.iter().filter(|&&v| v).count(), 49);
        assert!(wide[97 * SIDE + 103] && !wide[96 * SIDE + 100]);
        let alpha = feather(&wide, 5);
        assert_eq!(alpha[100 * SIDE + 100], 1.0);
        let edge: Vec<f32> = (103..110).map(|x| alpha[100 * SIDE + x]).collect();
        assert!(edge.windows(2).all(|pair| pair[0] >= pair[1]), "{edge:?}");
        assert_eq!([edge[0], edge[6]], [1.0, 0.0]);
    }
}
