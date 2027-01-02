//! What the camera recorded about a photo, which a replaced photo keeps.

use crate::gallery::{civil, day_number};

/// EXIF tags to copy. Size, orientation and colour describe the old file and are left out.
pub const TAGS: [&str; 35] = [
    "DateTime",
    "DateTimeOriginal",
    "DateTimeDigitized",
    "OffsetTime",
    "OffsetTimeOriginal",
    "OffsetTimeDigitized",
    "SubSecTime",
    "SubSecTimeOriginal",
    "SubSecTimeDigitized",
    "Make",
    "Model",
    "LensMake",
    "LensModel",
    "Artist",
    "Copyright",
    "ImageDescription",
    "ExposureTime",
    "FNumber",
    "ISOSpeedRatings",
    "PhotographicSensitivity",
    "ExposureBiasValue",
    "ExposureProgram",
    "MeteringMode",
    "Flash",
    "FocalLength",
    "FocalLengthIn35mmFilm",
    "WhiteBalance",
    "GPSLatitude",
    "GPSLatitudeRef",
    "GPSLongitude",
    "GPSLongitudeRef",
    "GPSAltitude",
    "GPSAltitudeRef",
    "GPSDateStamp",
    "GPSTimeStamp",
];

/// Seconds since 1970 of an EXIF date like "2026:12:24 18:59:09", as if it were in UTC.
fn seconds(date: &str) -> Option<i64> {
    let numbers: Option<Vec<i64>> = date
        .trim()
        .split([':', ' '])
        .map(|part| part.parse().ok())
        .collect();
    let [year, month, day, hour, minute, second] = numbers?.try_into().ok()?;
    let valid = (1..=12).contains(&month) && (1..=31).contains(&day);
    valid.then(|| day_number(year, month, day) * 86400 + hour * 3600 + minute * 60 + second)
}

/// The local date for a photo without one, given the time and offset in milliseconds.
pub fn date(time: i64, offset: i64) -> String {
    let local = (time + offset).div_euclid(1000);
    let (year, month, day) = civil(local.div_euclid(86400));
    let second = local.rem_euclid(86400);
    let [hour, minute, second] = [second / 3600, second / 60 % 60, second % 60];
    format!("{year:04}:{month:02}:{day:02} {hour:02}:{minute:02}:{second:02}")
}

/// The time zone in which a recorded date is the time that the gallery shows, in milliseconds.
/// Android guesses the zone from the age of the file, so rewriting it would move the photo.
pub fn zone(recorded: &str, shown: i64) -> Option<String> {
    let minutes = (seconds(recorded)? - shown.div_euclid(1000)) as f64 / 60.0;
    let minutes = minutes.round() as i64;
    let sign = if minutes < 0 { '-' } else { '+' };
    let size = minutes.abs();
    (size <= 18 * 60).then(|| format!("{sign}{:02}:{:02}", size / 60, size % 60))
}

/// Maker and model of the lens, in the Exif directory.
const LENS: [u16; 2] = [0xa433, 0xa434];
const EXIF: u16 = 0x8769;

pub fn is_tiff(bytes: &[u8]) -> bool {
    bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*")
}

/// The data of a TIFF directory, as EXIF uses it.
struct Tiff<'a> {
    bytes: &'a [u8],
    big: bool,
}

impl<'a> Tiff<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        let big = bytes.first() == Some(&b'M');
        is_tiff(bytes).then_some(Self { bytes, big })
    }

    fn short(&self, at: usize) -> Option<u16> {
        let bytes = self.bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(match self.big {
            true => u16::from_be_bytes(bytes),
            false => u16::from_le_bytes(bytes),
        })
    }

    fn long(&self, at: usize) -> Option<u32> {
        let bytes = self.bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(match self.big {
            true => u32::from_be_bytes(bytes),
            false => u32::from_le_bytes(bytes),
        })
    }

    /// Places of the entries in the directory at `at`.
    fn entries(&self, at: usize) -> Option<impl Iterator<Item = usize> + use<>> {
        let count = usize::from(self.short(at)?);
        self.bytes.get(at..at + 2 + count * 12)?;
        Some((0..count).map(move |index| at + 2 + index * 12))
    }

    /// The place that points to the Exif directory, and that directory.
    fn exif(&self) -> Option<(usize, usize)> {
        let mut entries = self.entries(self.long(4)? as usize)?;
        let entry = entries.find(|entry| self.short(*entry) == Some(EXIF))?;
        Some((entry + 8, self.long(entry + 8)? as usize))
    }
}

