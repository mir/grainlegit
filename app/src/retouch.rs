//! Removed objects: how an edit stores them, and the files with their pixels.

use grainlegit_renderer::{Layer, Patch, PatchGrain};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// One removal, stored as a feathered patch over the pixels of the photo. An export then never
/// depends on the model that made it.
#[derive(Clone, Debug, PartialEq)]
pub struct Retouch {
    /// Name of the file with the patch.
    pub patch: String,
    /// Left, top, width and height in the photo.
    pub area: [u32; 4],
    pub model: String,
    /// White noise, which only patches from 0.9 have.
    pub noise: Option<[f32; 4]>,
    /// Name of the file with the detail to add at full size.
    pub detail: Option<String>,
    pub grain: Option<PatchGrain>,
    pub use_detail: bool,
    pub use_grain: bool,
}

fn floats<const N: usize>(values: &[Value]) -> Option<[f32; N]> {
    let values: Option<Vec<f32>> = values
        .iter()
        .map(|v| v.as_f64().map(|v| v as f32))
        .collect();
    values?.try_into().ok()
}

fn save_grain(grain: &PatchGrain) -> Value {
    let values = [grain.unit]
        .into_iter()
        .chain(grain.plain)
        .chain(grain.detailed)
        .chain(grain.mix)
        .chain([grain.tone_mean, grain.tone_slope]);
    values.map(f64::from).collect()
}

fn restore_grain(saved: &Value) -> Option<PatchGrain> {
    let values = saved.as_array()?;
    // Before 0.10 the grain had the same strength in every tone.
    let [tone_mean, tone_slope] = match values.len() {
        31 => [128.0, 0.0],
        33 => floats(&values[31..])?,
        _ => return None,
    };
    let [unit] = floats(&values[..1])?;
    Some(PatchGrain {
        unit,
        plain: floats(&values[1..13])?,
        detailed: floats(&values[13..25])?,
        mix: floats(&values[25..31])?,
        tone_mean,
        tone_slope,
    })
}

impl Retouch {
    pub fn save(&self) -> Value {
        let [left, top, width, height] = self.area;
        let mut saved = json!({
            "patch": self.patch, "left": left, "top": top, "width": width, "height": height,
            "model": self.model, "useDetail": self.use_detail, "useGrain": self.use_grain,
        });
        if let Some(noise) = self.noise {
            saved["noise"] = noise.map(f64::from).into_iter().collect();
        }
        if let Some(detail) = &self.detail {
            saved["detail"] = json!(detail);
        }
        if let Some(grain) = &self.grain {
            saved["grain"] = save_grain(grain);
        }
        saved
    }

    pub fn restore(saved: &Value) -> Option<Self> {
        let number = |name| Some(saved[name].as_i64()?.max(0) as u32);
        let text = |name| saved[name].as_str().filter(|text| !text.is_empty());
        Some(Self {
            patch: text("patch")?.into(),
            area: [
                number("left")?,
                number("top")?,
                number("width")?,
                number("height")?,
            ],
            model: text("model").unwrap_or_default().into(),
            noise: saved["noise"].as_array().and_then(|noise| floats(noise)),
            detail: text("detail").map(Into::into),
            grain: restore_grain(&saved["grain"]),
            use_detail: saved["useDetail"].as_bool().unwrap_or(true),
            use_grain: saved["useGrain"].as_bool().unwrap_or(true),
        })
    }

    pub fn files(&self) -> impl Iterator<Item = &String> {
        [&self.patch].into_iter().chain(&self.detail)
    }

    /// Left, top, right and bottom in the photo.
    pub fn bounds(&self) -> [u32; 4] {
        let [left, top, width, height] = self.area;
        [left, top, left + width, top + height]
    }
}

