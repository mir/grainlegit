//! Erase refinement at 512 model pixels and up to six times that resolution for texture.
//! PatchMatch keeps its serial propagation order so a fixed seed reproduces the same matches.

use crate::patch::PatchGrain;
use std::array::from_fn;
use std::sync::OnceLock;

const MODEL: usize = 512;
const PATCH: usize = 8;
const STRIDE: usize = 4;
const SEARCH_ROUNDS: usize = 6;
const BANDS: usize = 4;
const SIGMAS: [f32; BANDS + 1] = [0.0, 0.7, 1.4, 2.8, 5.6];
const LUMA: [f32; 3] = [0.299, 0.587, 0.114];

type Planes = [Vec<f32>; 3];

/// A square around a removed object, its fill, and what to measure for [refine].
pub struct Gap<'a> {
    /// RGB of the surroundings, 512 `n` pixels wide and high.
    pub context: &'a [u8],
    pub n: usize,
    /// RGB of the fill, 512 pixels wide and high like the two below.
    pub fill: &'a [u8],
    pub hole: &'a [bool],
    pub alpha: &'a [f32],
    /// The first and last column and row where `alpha` is not zero: left, top, right, bottom.
    pub bounds: [usize; 4],
    /// Photo pixels per pixel of `context`.
    pub unit: f32,
    pub seed: i32,
}

/// Finds detail in the surroundings that suits a fill, as RGBA pixels of [Patch::detail], and the
/// grain that it lacks.
///
/// [Patch::detail]: crate::Patch::detail
pub fn refine(gap: &Gap) -> Result<(Option<Vec<u8>>, Option<PatchGrain>), String> {
    let Gap {
        fill,
        hole,
        alpha,
        bounds,
        n,
        unit,
        ..
    } = *gap;
    let [left, top, right, bottom] = bounds;
    if !(1..=6).contains(&n)
        || left > right
        || top > bottom
        || right >= MODEL
        || bottom >= MODEL
        || !unit.is_finite()
        || unit <= 0.0
        || gap.context.len() != (MODEL * n).pow(2) * 3
        || fill.len() != MODEL * MODEL * 3
        || hole.len() != MODEL * MODEL
        || alpha.len() != hole.len()
    {
        return Err("Invalid retouch refinement inputs".into());
    }
    let context = Context {
        rgb: gap.context,
        n,
    };
    let blocked = summed_area(|i| hole[i] || alpha[i] > 0.0);
    let detail = (n > 1)
        .then(|| transfer_detail(&context, fill, hole, &blocked, bounds, gap.seed))
        .flatten();
    let corner = [left, top];
    let grain = measure_grain(
        &context,
        fill,
        hole,
        &blocked,
        detail.as_ref(),
        corner,
        unit,
    );
    let detail = detail.map(|detail| {
        let pixel = |i: usize| {
            let [r, g, b] = from_fn(|c| (detail.residual[c][i] + 128.5).clamp(0.0, 255.0) as u8);
            [r, g, b, 255]
        };
        (0..detail.width * detail.height).flat_map(pixel).collect()
    });
    Ok((detail, grain))
}

struct Context<'a> {
    rgb: &'a [u8],
    n: usize,
}

impl Context<'_> {
    fn side(&self) -> usize {
        MODEL * self.n
    }

    fn average(&self) -> Planes {
        let n = self.n;
        let mut rgb = from_fn(|_| vec![0.0; MODEL * MODEL]);
        for y in 0..MODEL {
            for x in 0..MODEL {
                let mut sums = [0; 3];
                for row in y * n..(y + 1) * n {
                    let start = (row * self.side() + x * n) * 3;
                    for pixel in self.rgb[start..start + n * 3].chunks_exact(3) {
                        for (sum, &value) in sums.iter_mut().zip(pixel) {
                            *sum += u32::from(value);
                        }
                    }
                }
                for (plane, sum) in rgb.iter_mut().zip(sums) {
                    plane[y * MODEL + x] = sum as f32 / (n * n) as f32;
                }
            }
        }
        rgb
    }
}

