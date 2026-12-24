//! Renders an edit at full size into a JPEG.

use crate::geometry::{Geometry, Layout};
use crate::photo::{Detail, DetailKey, Source, load_detail};
use crate::removal::Baked;
use grainlegit_renderer::{Edit, jpeg};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Bytes of finished rows to keep in memory.
const STRIPE: u32 = 12_000_000;
const TILE: [u32; 2] = [1024, 384];
/// Marks XMP in a JPEG.
const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
pub const CANCELLED: &str = "Export cancelled";

/// Decodes a photo in large parts, because a JPEG decodes from its top for every small one.
pub struct Buffered {
    source: Arc<dyn Source>,
    part: Mutex<Option<([u32; 4], Vec<u8>)>>,
}

impl Buffered {
    pub fn new(source: Arc<dyn Source>) -> Self {
        let part = Mutex::new(None);
        Self { source, part }
    }
}

impl Source for Buffered {
    fn size(&self) -> [u32; 2] {
        self.source.size()
    }

    fn decode(&self, region: [u32; 4], extent: [u32; 2]) -> Result<Vec<u8>, String> {
        /// Pixels of a photo that is decoded as a whole.
        const WHOLE: u64 = 64_000_000;
        let [left, top, right, bottom] = region;
        if extent != [right - left, bottom - top] {
            return self.source.decode(region, extent);
        }
        let mut part = self.part.lock().map_err(|error| error.to_string())?;
        let covers = |[l, t, r, b]: [u32; 4]| l <= left && t <= top && r >= right && b >= bottom;
        if !part.as_ref().is_some_and(|(area, _)| covers(*area)) {
            // Free the old part before there is a new one.
            *part = None;
            let [width, height] = self.size();
            let area = if u64::from(width) * u64::from(height) <= WHOLE {
                [0, 0, width, height]
            } else {
                [0, top, width, bottom]
            };
            let pixels = self.source.decode(area, [width, area[3] - area[1]])?;
            *part = Some((area, pixels));
        }
        let Some((area, pixels)) = &*part else {
            return Err("No pixels".into());
        };
        let width = (area[2] - area[0]) as usize;
        let mut rgba = Vec::with_capacity(extent[0] as usize * extent[1] as usize * 4);
        for y in top..bottom {
            let start = ((y - area[1]) as usize * width + (left - area[0]) as usize) * 4;
            rgba.extend_from_slice(&pixels[start..start + extent[0] as usize * 4]);
        }
        Ok(rgba)
    }
}

/// The grain that an export says it has. Nothing for any other photo.
pub fn baked_grain(jpeg: &[u8]) -> Option<Baked> {
    const NAMESPACE: &[u8] = b"https://grainlegit.dev/ns/xmp/1.0/";
    // The segments before the pixels.
    let mut rest = jpeg.strip_prefix(&[0xff, 0xd8])?;
    let xmp = loop {
        let [0xff, kind, high, low, ..] = *rest else {
            return None;
        };
        let length = usize::from(u16::from_be_bytes([high, low]));
        let segment = rest.get(4..length + 2)?;
        let found = segment
            .windows(NAMESPACE.len())
            .any(|part| part == NAMESPACE);
        if kind == 0xe1 && found {
            break std::str::from_utf8(segment.strip_prefix(XMP)?).ok()?;
        }
        if kind == 0xda {
            return None;
        }
        rest = &rest[length + 2..];
    };
    let attribute = |name: &str| {
        let start = format!("grainlegit:{name}=\"");
        let (_, value) = xmp.split_once(&start)?;
        value.split('"').next()
    };
    let film = attribute("Film")?
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    // The other settings changed the pixels before the grain did.
    let film = Edit {
        film: serde_json::from_str(&film).ok()?,
        ..Default::default()
    };
    let seed = attribute("Seed")?.parse::<i64>().ok()? as u64;
    Some(Baked { film, seed })
}

/// The exported photo, and who follows the work on it.
pub struct Job<'a> {
    pub source: &'a dyn Source,
    pub geometry: Geometry,
    pub edit: Edit,
    pub seed: u64,
    pub cancelled: &'a dyn Fn() -> bool,
    pub progress: &'a dyn Fn(f32),
}

