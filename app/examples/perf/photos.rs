//! Photos that are the same on every device.

use grainlegit_app::photo::{Memory, Photo, Source};
use std::collections::BTreeMap;
use std::sync::Arc;

pub const SMALL: [u32; 2] = [2304, 3072];
pub const LARGE: [u32; 2] = [6144, 8192];

#[derive(Default)]
pub struct Photos(BTreeMap<[u32; 2], Photo>);

impl Photos {
    pub fn get(&mut self, size: [u32; 2]) -> Result<Photo, String> {
        if let Some(photo) = self.0.get(&size) {
            return Ok(photo.clone());
        }
        let source: Arc<dyn Source> = Arc::new(draw(size));
        let photo = Photo::load(source, 1)?;
        self.0.insert(size, photo.clone());
        Ok(photo)
    }
}

/// Smooth tones with some detail.
fn draw(size: [u32; 2]) -> Memory {
    const ROWS: usize = 64;
    let [width, height] = size;
    let mut rgba = vec![255; width as usize * height as usize * 4];
    let part = width as usize * 4 * ROWS;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let parts: Vec<_> = rgba.chunks_mut(part).enumerate().collect();
    let mut shares: Vec<Vec<_>> = (0..threads).map(|_| Vec::new()).collect();
    for (index, part) in parts.into_iter().enumerate() {
        shares[index % threads].push(part);
    }
    std::thread::scope(|scope| {
        for share in shares {
            scope.spawn(move || {
                for (index, part) in share {
                    for (at, pixel) in part.chunks_exact_mut(4).enumerate() {
                        let x = at as u32 % width;
                        let y = (index * ROWS) as u32 + at as u32 / width;
                        let detail = ((x ^ y) & 31) as u8;
                        pixel[0] = (x * 200 / width) as u8 + detail;
                        pixel[1] = (y * 200 / height) as u8 + detail;
                        pixel[2] = 90 + detail;
                    }
                }
            });
        }
    });
    Memory { size, rgba }
}