struct Detail {
    width: usize,
    height: usize,
    residual: Planes,
}

impl Detail {
    fn color(&self, x: usize, y: usize, channel: usize) -> f32 {
        if x < self.width && y < self.height {
            self.residual[channel][y * self.width + x]
        } else {
            0.0
        }
    }
}

#[derive(Clone, Copy)]
struct Match {
    x: i32,
    y: i32,
    cost: f32,
}

struct Search<'a> {
    cells: Planes,
    blocked: &'a [i32],
    first: [usize; 2],
    columns: usize,
}

impl Search<'_> {
    fn query(&self, index: usize) -> [usize; 2] {
        [
            self.first[0] + index % self.columns * STRIDE,
            self.first[1] + index / self.columns * STRIDE,
        ]
    }

    fn allowed(&self, x: i32, y: i32) -> bool {
        let max = (MODEL - PATCH) as i32;
        (0..=max).contains(&x)
            && (0..=max).contains(&y)
            && area(
                self.blocked,
                x - 2,
                y - 2,
                x + PATCH as i32 + 2,
                y + PATCH as i32 + 2,
            ) == 0
    }

    fn distance(&self, query: [usize; 2], dest: [usize; 2], limit: f32) -> f32 {
        let mut sum = 0.0;
        for y in (0..PATCH).step_by(2) {
            for x in (0..PATCH).step_by(2) {
                let a = (query[1] + y) * MODEL + query[0] + x;
                let b = (dest[1] + y) * MODEL + dest[0] + x;
                for plane in &self.cells {
                    let d = plane[a] - plane[b];
                    sum += d * d;
                }
                if sum >= limit {
                    return sum;
                }
            }
        }
        sum
    }

    fn update(&self, index: usize, best: &mut Match, x: i32, y: i32) {
        if self.allowed(x, y) {
            let cost = self.distance(self.query(index), [x as usize, y as usize], best.cost);
            if cost < best.cost {
                *best = Match { x, y, cost };
            }
        }
    }
}

