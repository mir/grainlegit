//! Encodes an export with clear parts, which a JPEG can't have.

use crate::jpeg::Wait;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

/// Where PNG files keep XMP.
const XMP: &str = "XML:com.adobe.xmp";

/// Encodes the RGBA rows in the file `raw`, which may still grow; see [Wait]. `xmp` is stored as the
/// photo's metadata.
pub fn encode(
    raw: &Path,
    path: &Path,
    width: u32,
    height: u32,
    xmp: Option<&str>,
    wait: Wait,
) -> Result<(), String> {
    let failed = |error: std::io::Error| error.to_string();
    let broken = |error: png::EncodingError| error.to_string();
    let mut rows = BufReader::new(File::open(raw).map_err(failed)?);
    let mut output = BufWriter::new(File::create(path).map_err(failed)?);
    let mut encoder = png::Encoder::new(&mut output, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    // Grain hardly gets smaller with more effort.
    encoder.set_compression(png::Compression::Fast);
    if let Some(xmp) = xmp {
        encoder
            .add_itxt_chunk(XMP.into(), xmp.into())
            .map_err(broken)?;
    }
    let mut writer = encoder.write_header().map_err(broken)?;
    let mut stream = writer.stream_writer().map_err(broken)?;
    let mut row = vec![0; width as usize * 4];
    for y in 0..height {
        wait(y)?;
        rows.read_exact(&mut row)
            .map_err(|_| "Could not read the rendered PNG rows")?;
        stream.write_all(&row).map_err(failed)?;
    }
    stream.finish().map_err(broken)?;
    writer.finish().map_err(broken)?;
    output.flush().map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_alpha_and_metadata_come_back() {
        let folder = std::env::temp_dir().join(format!("grainlegit-png-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let [raw, path] = ["rows", "png"].map(|name| folder.join(name));
        let pixels: Vec<u8> = (0..64 * 40 * 4)
            .map(|i: u32| (i * 37 % 251) as u8)
            .collect();
        std::fs::write(&raw, &pixels).unwrap();
        encode(&raw, &path, 64, 40, Some("<x>\u{feff}</x>"), &|_| Ok(())).unwrap();
        let file = BufReader::new(File::open(&path).unwrap());
        let mut reader = png::Decoder::new(file).read_info().unwrap();
        let mut read = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut read).unwrap();
        assert!(read == pixels);
        let text = &reader.info().utf8_text[0];
        assert_eq!(text.keyword, XMP);
        assert_eq!(text.get_text().unwrap(), "<x>\u{feff}</x>");
        let stopped = encode(&raw, &path, 64, 40, None, &|y| {
            if y < 9 { Ok(()) } else { Err("stop") }
        });
        assert_eq!(stopped, Err("stop".into()));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
