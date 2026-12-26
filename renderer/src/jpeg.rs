//! Encodes an export.

use jpeg_encoder::{ColorType, Encoder, ImageBuffer, JpegColorType, SamplingFactor, rgb_to_ycbcr};
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Marks XMP in a JPEG.
pub const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// The error of an export that was cancelled.
pub const CANCELLED: &str = "Export cancelled";

/// Blocks until the file has a row, or says why it never will.
pub type Wait<'a> = &'a dyn Fn(u32) -> Result<(), &'static str>;

struct Rows<'a> {
    file: RefCell<BufReader<File>>,
    next_row: Cell<u16>,
    row: RefCell<Vec<u8>>,
    wait: Wait<'a>,
    failed: &'a Cell<Option<&'static str>>,
    width: u16,
    height: u16,
}

impl ImageBuffer for Rows<'_> {
    fn get_jpeg_color_type(&self) -> JpegColorType {
        JpegColorType::Ycbcr
    }
    fn width(&self) -> u16 {
        self.width
    }
    fn height(&self) -> u16 {
        self.height
    }

    fn fill_buffers(&self, y: u16, channels: &mut [Vec<u8>; 4]) {
        let mut row = self.row.borrow_mut();
        let mut file = self.file.borrow_mut();
        if self.failed.get().is_none() {
            if let Err(error) = (self.wait)(y.into()) {
                self.failed.set(Some(error));
            } else {
                let offset = u64::from(y) * u64::from(self.width) * 3;
                let positioned = if self.next_row.get() == y {
                    Ok(())
                } else {
                    file.seek(SeekFrom::Start(offset)).map(|_| ())
                };
                self.next_row.set(y.saturating_add(1));
                if positioned.and_then(|_| file.read_exact(&mut row)).is_err() {
                    self.failed
                        .set(Some("Could not read the rendered JPEG rows"));
                }
            }
        }
        if self.failed.get().is_some() {
            row.fill(0);
        }
        for pixel in row.chunks_exact(3) {
            let (y, cb, cr) = rgb_to_ycbcr(pixel[0], pixel[1], pixel[2]);
            channels[0].push(y);
            channels[1].push(cb);
            channels[2].push(cr);
        }
    }
}

struct ExportWriter<'a> {
    file: BufWriter<File>,
    failed: &'a Cell<Option<&'static str>>,
}

impl Write for ExportWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(error) = self.failed.get() {
            return Err(io::Error::other(error));
        }
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// An encoder with the profile of the pixels, and `xmp` as the photo's metadata.
fn encoder<W: io::Write>(output: W, xmp: Option<&str>) -> Result<Encoder<W>, String> {
    let mut encoder = Encoder::new(output, 95);
    encoder.set_sampling_factor(SamplingFactor::F_1_1);
    encoder
        .add_icc_profile(include_bytes!("srgb.icc"))
        .map_err(|error| error.to_string())?;
    if let Some(xmp) = xmp {
        let segment = [XMP, xmp.as_bytes()].concat();
        encoder
            .add_app_segment(1, segment)
            .map_err(|error| error.to_string())?;
    }
    Ok(encoder)
}

/// Encodes RGB pixels that are all in memory.
pub fn encode_pixels(
    rgb: &[u8],
    width: u32,
    height: u32,
    xmp: Option<&str>,
) -> Result<Vec<u8>, String> {
    let width = u16::try_from(width).map_err(|_| "JPEG width is out of range")?;
    let height = u16::try_from(height).map_err(|_| "JPEG height is out of range")?;
    let mut output = Vec::new();
    encoder(&mut output, xmp)?
        .encode(rgb, width, height, ColorType::Rgb)
        .map_err(|error| error.to_string())?;
    Ok(output)
}

/// Encodes the RGB rows in the file `raw`, which may still grow; see [Wait]. `xmp` is stored as the photo's metadata.
pub fn encode(
    raw: &Path,
    path: &Path,
    width: u32,
    height: u32,
    xmp: Option<&str>,
    wait: Wait,
) -> Result<(), String> {
    let width = u16::try_from(width).map_err(|_| "JPEG width is out of range")?;
    let height = u16::try_from(height).map_err(|_| "JPEG height is out of range")?;
    let file = File::open(raw).map_err(|error| error.to_string())?;
    let failed = Cell::new(None);
    let mut output = ExportWriter {
        file: BufWriter::new(File::create(path).map_err(|error| error.to_string())?),
        failed: &failed,
    };
    let result = encoder(&mut output, xmp)?.encode_image(Rows {
        file: RefCell::new(BufReader::new(file)),
        next_row: Cell::new(0),
        row: RefCell::new(vec![0; usize::from(width) * 3]),
        wait,
        failed: &failed,
        width,
        height,
    });
    if let Some(error) = failed.get() {
        return Err(error.into());
    }
    result.map_err(|error| error.to_string())?;
    output.flush().map_err(|error| error.to_string())
}