fn transfer_detail(
    context: &Context<'_>,
    fill: &[u8],
    hole: &[bool],
    blocked: &[i32],
    bounds: [usize; 4],
    seed: i32,
) -> Option<Detail> {
    let [left, top, right, bottom] = bounds;
    let low = context.average();
    // Compare 4 × 4 features of two-by-two means for each eight-pixel patch.
    let cells = from_fn(|c| {
        let composite: Vec<_> = (0..MODEL * MODEL)
            .map(|i| {
                if hole[i] {
                    channel(fill, i, c)
                } else {
                    low[c][i]
                }
            })
            .collect();
        (0..MODEL * MODEL)
            .map(|i| {
                let j = (i / MODEL).min(MODEL - 2) * MODEL + (i % MODEL).min(MODEL - 2);
                (composite[j] + composite[j + 1] + composite[j + MODEL] + composite[j + MODEL + 1])
                    * 0.25
            })
            .collect()
    });
    let align = |v: usize| v.saturating_sub(PATCH / 2).min(MODEL - PATCH) / STRIDE * STRIDE;
    let first = [align(left), align(top)];
    let columns = (right.min(MODEL - PATCH) - first[0]) / STRIDE + 1;
    let rows = (bottom.min(MODEL - PATCH) - first[1]) / STRIDE + 1;
    let search = Search {
        cells,
        blocked,
        first,
        columns,
    };
    let mut choices = Vec::new();
    for y in (0..=MODEL - PATCH).step_by(2) {
        for x in (0..=MODEL - PATCH).step_by(2) {
            if search.allowed(x as i32, y as i32) {
                choices.push([x, y]);
            }
        }
    }
    if choices.is_empty() {
        return None;
    }
    let mut random = JavaRandom::new(seed);
    let mut matches: Vec<_> = (0..columns * rows)
        .map(|i| {
            let [x, y] = choices[random.next_int(choices.len() as u32) as usize];
            Match {
                x: x as i32,
                y: y as i32,
                cost: search.distance(search.query(i), [x, y], f32::MAX),
            }
        })
        .collect();

    for round in 0..SEARCH_ROUNDS {
        let step: i32 = if round % 2 == 0 { 1 } else { -1 };
        for pos in 0..matches.len() {
            let i = if step == 1 {
                pos
            } else {
                matches.len() - 1 - pos
            };
            let x = (i % columns) as i32;
            let y = (i / columns) as i32;
            let mut best = matches[i];
            if (0..columns as i32).contains(&(x - step)) {
                let neighbor = matches[(i as i32 - step) as usize];
                search.update(i, &mut best, neighbor.x + step * STRIDE as i32, neighbor.y);
            }
            if (0..rows as i32).contains(&(y - step)) {
                let neighbor = matches[(i as i32 - step * columns as i32) as usize];
                search.update(i, &mut best, neighbor.x, neighbor.y + step * STRIDE as i32);
            }
            let mut radius = MODEL as i32 / 2;
            while radius >= 1 {
                let dx = random.next_int((2 * radius + 1) as u32) as i32 - radius;
                let dy = random.next_int((2 * radius + 1) as u32) as i32 - radius;
                let (x, y) = (best.x + dx, best.y + dy);
                search.update(i, &mut best, x, y);
                radius /= 2;
            }
            matches[i] = best;
        }
    }

    let n = context.n;
    let width = (right - left + 1) * n;
    let height = (bottom - top + 1) * n;
    let window = PATCH * n;
    let hann: Vec<_> = (0..window)
        .map(|i| {
            let s = (std::f64::consts::PI * (i as f64 + 0.5) / window as f64).sin() as f32;
            s * s
        })
        .collect();
    let mut sums: Planes = from_fn(|_| vec![0.0; width * height]);
    let mut squares = vec![0.0; width * height];
    let mut weights = vec![0.0; width * height];
    for (i, matched) in matches.iter().enumerate() {
        let [qx, qy] = search.query(i);
        let (sx, sy) = (matched.x as usize * n, matched.y as usize * n);
        for j in 0..window {
            let y = (qy * n + j).wrapping_sub(top * n);
            if y >= height {
                continue;
            }
            for k in 0..window {
                let x = (qx * n + k).wrapping_sub(left * n);
                if x >= width {
                    continue;
                }
                let index = y * width + x;
                let from = (sy + j) * context.side() + sx + k;
                let weight = hann[j] * hann[k];
                for (c, sum) in sums.iter_mut().enumerate() {
                    let base = interpolate(
                        [MODEL, MODEL],
                        model_coord(sx + k, n),
                        model_coord(sy + j, n),
                        |i| low[c][i],
                    );
                    let detail = channel(context.rgb, from, c) - base;
                    sum[index] += weight * detail;
                    squares[index] += weight * detail * detail;
                }
                weights[index] += weight;
            }
        }
    }

    // Blending independent detail patches reduces grain. Restore energy locally before saving.
    let cells = [width / n, height / n];
    let mut blended = vec![0.0; cells[0] * cells[1]];
    let mut contributed = vec![0.0; blended.len()];
    for (i, &weight) in weights.iter().enumerate().filter(|(_, w)| **w > 1e-4) {
        let cell = (i / width / n) * cells[0] + (i % width / n);
        blended[cell] += sums.iter().map(|s| (s[i] / weight).powi(2)).sum::<f32>();
        contributed[cell] += squares[i] / weight;
    }
    let blended = blur(&blended, cells, 1.5);
    let contributed = blur(&contributed, cells, 1.5);
    let gain: Vec<_> = blended
        .iter()
        .zip(contributed)
        .map(|(&mean, energy)| {
            if mean <= 1e-3 {
                1.0
            } else {
                (energy / mean).sqrt().clamp(1.0, 2.0)
            }
        })
        .collect();
    for (i, &weight) in weights.iter().enumerate() {
        let scale = if weight <= 1e-4 {
            0.0
        } else {
            interpolate(
                cells,
                model_coord(i % width, n),
                model_coord(i / width, n),
                |i| gain[i],
            )
        };
        for sum in &mut sums {
            sum[i] = if scale == 0.0 {
                0.0
            } else {
                scale * sum[i] / weight
            };
        }
    }
    Some(Detail {
        width,
        height,
        residual: sums,
    })
}

