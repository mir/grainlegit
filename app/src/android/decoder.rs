//! Reads photos with Android's own decoder.

use super::log;
use super::media::Android;
use crate::colour::Profile;
use crate::export::baked_grain;
use crate::photo::{Photo, Source};
use crate::removal::Baked;
use grainlegit_renderer::Gain;
use std::ffi::{c_int, c_void};
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::os::fd::AsRawFd as _;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Reads a photo for the preview, with its gain map.
pub fn load(
    android: &Android,
    open: impl Fn() -> Result<File, String>,
    seed: u64,
) -> Result<Photo, String> {
    let start = Instant::now();
    let mut file = PhotoFile::new(open()?)?;
    file.gain = Some((android.clone(), open()?));
    let photo = Photo::load(Arc::new(file), seed)?;
    log(&format!("Decoded in {} ms", start.elapsed().as_millis()));
    Ok(photo)
}

/// Names a file, and changes when its content does.
pub fn identity(path: &Path) -> String {
    let changed = std::fs::metadata(path).ok().and_then(|file| {
        let time = file.modified().ok()?.duration_since(std::time::UNIX_EPOCH);
        Some(format!("{}-{}", file.len(), time.ok()?.as_millis()))
    });
    format!("{}#{}", path.display(), changed.unwrap_or_default())
}

// Android's own decoder, from <android/imagedecoder.h>.
#[link(name = "jnigraphics")]
unsafe extern "C" {
    fn AImageDecoder_createFromFd(fd: c_int, decoder: *mut *mut c_void) -> c_int;
    fn AImageDecoder_createFromBuffer(
        bytes: *const c_void,
        length: usize,
        decoder: *mut *mut c_void,
    ) -> c_int;
    fn AImageDecoder_delete(decoder: *mut c_void);
    fn AImageDecoder_getHeaderInfo(decoder: *const c_void) -> *const c_void;
    fn AImageDecoderHeaderInfo_getWidth(info: *const c_void) -> i32;
    fn AImageDecoderHeaderInfo_getHeight(info: *const c_void) -> i32;
    fn AImageDecoderHeaderInfo_getDataSpace(info: *const c_void) -> i32;
    fn AImageDecoder_setAndroidBitmapFormat(decoder: *mut c_void, format: i32) -> c_int;
    fn AImageDecoder_setDataSpace(decoder: *mut c_void, space: i32) -> c_int;
    fn AImageDecoder_setTargetSize(decoder: *mut c_void, width: i32, height: i32) -> c_int;
    fn AImageDecoder_setCrop(decoder: *mut c_void, crop: Crop) -> c_int;
    fn AImageDecoder_decodeImage(
        decoder: *mut c_void,
        pixels: *mut c_void,
        stride: usize,
        size: usize,
    ) -> c_int;
}

/// ARect of <android/rect.h>.
#[repr(C)]
struct Crop {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// Reads from a file that has to stay open.
struct Decoder {
    decoder: *mut c_void,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { AImageDecoder_delete(self.decoder) };
    }
}

fn check(step: &str, status: c_int) -> Result<(), String> {
    match status {
        0 => Ok(()),
        status => Err(format!("Android could not {step} the photo ({status})")),
    }
}

impl Decoder {
    fn new(file: &mut File) -> Result<Self, String> {
        // Decoding moves the position.
        file.seek(SeekFrom::Start(0))
            .map_err(|error| error.to_string())?;
        let mut decoder = std::ptr::null_mut();
        check("open", unsafe {
            AImageDecoder_createFromFd(file.as_raw_fd(), &mut decoder)
        })?;
        Ok(Self { decoder })
    }

    /// Size of the upright photo.
    fn size(&self) -> [u32; 2] {
        unsafe {
            let info = AImageDecoder_getHeaderInfo(self.decoder);
            [
                AImageDecoderHeaderInfo_getWidth(info),
                AImageDecoderHeaderInfo_getHeight(info),
            ]
        }
        .map(|v| v.max(1) as u32)
    }
}

/// Decodes a whole picture from memory, with colours multiplied by its alpha.
pub fn decode(bytes: &[u8]) -> Result<([u32; 2], Vec<u8>), String> {
    let mut raw = std::ptr::null_mut();
    check("open", unsafe {
        AImageDecoder_createFromBuffer(bytes.as_ptr().cast(), bytes.len(), &mut raw)
    })?;
    let decoder = Decoder { decoder: raw };
    let extent = decoder.size();
    let stride = extent[0] as usize * 4;
    let mut rgba = vec![0; stride * extent[1] as usize];
    unsafe {
        check(
            "convert",
            AImageDecoder_setAndroidBitmapFormat(raw, RGBA_8888),
        )?;
        check("convert", AImageDecoder_setDataSpace(raw, SRGB))?;
        let pixels = rgba.as_mut_ptr().cast();
        check(
            "decode",
            AImageDecoder_decodeImage(raw, pixels, stride, rgba.len()),
        )?;
    }
    Ok((extent, rgba))
}

/// A photo in a file, of any kind that Android decodes.
struct PhotoFile {
    file: Mutex<File>,
    size: [u32; 2],
    /// The photo's own colours, where Android does not notice them.
    profile: Option<Profile>,
    /// Another opening of the file, to read the gain map at the same time.
    gain: Option<(Android, File)>,
}

const SRGB: i32 = 142_671_872;
const RGBA_8888: i32 = 1;