/// The tags of the lens in EXIF data, each with its text.
pub fn lens(bytes: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let read = || {
        let tiff = Tiff::new(bytes)?;
        let entries = tiff.entries(tiff.exif()?.1)?;
        let texts = entries.filter_map(|entry| {
            let tag = tiff.short(entry).filter(|tag| LENS.contains(tag))?;
            // Text, with its length in bytes.
            let size = (tiff.short(entry + 2)? == 2).then(|| tiff.long(entry + 4))?? as usize;
            let at = match size {
                0..=4 => entry + 8,
                _ => tiff.long(entry + 8)? as usize,
            };
            let text = bytes.get(at..at.checked_add(size)?)?;
            (1..1000).contains(&size).then(|| (tag, text.to_vec()))
        });
        Some(texts.collect())
    };
    read().unwrap_or_default()
}

/// How a JPEG is turned, from its first bytes, if its EXIF data comes first as cameras have it.
pub fn orientation(head: &[u8]) -> Option<i32> {
    const ORIENTATION: u16 = 0x0112;
    let segment = head.strip_prefix(b"\xFF\xD8\xFF\xE1")?;
    let tiff = Tiff::new(segment.get(2..)?.strip_prefix(b"Exif\0\0")?)?;
    let mut entries = tiff.entries(tiff.long(4)? as usize)?;
    let entry = entries.find(|entry| tiff.short(*entry) == Some(ORIENTATION))?;
    let value = tiff.short(entry + 8)?;
    (1..=8).contains(&value).then_some(value.into())
}

/// Where a JPEG has its EXIF data.
pub fn exif(jpeg: &[u8]) -> Option<std::ops::Range<usize>> {
    const NAME: &[u8] = b"Exif\0\0";
    let mut at = 2;
    loop {
        let header = jpeg.get(at..at + 4)?;
        if header[0] != 0xff || header[1] == 0xda {
            return None;
        }
        let end = at + 2 + usize::from(u16::from_be_bytes([header[2], header[3]]));
        if header[1] == 0xe1 && jpeg.get(at + 4..end)?.starts_with(NAME) {
            return Some(at + 4 + NAME.len()..end);
        }
        at = end;
    }
}