fn model_coord(value: usize, n: usize) -> f32 {
    (value as f32 + 0.5) / n as f32 - 0.5
}

fn channel(rgb: &[u8], pixel: usize, channel: usize) -> f32 {
    f32::from(rgb[pixel * 3 + channel])
}

fn interpolate([w, h]: [usize; 2], x: f32, y: f32, get: impl Fn(usize) -> f32) -> f32 {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let top = get(y0 * w + x0) * (1.0 - fx) + get(y0 * w + x1) * fx;
    let bottom = get(y1 * w + x0) * (1.0 - fx) + get(y1 * w + x1) * fx;
    top * (1.0 - fy) + bottom * fy
}

fn blur(source: &[f32], [w, h]: [usize; 2], sigma: f32) -> Vec<f32> {
    if sigma <= 0.0 {
        return source.to_vec();
    }
    let radius = (3.0 * sigma).ceil() as i32;
    let mut kernel: Vec<_> = (-radius..=radius)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let norm = kernel.iter().sum::<f32>();
    for k in &mut kernel {
        *k /= norm;
    }
    let mut horizontal = vec![0.0; w * h];
    let mut result = vec![0.0; w * h];
    for (i, value) in horizontal.iter_mut().enumerate() {
        let (x, row) = ((i % w) as i32, i / w * w);
        *value = kernel
            .iter()
            .enumerate()
            .map(|(k, &weight)| {
                weight * source[row + (x + k as i32 - radius).clamp(0, w as i32 - 1) as usize]
            })
            .sum();
    }
    for (i, value) in result.iter_mut().enumerate() {
        let (x, y) = (i % w, (i / w) as i32);
        *value = kernel
            .iter()
            .enumerate()
            .map(|(k, &weight)| {
                weight * horizontal[(y + k as i32 - radius).clamp(0, h as i32 - 1) as usize * w + x]
            })
            .sum();
    }
    result
}

fn summed_area(set: impl Fn(usize) -> bool) -> Vec<i32> {
    let stride = MODEL + 1;
    let mut table = vec![0; stride * stride];
    for y in 0..MODEL {
        let mut row = 0;
        for x in 0..MODEL {
            row += i32::from(set(y * MODEL + x));
            table[(y + 1) * stride + x + 1] = table[y * stride + x + 1] + row;
        }
    }
    table
}

fn area(table: &[i32], x0: i32, y0: i32, x1: i32, y1: i32) -> i32 {
    let clip = |v: i32| v.clamp(0, MODEL as i32) as usize;
    let (x0, y0, x1, y1) = (clip(x0), clip(y0), clip(x1), clip(y1));
    let stride = MODEL + 1;
    table[y1 * stride + x1] - table[y0 * stride + x1] - table[y1 * stride + x0]
        + table[y0 * stride + x0]
}

/// java.util.Random's sequence preserves the original matching order for a given patch seed.
struct JavaRandom(u64);

impl JavaRandom {
    const MULTIPLIER: u64 = 0x5deece66d;
    const MASK: u64 = (1 << 48) - 1;

    fn new(seed: i32) -> Self {
        Self((seed as i64 as u64 ^ Self::MULTIPLIER) & Self::MASK)
    }

    fn next_int(&mut self, bound: u32) -> u32 {
        loop {
            self.0 = (self.0.wrapping_mul(Self::MULTIPLIER) + 11) & Self::MASK;
            let bits = (self.0 >> 17) as u32;
            if bound.is_power_of_two() {
                return ((u64::from(bound) * u64::from(bits)) >> 31) as u32;
            }
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(bound - 1) <= i32::MAX as u32 {
                return value;
            }
        }
    }
}