/// Java's String.hashCode, which seeds the grain of a patch.
pub fn seed(name: &str) -> i32 {
    name.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

/// The files with patches, named by their content, and the last ones used.
pub struct Store {
    folder: PathBuf,
    recent: Mutex<VecDeque<Arc<Layer>>>,
}

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        let recent = Mutex::default();
        Self { folder, recent }
    }

    fn remember(&self, layer: Arc<Layer>) {
        const LIMIT: usize = 160 << 20;
        let Ok(mut recent) = self.recent.lock() else {
            return;
        };
        recent.retain(|other| other.name != layer.name);
        recent.push_front(layer);
        let mut bytes = 0;
        recent.retain(|layer| {
            bytes += layer.rgba.len();
            bytes <= LIMIT
        });
    }

    /// Stores premultiplied RGBA pixels, and returns the name of their file.
    pub fn save(&self, extent: [u32; 2], rgba: Vec<u8>) -> Result<String, String> {
        let failed = |error: std::io::Error| format!("Could not store the patch: {error}");
        let bytes = codec::encode(extent, &rgba)?;
        let name = format!("{}.png", &sha256(&bytes)[..32]);
        let path = self.folder.join(&name);
        if !path.exists() {
            std::fs::create_dir_all(&self.folder).map_err(failed)?;
            let part = self.folder.join(format!("{name}.part"));
            std::fs::write(&part, bytes).map_err(failed)?;
            std::fs::rename(part, path).map_err(failed)?;
        }
        self.remember(Arc::new(Layer {
            name: name.clone(),
            extent,
            rgba,
        }));
        Ok(name)
    }

    pub fn load(&self, name: &str) -> Result<Arc<Layer>, String> {
        let known = self.recent.lock().ok().and_then(|recent| {
            let mut layers = recent.iter();
            layers.find(|layer| layer.name == name).cloned()
        });
        let layer = match known {
            Some(layer) => layer,
            None => {
                let bytes = std::fs::read(self.folder.join(name))
                    .map_err(|_| "A removal patch is missing".to_owned())?;
                let (extent, rgba) = codec::decode(&bytes)?;
                Arc::new(Layer {
                    name: name.into(),
                    extent,
                    rgba,
                })
            }
        };
        self.remember(layer.clone());
        Ok(layer)
    }

    /// What the renderer needs to draw these removals.
    pub fn patches(&self, retouches: &[Retouch]) -> Result<Vec<Patch>, String> {
        let patch = |retouch: &Retouch| {
            let detail = retouch.detail.as_ref().filter(|_| retouch.use_detail);
            Ok(Patch {
                bounds: retouch.bounds(),
                fill: self.load(&retouch.patch)?,
                detail: detail.map(|name| self.load(name)).transpose()?,
                seed: seed(&retouch.patch) as u32,
                noise: retouch.noise.unwrap_or_default(),
                grain: retouch.grain.filter(|_| retouch.use_grain),
            })
        };
        retouches.iter().map(patch).collect()
    }

    /// Deletes the patches that no edit needs.
    pub fn retain<'a>(&self, retouches: impl Iterator<Item = &'a Retouch>) {
        let names: HashSet<_> = retouches.flat_map(Retouch::files).collect();
        let files = std::fs::read_dir(&self.folder).into_iter().flatten();
        for file in files.flatten() {
            let name = file.file_name();
            if !name
                .to_str()
                .is_some_and(|name| names.contains(&name.to_owned()))
            {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

/// The gain map without the brightness of removed objects, which would otherwise shine through
/// the patches. Their surroundings fill the gaps.
pub fn fill_gain(rgba: &mut [u8], extent: [u32; 2], photo: [u32; 2], patches: &[Patch]) {
    let [width, height] = extent.map(|v| v as usize);
    let mut known = vec![true; width * height];
    for patch in patches {
        let scale = [0, 1].map(|i| extent[i] as f32 / photo[i] as f32);
        let place: [f32; 4] = std::array::from_fn(|i| patch.bounds[i] as f32 * scale[i % 2]);
        let [left, top, right, bottom] = place;
        let columns = left.floor() as usize..(right.ceil() as usize).min(width);
        for y in top.floor() as usize..(bottom.ceil() as usize).min(height) {
            for x in columns.clone() {
                let at = [
                    (x as f32 + 0.5 - left) / (right - left),
                    (y as f32 + 0.5 - top) / (bottom - top),
                ];
                if at.iter().all(|v| (0.0..1.0).contains(v)) {
                    let [w, h] = patch.fill.extent;
                    let [u, v] = [at[0] * w as f32, at[1] * h as f32].map(|v| v as usize);
                    let alpha = patch.fill.rgba[(v * w as usize + u) * 4 + 3];
                    known[y * width + x] &= alpha < 8;
                }
            }
        }
    }
    let mut pixels: Vec<[f32; 3]> = rgba
        .chunks_exact(4)
        .map(|p| [p[0], p[1], p[2]].map(f32::from))
        .collect();
    fill_unknown(&mut pixels, &known, width);
    for ((pixel, known), target) in pixels.iter().zip(known).zip(rgba.chunks_exact_mut(4)) {
        if !known {
            target[..3].copy_from_slice(&pixel.map(|v| v.round() as u8));
        }
    }
}

/// Fills gaps from the pixels around them: averages the known ones into an image of half the
/// size, fills that the same way, and reads the gaps from it.
fn fill_unknown(pixels: &mut [[f32; 3]], known: &[bool], width: usize) {
    if known.iter().all(|&known| known) || !known.contains(&true) {
        return;
    }
    let height = pixels.len() / width;
    let [half_width, half_height] = [width.div_ceil(2), height.div_ceil(2)];
    let mut half = vec![[0.0; 3]; half_width * half_height];
    let mut counts = vec![0.0_f32; half.len()];
    for (index, pixel) in pixels.iter().enumerate().filter(|(index, _)| known[*index]) {
        let cell = index / width / 2 * half_width + index % width / 2;
        for (sum, value) in half[cell].iter_mut().zip(pixel) {
            *sum += value;
        }
        counts[cell] += 1.0;
    }
    for (cell, count) in half.iter_mut().zip(&counts) {
        *cell = cell.map(|sum| sum / count.max(1.0));
    }
    let known_half: Vec<_> = counts.iter().map(|&count| count > 0.0).collect();
    fill_unknown(&mut half, &known_half, half_width);
    for index in (0..pixels.len()).filter(|&index| !known[index]) {
        // Blend the four nearest cells, so that the fill has no visible blocks.
        let place = |at: usize, size: usize| {
            let at = ((at as f32 - 0.5) / 2.0).max(0.0);
            let low = (at as usize).min(size - 1);
            (low, (low + 1).min(size - 1), (at - low as f32).min(1.0))
        };
        let (left, right, fx) = place(index % width, half_width);
        let (top, bottom, fy) = place(index / width, half_height);
        pixels[index] = std::array::from_fn(|c| {
            let row = |y: usize| {
                half[y * half_width + left][c] * (1.0 - fx) + half[y * half_width + right][c] * fx
            };
            row(top) * (1.0 - fy) + row(bottom) * fy
        });
    }
}

/// Lowercase hexadecimal digest, as in the list of OSOR's files.
pub fn sha256(bytes: &[u8]) -> String {
    let mut digest = Sha256::default();
    digest.add(bytes);
    digest.finish()
}

#[derive(Clone)]
pub struct Sha256 {
    state: [u32; 8],
    rest: Vec<u8>,
    length: u64,
}

/// The first 32 bits of the fractional parts of roots of the first primes.
fn roots<const N: usize>(root: fn(f64) -> f64, power: u32) -> [u32; N] {
    let primes = (2_u64..).filter(|n| (2..*n).all(|d| n % d != 0));
    let mut result = [0; N];
    for (word, prime) in result.iter_mut().zip(primes) {
        // The root times 2^32, corrected with whole numbers where the float is too coarse.
        let target = u128::from(prime) << (32 * power);
        let mut value = (root(prime as f64) * 4_294_967_296.0) as u128;
        while value.pow(power) > target {
            value -= 1;
        }
        while (value + 1).pow(power) <= target {
            value += 1;
        }
        *word = value as u32;
    }
    result
}

impl Default for Sha256 {
    fn default() -> Self {
        Self {
            state: roots(f64::sqrt, 2),
            rest: Vec::new(),
            length: 0,
        }
    }
}

impl Sha256 {
    pub fn add(&mut self, mut bytes: &[u8]) {
        self.length += bytes.len() as u64;
        if !self.rest.is_empty() {
            let missing = (64 - self.rest.len()).min(bytes.len());
            self.rest.extend_from_slice(&bytes[..missing]);
            bytes = &bytes[missing..];
            if self.rest.len() < 64 {
                return;
            }
            let block = std::mem::take(&mut self.rest);
            self.mix(&block);
        }
        let whole = bytes.len() / 64 * 64;
        self.mix(&bytes[..whole]);
        self.rest.extend_from_slice(&bytes[whole..]);
    }

    pub fn finish(mut self) -> String {
        let bits = self.length * 8;
        let mut end = std::mem::take(&mut self.rest);
        end.push(0x80);
        end.resize(end.len().next_multiple_of(64), 0);
        if end.len() < self.length as usize % 64 + 9 {
            end.resize(end.len() + 64, 0);
        }
        let place = end.len() - 8;
        end[place..].copy_from_slice(&bits.to_be_bytes());
        self.mix(&end);
        self.state
            .iter()
            .map(|word| format!("{word:08x}"))
            .collect()
    }

    fn mix(&mut self, blocks: &[u8]) {
        static KEYS: std::sync::OnceLock<[u32; 64]> = std::sync::OnceLock::new();
        let keys = KEYS.get_or_init(|| roots(f64::cbrt, 3));
        for block in blocks.chunks_exact(64) {
            let mut words = [0_u32; 64];
            for (word, bytes) in words.iter_mut().zip(block.chunks_exact(4)) {
                *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            }
            for i in 16..64 {
                let [a, b] = [words[i - 15], words[i - 2]];
                let a = a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3);
                let b = b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10);
                words[i] = words[i - 16]
                    .wrapping_add(a)
                    .wrapping_add(words[i - 7])
                    .wrapping_add(b);
            }
            let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
            for (word, key) in words.iter().zip(keys) {
                let s = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let first = h
                    .wrapping_add(s)
                    .wrapping_add((e & f) ^ (!e & g))
                    .wrapping_add(*key)
                    .wrapping_add(*word);
                let s = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let second = s.wrapping_add((a & b) ^ (a & c) ^ (b & c));
                (h, g, f, e) = (g, f, e, d.wrapping_add(first));
                (d, c, b, a) = (c, b, a, first.wrapping_add(second));
            }
            for (state, value) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
                *state = state.wrapping_add(value);
            }
        }
    }
}

