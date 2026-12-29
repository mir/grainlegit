//! Renders an edit at full size into a JPEG, or into a PNG if parts of it are clear.

use crate::geometry::{Geometry, Layout};
use crate::photo::{Detail, DetailKey, Source, load_detail};
use grainlegit_renderer::Edit;
use grainlegit_renderer::jpeg::{self, CANCELLED};
use grainlegit_renderer::png;
use grainlegit_renderer::trace::{span, span_of};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, channel, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Bytes of finished rows to keep in memory.
const STRIPE: u32 = 16_000_000;
const TILE: [u32; 2] = [1024, 384];

/// The tiles of a picture (left, top, right, bottom), by rows.
fn tiles([width, height]: [u32; 2]) -> impl Iterator<Item = [u32; 4]> {
    let stripe = (STRIPE / (width * 4)).clamp(1, TILE[1]);
    (0..height).step_by(stripe as usize).flat_map(move |top| {
        let bottom = (top + stripe).min(height);
        let lefts = (0..width).step_by(TILE[0] as usize);
        lefts.map(move |left| [left, top, (left + TILE[0]).min(width), bottom])
    })
}

/// The pixels of the picture that a tile of its print needs. A border needs at least the closest.
fn around(
    [left, top, right, bottom]: [u32; 4],
    picture: [u32; 2],
    inset: u32,
    padding: u32,
) -> [u32; 4] {
    let first = |at: u32, most: u32| at.saturating_sub(inset + padding).min(most - 1);
    let last = |at: u32, most: u32| (at + padding).saturating_sub(inset).clamp(1, most);
    [
        first(left, picture[0]),
        first(top, picture[1]),
        last(right, picture[0]),
        last(bottom, picture[1]),
    ]
}

/// How many rows are in the file, or why there will be no more.
struct Stored {
    rows: Mutex<Result<u32, &'static str>>,
    changed: Condvar,
}

impl Stored {
    fn set(&self, rows: Result<u32, &'static str>) {
        if let Ok(mut stored) = self.rows.lock() {
            // A reason to stop stays.
            if stored.is_ok() {
                *stored = rows;
            }
        }
        self.changed.notify_all();
    }

    fn wait_for(&self, row: u32) -> Result<(), &'static str> {
        const BROKEN: &str = "The export broke";
        let stored = self.rows.lock().map_err(|_| BROKEN)?;
        let missing = |stored: &mut Result<u32, _>| stored.is_ok_and(|rows| rows <= row);
        let stored = self.changed.wait_while(stored, missing);
        (*stored.map_err(|_| BROKEN)?).map(|_| ())
    }
}

/// Tells who waits for rows that there will be no more, however their thread ends.
struct Ending<'a>(&'a Stored);

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        self.0.set(Err("The rest of the export is missing"));
    }
}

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

fn failed(error: std::io::Error) -> String {
    format!("Could not store the export: {error}")
}

/// The type of the file that an edit is saved as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Jpeg,
    /// For a print with a shadow on nothing, since a JPEG can't be clear.
    Png,
}

impl Format {
    pub fn of(edit: &Edit) -> Self {
        if edit.is_clear() {
            Self::Png
        } else {
            Self::Jpeg
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
        }
    }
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
    /// Writes a file of [Format::of] the edit to `path`, and uses `path`.rows meanwhile. `render` develops a part of the
    /// frame (left, top, right, bottom) from the pixels around it, as RGBA.
    pub fn run(
        &self,
        path: &Path,
        render: &mut dyn FnMut([u32; 4], Detail) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        let rows = path.with_extension("rows");
        let result = self.render_and_encode(&rows, path, render);
        let _ = std::fs::remove_file(&rows);
        if result.is_err() {
            let _ = std::fs::remove_file(path);
        }
        result
    }