fn measure_grain(
    context: &Context<'_>,
    fill: &[u8],
    hole: &[bool],
    blocked: &[i32],
    detail: Option<&Detail>,
    [left, top]: [usize; 2],
    unit: f32,
) -> Option<PatchGrain> {
    let n = context.n;
    let inside = summed_area(|i| hole[i]);
    let cells = (128 / n).clamp(4, 32);
    let tile = cells * n;
    let mut center = [0.0; 2];
    let mut count = 0;
    for (i, &masked) in hole.iter().enumerate() {
        if !masked {
            continue;
        }
        center[0] += (i % MODEL) as f64;
        center[1] += (i / MODEL) as f64;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    center = center.map(|v| v / f64::from(count));
    let mut outside = Vec::new();
    let mut filled = Vec::new();
    for y in (0..=MODEL - cells).step_by(cells / 2) {
        for x in (0..=MODEL - cells).step_by(cells / 2) {
            let (xi, yi, c) = (x as i32, y as i32, cells as i32);
            if area(blocked, xi - 2, yi - 2, xi + c + 2, yi + c + 2) == 0 {
                outside.push([x, y]);
            }
            if area(&inside, xi, yi, xi + c, yi + c) == c * c {
                filled.push([x, y]);
            }
        }
    }
    if outside.is_empty() || filled.is_empty() {
        return None;
    }

    for tiles in [&mut outside, &mut filled] {
        let distance = |p: &[usize; 2]| {
            (0..2)
                .map(|axis| ((p[axis] + cells / 2) as f64 - center[axis]).powi(2))
                .sum::<f64>()
        };
        tiles.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        tiles.truncate(8);
    }

    let outside = outside.iter().map(|&[x, y]| {
        from_fn(|c| {
            (0..tile * tile)
                .map(|i| {
                    let position = (y * n + i / tile) * context.side() + x * n + i % tile;
                    channel(context.rgb, position, c)
                })
                .collect()
        })
    });
    let sample_fill = |with_detail: bool| {
        filled.iter().map(move |&[x, y]| {
            from_fn(|c| {
                (0..tile * tile)
                    .map(|i| {
                        let (px, py) = (x * n + i % tile, y * n + i / tile);
                        let base = interpolate(
                            [MODEL, MODEL],
                            model_coord(px, n),
                            model_coord(py, n),
                            |i| channel(fill, i, c),
                        );
                        let extra = detail.filter(|_| with_detail).map_or(0.0, |d| {
                            d.color(px.wrapping_sub(left * n), py.wrapping_sub(top * n), c)
                        });
                        base + extra
                    })
                    .collect()
            })
        })
    };
    let target = band_statistics(outside, tile, true)?;
    let plain = band_statistics(sample_fill(false), tile, false)?;
    let detailed = if detail.is_some() {
        band_statistics(sample_fill(true), tile, false)?
    } else {
        plain
    };

    let top_up = |have: [[f32; 3]; BANDS], finest_only| {
        let mut amplitudes = [0.0; 3 * BANDS];
        for channel in 0..3 {
            let deficit = from_fn(|b| {
                if finest_only && SIGMAS[b + 1] > n as f32 {
                    return 0.0;
                }
                (target.std[b][channel].powi(2) - have[b][channel].powi(2)).max(0.0)
            });
            for (band, value) in calibration().solve(deficit).into_iter().enumerate() {
                amplitudes[band * 3 + channel] = value;
            }
        }
        amplitudes
    };

    let [tone_mean, tone_slope] = target.tone;
    Some(PatchGrain {
        unit,
        plain: top_up(plain.std, false),
        detailed: top_up(detailed.std, detail.is_some()),
        mix: target.mix,
        tone_mean,
        tone_slope,
    })
}

#[derive(Clone, Copy)]
struct BandStatistics {
    std: [[f32; 3]; BANDS],
    mix: [f32; 6],
    tone: [f32; 2],
}

struct TileStatistics {
    structure: Vec<f32>,
    bands: [[Vec<f32>; BANDS]; 3],
    residuals: Option<Planes>,
    tones: Vec<f32>,
    fines: Vec<f32>,
}

fn band_statistics(
    tiles: impl Iterator<Item = Planes>,
    tile: usize,
    correlate: bool,
) -> Option<BandStatistics> {
    let border = (3.0 * SIGMAS[BANDS]).ceil() as usize;
    if tile <= 2 * border + 8 {
        return None;
    }
    let size = [tile, tile];
    let tiles: Vec<_> = tiles
        .map(|planes| {
            let luma: Vec<_> = (0..tile * tile)
                .map(|i| (0..3).map(|c| LUMA[c] * planes[c][i]).sum())
                .collect();
            let tones = blur(&luma, size, 2.8);
            let structure = (0..tile * tile)
                .map(|i| {
                    let (x, y) = (i % tile, i / tile);
                    if x == 0 || y == 0 || x + 1 == tile || y + 1 == tile {
                        return 0.0;
                    }
                    (tones[i + 1] - tones[i - 1]).abs() + (tones[i + tile] - tones[i - tile]).abs()
                })
                .collect();
            let mut residuals = correlate.then(|| from_fn(|_| Vec::new()));
            let bands = from_fn(|c| {
                let blurred = SIGMAS.map(|sigma| blur(&planes[c], size, sigma));
                if let Some(residuals) = &mut residuals {
                    residuals[c] = blurred[0]
                        .iter()
                        .zip(&blurred[3])
                        .map(|(v, b)| v - b)
                        .collect();
                }
                from_fn(|b| {
                    blurred[b]
                        .iter()
                        .zip(&blurred[b + 1])
                        .map(|(lo, hi)| lo - hi)
                        .collect()
                })
            });
            let fines = if correlate {
                luma.iter()
                    .zip(blur(&luma, size, SIGMAS[2]))
                    .map(|(v, b)| v - b)
                    .collect()
            } else {
                Vec::new()
            };
            TileStatistics {
                structure,
                bands,
                residuals,
                tones,
                fines,
            }
        })
        .collect();

    let interior: Vec<_> = (border..tile - border)
        .flat_map(|y| (border..tile - border).map(move |x| y * tile + x))
        .collect();
    let mut structure: Vec<_> = tiles
        .iter()
        .flat_map(|t| interior.iter().map(|&i| t.structure[i]))
        .collect();
    if structure.len() < 400 {
        return None;
    }
    let limit = median(&mut structure);
    let flat: Vec<_> = tiles
        .iter()
        .flat_map(|t| {
            interior
                .iter()
                .filter_map(move |&i| (t.structure[i] <= limit).then_some((t, i)))
        })
        .collect();
    let std = from_fn(|band| {
        from_fn(|c| {
            let mut values: Vec<_> = flat
                .iter()
                .map(|(t, i)| t.bands[c][band][*i].abs())
                .collect();
            1.4826 * median(&mut values)
        })
    });

    let mut stats = BandStatistics {
        std,
        mix: [0.0; 6],
        tone: [128.0, 0.0],
    };
    if correlate {
        let mut covariance = [[0.0f64; 3]; 3];
        for &(tile, i) in &flat {
            let residual = tile.residuals.as_ref().unwrap();
            for a in 0..3 {
                for b in 0..3 {
                    covariance[a][b] += f64::from(residual[a][i]) * f64::from(residual[b][i]);
                }
            }
        }
        let correlation = from_fn(|a| {
            from_fn(|b| {
                covariance[a][b] / (covariance[a][a] * covariance[b][b]).max(1e-9).sqrt()
                    * if a == b { 1.0 } else { 0.98 }
            })
        });
        stats.mix = cholesky(correlation);
        stats.tone = tone_trend(
            flat.iter()
                .map(|(tile, i)| (tile.tones[*i], tile.fines[*i])),
            flat.len(),
        );
    }
    Some(stats)
}

fn median(values: &mut [f32]) -> f32 {
    *values
        .select_nth_unstable_by(values.len() / 2, f32::total_cmp)
        .1
}

fn cholesky(correlation: [[f64; 3]; 3]) -> [f32; 6] {
    let mut lower = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..=i {
            let mut product = correlation[i][j];
            for k in 0..j {
                product -= lower[i][k] * lower[j][k];
            }
            lower[i][j] = if i == j {
                product.max(1e-6).sqrt()
            } else {
                product / lower[j][j]
            };
        }
    }
    [
        lower[0][0],
        lower[1][0],
        lower[1][1],
        lower[2][0],
        lower[2][1],
        lower[2][2],
    ]
    .map(|v| v as f32)
}