impl Job<'_> {
    /// Writes the JPEG to `path`, and uses `path`.rows meanwhile. `render` develops a part of the
    /// frame (left, top, right, bottom) from the pixels around it, as RGB.
    pub fn run(
        &self,
        path: &Path,
        render: &mut dyn FnMut([u32; 4], Detail) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        let rows = path.with_extension("rows");
        let result = self.render_rows(&rows, render).and_then(|[width, height]| {
            let xmp = self.grain_metadata(width.max(height));
            jpeg::encode(&rows, path, width, height, xmp.as_deref(), self.cancelled)
        });
        let _ = std::fs::remove_file(&rows);
        if result.is_err() {
            let _ = std::fs::remove_file(path);
        }
        result
    }

    fn render_rows(
        &self,
        path: &Path,
        render: &mut dyn FnMut([u32; 4], Detail) -> Result<Vec<u8>, String>,
    ) -> Result<[u32; 2], String> {
        let size = Layout::new(self.source.size(), &self.geometry).output;
        let [width, height] = size;
        if width.max(height) > 65535 {
            return Err("JPEG dimensions exceed 65535 pixels".into());
        }
        let padding = self.edit.padding(size)?;
        let failed = |error: std::io::Error| format!("Could not store the export: {error}");
        let mut file = BufWriter::new(File::create(path).map_err(failed)?);
        let stripe = (STRIPE / (width * 3)).clamp(1, TILE[1]);
        for top in (0..height).step_by(stripe as usize) {
            let bottom = (top + stripe).min(height);
            let mut rgb = vec![0; width as usize * (bottom - top) as usize * 3];
            for left in (0..width).step_by(TILE[0] as usize) {
                if (self.cancelled)() {
                    return Err(CANCELLED.into());
                }
                let inner = [left, top, (left + TILE[0]).min(width), bottom];
                let area = [
                    left.saturating_sub(padding),
                    top.saturating_sub(padding),
                    (inner[2] + padding).min(width),
                    (bottom + padding).min(height),
                ];
                let geometry = self.geometry;
                let detail = load_detail(self.source, DetailKey { geometry, area })?;
                let tile = render(inner, detail)?;
                let bytes = (inner[2] - left) as usize * 3;
                for (row, pixels) in tile.chunks_exact(bytes).enumerate() {
                    let at = (row * width as usize + left as usize) * 3;
                    rgb[at..at + bytes].copy_from_slice(pixels);
                }
            }
            file.write_all(&rgb).map_err(failed)?;
            (self.progress)(0.93 * bottom as f32 / height as f32);
        }
        file.flush().map_err(failed)?;
        Ok(size)
    }

    /// The grain as XMP, in the Kotlin app's format. With it, erasing something from an opened
    /// export draws the same grain over the gap.
    fn grain_metadata(&self, edge: u32) -> Option<String> {
        let film = &self.edit.film;
        if film.grain <= 1e-6 {
            return None;
        }
        let settings = serde_json::to_string(film).ok()?;
        let film = settings.replace('&', "&amp;");
        let film = film.replace('"', "&quot;").replace('<', "&lt;");
        // Kotlin's seeds are signed.
        let seed = self.seed as i64;
        Some(format!(
            "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\
             <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
             <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
             <rdf:Description rdf:about=\"\" \
             xmlns:grainlegit=\"https://grainlegit.dev/ns/xmp/1.0/\" \
             grainlegit:Seed=\"{seed}\" grainlegit:Edge=\"{edge}\" grainlegit:Film=\"{film}\"/>\
             </rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photo::Memory;

    #[test]
    fn buffered_parts_have_the_same_pixels() {
        // The second photo is too large to decode at once.
        for size in [[300, 200], [8200, 8000]] {
            let rgba = (0..size[0] * size[1]).flat_map(|i: u32| i.to_le_bytes());
            let rgba = rgba.collect();
            let source: Arc<dyn Source> = Arc::new(Memory { size, rgba });
            let buffered = Buffered::new(source.clone());
            for region in [
                [0, 0, 40, 30],
                [100, 50, 300, 90],
                [7, 55, 9, 60],
                [0, 150, 300, 200],
            ] {
                let extent = [region[2] - region[0], region[3] - region[1]];
                assert!(buffered.decode(region, extent) == source.decode(region, extent));
            }
        }
    }
}