    /// Encodes each row as soon as it is there, while the GPU works on the next ones.
    fn render_and_encode(
        &self,
        rows: &Path,
        path: &Path,
        render: &mut dyn FnMut([u32; 4], Detail) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        let picture = Layout::new(self.source.size(), &self.geometry).output;
        let size = self.edit.framed(picture);
        let [width, height] = size;
        if width.max(height) > 65535 {
            return Err("The dimensions exceed 65535 pixels".into());
        }
        let xmp = grain_metadata(&self.edit, self.seed, picture[0].max(picture[1]));
        let file = File::create(rows).map_err(failed)?;
        let stored = Stored {
            rows: Mutex::new(Ok(0)),
            changed: Condvar::new(),
        };
        let format = Format::of(&self.edit);
        std::thread::scope(|scope| {
            let ending = Ending(&stored);
            let (done, encoded) = channel();
            let encode = || {
                let wait = |row| {
                    let _span = span("wait for rows");
                    stored.wait_for(row)
                };
                let _span = span("encode file");
                let encode = match format {
                    Format::Jpeg => jpeg::encode,
                    Format::Png => png::encode,
                };
                encode(rows, path, width, height, xmp.as_deref(), &wait)
            };
            std::thread::Builder::new()
                .name("encoder".into())
                .spawn_scoped(scope, move || done.send(encode()))
                .map_err(|error| error.to_string())?;
            if let Err(error) = self.render_rows(file, picture, &stored, render) {
                // The encoder then stops by itself, and its error is not the reason.
                drop(ending);
                return Err(error);
            }
            loop {
                match encoded.recv_timeout(Duration::from_millis(20)) {
                    Ok(result) => return result,
                    Err(RecvTimeoutError::Disconnected) => return Err("The encoder broke".into()),
                    Err(RecvTimeoutError::Timeout) if (self.cancelled)() => {
                        stored.set(Err(CANCELLED));
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
        })
    }

    fn render_rows(
        &self,
        file: File,
        picture: [u32; 2],
        stored: &Stored,
        render: &mut dyn FnMut([u32; 4], Detail) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        let size @ [width, height] = self.edit.framed(picture);
        let padding = self.edit.padding(picture)?;
        let inset = self.edit.inset(picture);
        let mut file = BufWriter::new(file);
        let (source, geometry) = (self.source, self.geometry);
        std::thread::scope(|scope| {
            // One tile ahead of the GPU.
            let (sender, details) = sync_channel(1);
            let read = move || {
                for tile in tiles(size) {
                    let area = around(tile, picture, inset, padding);
                    let detail = load_detail(source, DetailKey { geometry, area });
                    let failed = detail.is_err();
                    // Without a receiver, the export has stopped.
                    if sender.send(detail).is_err() || failed {
                        return;
                    }
                }
            };
            std::thread::Builder::new()
                .name("reader".into())
                .spawn_scoped(scope, read)
                .map_err(|error| error.to_string())?;
            let mut rgba = Vec::new();
            for inner in tiles(size) {
                let [left, top, right, bottom] = inner;
                if (self.cancelled)() {
                    return Err(CANCELLED.into());
                }
                if left == 0 {
                    rgba = vec![0; width as usize * (bottom - top) as usize * 4];
                }
                let reading = span("wait for photo");
                let detail = details
                    .recv()
                    .map_err(|_| "The photo could not be read")??;
                drop(reading);
                let rendering = span("wait for tile");
                let tile = render(inner, detail)?;
                drop(rendering);
                let bytes = (right - left) as usize * 4;
                for (row, pixels) in tile.chunks_exact(bytes).enumerate() {
                    let at = (row * width as usize + left as usize) * 4;
                    rgba[at..at + bytes].copy_from_slice(pixels);
                }
                if right == width {
                    let _span = span_of("store rows", rgba.len() as u64);
                    file.write_all(&rgba).map_err(failed)?;
                    // The encoder reads them from the file.
                    file.flush().map_err(failed)?;
                    stored.set(Ok(bottom));
                    (self.progress)(0.93 * bottom as f32 / height as f32);
                }
            }
            Ok(())
        })
    }
}

/// The film settings and seed as XMP, in the Kotlin app's format.
fn grain_metadata(edit: &Edit, seed: u64, edge: u32) -> Option<String> {
    let film = &edit.film;
    if film.clouds.grain <= 1e-6 {
        return None;
    }
    let settings = serde_json::to_string(film).ok()?;
    let film = settings.replace('&', "&amp;");
    let film = film.replace('"', "&quot;").replace('<', "&lt;");
    // Kotlin's seeds are signed.
    let seed = seed as i64;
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