/// Fit log deviation against tone, using bins with at least 300 flat pixels.
fn tone_trend(samples: impl Iterator<Item = (f32, f32)>, count: usize) -> [f32; 2] {
    if count == 0 {
        return [128.0, 0.0];
    }
    let mut bins: [Vec<f32>; 16] = from_fn(|_| Vec::new());
    let mut tones = [0.0f64; 16];
    let mut sum = 0.0;
    for (tone, fine) in samples {
        let bin = ((tone / 16.0) as usize).min(15);
        bins[bin].push(fine.abs());
        tones[bin] += f64::from(tone);
        sum += f64::from(tone);
    }
    let mean = sum as f32 / count as f32;
    if bins.iter().filter(|bin| bin.len() >= 300).count() < 2 {
        return [mean, 0.0];
    }
    let (mut sw, mut st, mut sl, mut stt, mut stl) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (bin, sum) in bins.iter_mut().zip(tones).filter(|(b, _)| b.len() >= 300) {
        let deviation = 1.4826 * median(bin);
        if deviation <= 0.05 {
            continue;
        }
        let w = bin.len() as f64;
        let t = sum / w - f64::from(mean);
        let l = f64::from(deviation).ln();
        sw += w;
        st += w * t;
        sl += w * l;
        stt += w * t * t;
        stl += w * t * l;
    }
    let variance = stt * sw - st * st;
    let slope = if sw == 0.0 || variance < 1e-6 * sw * sw {
        0.0
    } else {
        (stl * sw - st * sl) / variance
    };
    [mean, slope.clamp(-0.02, 0.02) as f32]
}