/// Adds the tags of a lens to a JPEG with EXIF data. None if they do not fit there.
pub fn with_lens(jpeg: &[u8], lens: &[(u16, Vec<u8>)]) -> Option<Vec<u8>> {
    let place = exif(jpeg)?;
    let mut block = jpeg[place.clone()].to_vec();
    let tiff = Tiff::new(&block)?;
    let big = tiff.big;
    let short = |value: u16| {
        if big {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    };
    let long = |value: u32| {
        if big {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        }
    };
    let (pointer, directory) = tiff.exif()?;
    let mut entries: Vec<(u16, Vec<u8>)> = tiff
        .entries(directory)?
        .filter_map(|entry| Some((tiff.short(entry)?, block[entry..entry + 12].to_vec())))
        .filter(|(tag, _)| lens.iter().all(|(new, _)| new != tag))
        .collect();
    // A larger directory replaces the old one, which stays behind unused.
    let mut added = Vec::new();
    for (tag, text) in lens {
        // Offsets are even.
        block.resize(block.len().next_multiple_of(2), 0);
        let mut entry = [short(*tag), short(2)].concat();
        entry.extend(long(text.len() as u32));
        if text.len() <= 4 {
            entry.extend(text);
            entry.resize(12, 0);
        } else {
            entry.extend(long(block.len() as u32));
            block.extend(text);
        }
        added.push((*tag, entry));
    }
    entries.extend(added);
    entries.sort_by_key(|(tag, _)| *tag);
    block.resize(block.len().next_multiple_of(2), 0);
    let start = long(block.len() as u32);
    block[pointer..pointer + 4].copy_from_slice(&start);
    block.extend(short(entries.len() as u16));
    block.extend(entries.into_iter().flat_map(|(_, entry)| entry));
    block.extend(long(0));

    // The length of a segment counts itself and the name before the data.
    let length = u16::try_from(block.len() + 8).ok()?;
    let mut result = jpeg[..place.start - 8].to_vec();
    result.extend(length.to_be_bytes());
    result.extend(&jpeg[place.start - 6..place.start]);
    result.extend(block);
    result.extend(&jpeg[place.end..]);
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_bytes_tell_how_a_photo_is_turned() {
        // As a Nikon ZR writes it.
        let mut head = b"\xFF\xD8\xFF\xE1\xFF\xFEExif\0\0II*\0\x08\0\0\0\x02\0".to_vec();
        head.extend(b"\x0F\x01\x02\0\x12\0\0\0\xAC\0\0\0");
        head.extend(b"\x12\x01\x03\0\x01\0\0\0\x08\0\0\0");
        assert_eq!(orientation(&head), Some(8));
        for length in 0..head.len() - 2 {
            assert_eq!(orientation(&head[..length]), None);
        }
    }

    #[test]
    fn a_lens_joins_the_other_details() {
        for big in [false, true] {
            let short = |v: u16| {
                if big {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                }
            };
            let long = |v: u32| {
                if big {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                }
            };
            let mut tiff = if big {
                b"MM\0*".to_vec()
            } else {
                b"II*\0".to_vec()
            };
            tiff.extend(long(8));
            // One entry that points to the Exif directory at 26, which has an ISO speed.
            tiff.extend([&short(1)[..], &short(EXIF), &short(4), &long(1), &long(26)].concat());
            tiff.extend(long(0));
            let iso = [
                &short(0x8827)[..],
                &short(3),
                &long(1),
                &short(200),
                &[0; 2],
            ]
            .concat();
            tiff.extend([&short(1)[..], &iso, &long(0)].concat());
            let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
            jpeg.extend((tiff.len() as u16 + 8).to_be_bytes());
            jpeg.extend(b"Exif\0\0");
            jpeg.extend(&tiff);
            jpeg.extend([0xff, 0xda, 1, 2, 3]);

            assert_eq!(lens(&tiff), []);
            let tags = [
                (0xa433, b"Me\0".to_vec()),
                (0xa434, b"Test 23mm\0".to_vec()),
            ];
            let result = with_lens(&jpeg, &tags).unwrap();
            assert!(result.ends_with(&[0xff, 0xda, 1, 2, 3]));
            let block = &result[exif(&result).unwrap()];
            assert_eq!(lens(block), tags);
            let tiff = Tiff::new(block).unwrap();
            let entries: Vec<_> = tiff.entries(tiff.exif().unwrap().1).unwrap().collect();
            assert_eq!(entries.len(), 3);
            assert_eq!(&block[entries[0]..entries[0] + 12], iso);
            // Cut off anywhere, it must not panic.
            for end in 0..result.len() {
                with_lens(&result[..end], &tags);
                lens(&block[..end.min(block.len())]);
            }
        }
    }

    #[test]
    fn a_date_keeps_its_place_in_the_gallery() {
        // 18:59:09 in UTC+3.
        let shown = 1_798_127_949_000;
        assert_eq!(date(shown, 3 * 3_600_000), "2026:12:24 18:59:09");
        assert_eq!(zone("2026:12:24 18:59:09", shown).unwrap(), "+03:00");
        assert_eq!(zone("2026:12:24 12:29:09", shown).unwrap(), "-03:30");
        assert_eq!(zone("2026:12:20 12:29:09", shown), None);
        assert_eq!(zone("0000:00:00 00:00:00", shown), None);
        assert_eq!(zone("soon", shown), None);
    }
}