impl PhotoFile {
    fn new(mut file: File) -> Result<Self, String> {
        let decoder = Decoder::new(&mut file)?;
        let size = decoder.size();
        let space = unsafe {
            AImageDecoderHeaderInfo_getDataSpace(AImageDecoder_getHeaderInfo(decoder.decoder))
        };
        drop(decoder);
        // Android converts the colours that it knows of itself.
        let profile = (space == SRGB).then(|| Profile::read(&mut file)).flatten();
        if profile.is_some() {
            log("The photo has its own colours");
        } else if space != SRGB {
            log(&format!("Android converts colours from {space:#x}"));
        }
        Ok(Self {
            file: Mutex::new(file),
            size,
            profile,
            gain: None,
        })
    }
}

impl Source for PhotoFile {
    fn size(&self) -> [u32; 2] {
        self.size
    }

    fn decode(&self, region: [u32; 4], extent: [u32; 2]) -> Result<Vec<u8>, String> {
        let mut file = self.file.lock().map_err(|error| error.to_string())?;
        let decoder = Decoder::new(&mut file)?;
        let raw = decoder.decoder;
        let [left, top, right, bottom] = region;
        // Android scales the whole photo first and crops the result.
        let part = [right - left, bottom - top];
        let scale = |v: u32, axis: usize| {
            let scaled = f64::from(v) * f64::from(extent[axis]) / f64::from(part[axis]);
            scaled.round() as i32
        };
        let [left, top] = [scale(left, 0), scale(top, 1)];
        let [width, height] = extent.map(|v| v as i32);
        let stride = extent[0] as usize * 4;
        let mut rgba = vec![0; stride * extent[1] as usize];
        unsafe {
            check(
                "convert",
                AImageDecoder_setAndroidBitmapFormat(raw, RGBA_8888),
            )?;
            check("convert", AImageDecoder_setDataSpace(raw, SRGB))?;
            if part != extent {
                let [w, h] = [scale(self.size[0], 0), scale(self.size[1], 1)];
                check("scale", AImageDecoder_setTargetSize(raw, w, h))?;
            }
            if part != self.size {
                let crop = Crop {
                    left,
                    top,
                    right: left + width,
                    bottom: top + height,
                };
                check("crop", AImageDecoder_setCrop(raw, crop))?;
            }
            check(
                "decode",
                AImageDecoder_decodeImage(raw, rgba.as_mut_ptr().cast(), stride, rgba.len()),
            )?;
        }
        if let Some(profile) = &self.profile {
            profile.convert(&mut rgba);
        }
        Ok(rgba)
    }

    fn baked(&self) -> Option<Baked> {
        // The description comes before the pixels.
        const HEAD: u64 = 1024 * 1024;
        let mut file = self.file.lock().ok()?;
        file.seek(SeekFrom::Start(0)).ok()?;
        let mut head = Vec::new();
        (&*file).take(HEAD).read_to_end(&mut head).ok()?;
        baked_grain(&head)
    }

    fn gain(&self) -> Option<Gain> {
        const HEAD: u64 = 512 * 1024;
        let (android, file) = self.gain.as_ref()?;
        let mut file = file;
        let start = Instant::now();
        let mut head = Vec::new();
        file.take(HEAD).read_to_end(&mut head).ok()?;
        // Decoding the photo once more takes long, so only do it for photos that say they are HDR.
        let hdr = [
            &b"hdrgm"[..],
            b"hdr-gain-map",
            b"21496",
            b"tmap",
            b"HDRGainMap",
        ]
        .iter()
        .any(|name| head.windows(name.len()).any(|part| part == *name));
        if !hdr {
            return None;
        }
        file.seek(SeekFrom::Start(0)).ok()?;
        let gain = android.gain(file.try_clone().ok()?, self.size);
        let gain = gain.unwrap_or_else(|error| {
            // The photo is complete without it.
            log(&error);
            None
        });
        let extent = gain.as_ref().map(|gain| (gain.extent, gain.ratios));
        let time = start.elapsed().as_millis();
        log(&format!("Gain map {extent:?} in {time} ms"));
        gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs on a phone, with GRAINLEGIT_PHOTOS naming photos there.
    #[test]
    fn a_region_matches_the_same_part_of_the_whole_photo() {
        let photos = std::env::var("GRAINLEGIT_PHOTOS").unwrap_or_default();
        for path in photos.split_whitespace() {
            let photo = PhotoFile::new(File::open(path).unwrap()).unwrap();
            let [width, height] = photo.size();
            println!("{path}: {width}x{height}");
            let whole = photo.decode([0, 0, width, height], [width, height]);
            let whole = whole.unwrap();
            // Off the centre, so that swapped or turned axes cannot pass.
            let [left, top, w, h] = [width / 8, height / 2, width / 4, height / 5];
            let region = [left, top, left + w, top + h];
            let part = photo.decode(region, [w, h]).unwrap();
            let mut difference = 0;
            for y in 0..h {
                for x in 0..w {
                    let a = ((y * w + x) * 4) as usize;
                    let b = (((top + y) * width + left + x) * 4) as usize;
                    difference += u64::from(part[a].abs_diff(whole[b]));
                }
            }
            let mean = difference as f64 / f64::from(w * h);
            println!("mean difference {mean:.2}");
            assert!(mean < 3.0, "{path}: {mean}");
        }
    }
}