struct Calibration {
    response_squared: [[f32; BANDS]; BANDS],
    normalization: [f32; BANDS],
}

impl Calibration {
    fn solve(&self, deficit: [f32; BANDS]) -> [f32; BANDS] {
        let a = &self.response_squared;
        let norm = a.iter().flatten().map(|v| v * v).sum::<f32>();
        // Penalize adding too much grain four times as much as leaving too little.
        const OVERSHOOT: f32 = 4.0;
        let step = 1.0 / (OVERSHOOT * norm.max(1e-6));
        let mut x = [0.0; BANDS];
        for _ in 0..1500 {
            let residual: [f32; BANDS] = from_fn(|b| {
                let actual = a[b]
                    .iter()
                    .zip(x)
                    .map(|(&v, x)| f64::from(v * x))
                    .sum::<f64>() as f32;
                let r = actual - deficit[b];
                if r > 0.0 { OVERSHOOT * r } else { r }
            });
            for (k, value) in x.iter_mut().enumerate() {
                let gradient = (0..BANDS).map(|b| a[b][k] * residual[b]).sum::<f32>();
                *value = (*value - step * gradient).max(0.0);
            }
        }
        x.map(f32::sqrt)
    }
}

fn calibration() -> &'static Calibration {
    static CALIBRATION: OnceLock<Calibration> = OnceLock::new();
    CALIBRATION.get_or_init(|| {
        const SIDE: usize = 192;
        let fields: [Vec<f32>; BANDS] = from_fn(|k| {
            if k == 0 {
                return (0..SIDE * SIDE)
                    .map(|i| gaussian((i % SIDE) as i32, (i / SIDE) as i32, 0))
                    .collect();
            }
            let spacing = 1 << k;
            let lattice_side = SIDE / spacing + 7;
            let lattice: Vec<_> = (0..lattice_side * lattice_side)
                .map(|i| {
                    gaussian(
                        (i % lattice_side) as i32 - 3,
                        (i / lattice_side) as i32 - 3,
                        k as u32,
                    )
                })
                .collect();
            let smooth = blur(&lattice, [lattice_side; 2], 0.8);
            let position = |v: usize| (v as f32 + 0.5) / spacing as f32 + 2.5;
            (0..SIDE * SIDE)
                .map(|i| {
                    interpolate(
                        [lattice_side; 2],
                        position(i % SIDE),
                        position(i / SIDE),
                        |j| smooth[j],
                    )
                })
                .collect()
        });
        let std = fields.each_ref().map(|field| {
            (field.iter().map(|v| f64::from(v * v)).sum::<f64>() / field.len() as f64).sqrt() as f32
        });
        let border = (3.0 * SIGMAS[BANDS]).ceil() as usize;
        let mut response_squared = [[0.0; BANDS]; BANDS];
        for (k, field) in fields.iter().enumerate() {
            let unit: Vec<_> = field.iter().map(|v| v / std[k]).collect();
            let blurred = SIGMAS.map(|sigma| blur(&unit, [SIDE; 2], sigma));
            for b in 0..BANDS {
                let mut sum = 0.0;
                for y in border..SIDE - border {
                    for x in border..SIDE - border {
                        let i = y * SIDE + x;
                        let delta = blurred[b][i] - blurred[b + 1][i];
                        sum += f64::from(delta * delta);
                    }
                }
                let response = (sum / (SIDE - 2 * border).pow(2) as f64).sqrt() as f32;
                response_squared[b][k] = response * response;
            }
        }
        Calibration {
            response_squared,
            normalization: [1.0, std[1].recip(), std[2].recip(), std[3].recip()],
        }
    })
}