#[cfg(target_os = "android")]
use crate::android::png as codec;

/// Keeps pixels as they are, for tests.
#[cfg(not(target_os = "android"))]
mod codec {
    pub fn encode(extent: [u32; 2], rgba: &[u8]) -> Result<Vec<u8>, String> {
        let header = extent.map(u32::to_le_bytes).concat();
        Ok([&header, rgba].concat())
    }

    pub fn decode(bytes: &[u8]) -> Result<([u32; 2], Vec<u8>), String> {
        let (header, rgba) = bytes.split_at_checked(8).ok_or("No header")?;
        let extent = [0, 4].map(|i| u32::from_le_bytes(std::array::from_fn(|j| header[i + j])));
        Ok((extent, rgba.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_match_the_standard() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        // Each length around the end of a block, added in uneven parts.
        for length in 50..200 {
            let bytes: Vec<u8> = (0..length).collect();
            let mut parts = Sha256::default();
            bytes.chunks(37).for_each(|part| parts.add(part));
            assert_eq!(parts.finish(), sha256(&bytes));
        }
        assert_eq!(
            sha256(&[b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn seeds_match_java() {
        assert_eq!(seed("hello"), 99_162_322);
        assert_eq!(seed("0123456789abcdef.png"), {
            let mut hash = 0_i64;
            for byte in b"0123456789abcdef.png" {
                hash = (hash * 31 + i64::from(*byte)) & 0xffff_ffff;
            }
            hash as u32 as i32
        });
    }

    #[test]
    fn a_retouch_survives_saving() {
        let retouch = Retouch {
            patch: "a.png".into(),
            area: [1, 2, 3, 4],
            model: "migan".into(),
            noise: None,
            detail: Some("b.png".into()),
            grain: Some(PatchGrain {
                unit: 1.5,
                plain: std::array::from_fn(|i| i as f32),
                detailed: [0.25; 12],
                mix: [1.0, 0.5, 0.5, 0.25, 0.25, 0.75],
                tone_mean: 90.0,
                tone_slope: -0.01,
            }),
            use_detail: false,
            use_grain: true,
        };
        assert_eq!(Retouch::restore(&retouch.save()), Some(retouch));
    }

    #[test]
    fn a_removed_lamp_leaves_no_gain() {
        let (extent, photo) = ([32, 32], [64, 64]);
        let mut rgba: Vec<u8> = [40, 40, 40, 255].repeat(32 * 32);
        for y in 10..20 {
            for x in 10..20 {
                rgba[(y * 32 + x) * 4..][..3].fill(250);
            }
        }
        let fill = Arc::new(Layer {
            name: "a".into(),
            extent: [4, 4],
            rgba: vec![255; 64],
        });
        let patch = Patch {
            bounds: [18, 18, 42, 42],
            fill,
            detail: None,
            seed: 0,
            noise: [0.0; 4],
            grain: None,
        };
        fill_gain(&mut rgba, extent, photo, &[patch]);
        assert!(rgba.chunks_exact(4).all(|p| p == [40, 40, 40, 255]));
    }
}