pub fn normalization() -> [f32; BANDS] {
    calibration().normalization
}

fn gaussian(x: i32, y: i32, salt: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x27d4eb2d)
        ^ (y as u32).wrapping_mul(0x165667b1)
        ^ 12345
        ^ salt.wrapping_mul(0x9e3779b9);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a2d39);
    h ^= h >> 15;
    let sum: u32 = h.to_le_bytes().map(u32::from).into_iter().sum();
    (sum as f32 / 255.0 - 2.0) * 1.7320508
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_refinement_transfers_detail_and_fits_grain() {
        let fill = vec![144; MODEL * MODEL * 3];
        let n = 2;
        let side = MODEL * n;
        let context: Vec<_> = (0..side * side)
            .flat_map(|i| {
                let n = (gaussian((i % side) as i32, (i / side) as i32, 24) * 6.0).round() as i32;
                [(144 + n) as u8; 3]
            })
            .collect();
        let bounds = [210, 226, 272, 281];
        let hole: Vec<_> = (0..MODEL * MODEL)
            .map(|i| {
                (bounds[0]..=bounds[2]).contains(&(i % MODEL))
                    && (bounds[1]..=bounds[3]).contains(&(i / MODEL))
            })
            .collect();
        let alpha: Vec<_> = hole.iter().map(|&v| f32::from(u8::from(v))).collect();
        let (detail, grain) = refine(&Gap {
            context: &context,
            n,
            fill: &fill,
            hole: &hole,
            alpha: &alpha,
            bounds,
            unit: 1.0,
            seed: -178263560,
        })
        .unwrap();
        let detail = detail.unwrap();
        assert_eq!(detail.len(), 63 * 56 * n * n * 4);
        assert!(detail.iter().step_by(4).any(|&red| red < 120));
        assert!(detail.iter().step_by(4).any(|&red| red > 136));
        let grain = grain.unwrap();
        assert_eq!(grain.unit, 1.0);
        assert!(grain.plain.iter().any(|&amplitude| amplitude > 1.0));
        assert!(grain.plain.iter().sum::<f32>() > grain.detailed.iter().sum::<f32>());
        assert!(normalization().iter().skip(1).all(|&v| v > 2.0 && v < 4.0));
    }
}
