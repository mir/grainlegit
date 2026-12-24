//! The colours of HEIF photos. Android's decoder can report sRGB although the photo's own profile
//! says otherwise, so this reads the profile from the file.

use std::io::{Read, Seek, SeekFrom};

type Matrix = [[f64; 3]; 3];

/// Linear RGB to CIE XYZ under D50, by rows.
const SRGB: Matrix = [
    [0.4360747, 0.3850649, 0.1430804],
    [0.2225045, 0.7168786, 0.0606169],
    [0.0139322, 0.0971045, 0.7141733],
];
const DISPLAY_P3: Matrix = [
    [0.5151187, 0.2919778, 0.1571035],
    [0.2411892, 0.6922441, 0.0665668],
    [-0.0010505, 0.0418791, 0.7840713],
];
const BT2020: Matrix = [
    [0.6734241, 0.1656411, 0.1251286],
    [0.2790177, 0.6753402, 0.0456377],
    [-0.0019300, 0.0299784, 0.7973330],
];

/// From codes to light: `(a x + b)^g + e` from `d` on, and `c x + f` below.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Curve {
    g: f64,
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Curve {
    const SRGB: Self = Self {
        g: 2.4,
        a: 1.0 / 1.055,
        b: 0.055 / 1.055,
        c: 1.0 / 12.92,
        d: 0.04045,
        e: 0.0,
        f: 0.0,
    };
    const BT709: Self = Self {
        g: 1.0 / 0.45,
        a: 1.0 / 1.099,
        b: 0.099 / 1.099,
        c: 1.0 / 4.5,
        d: 0.081,
        e: 0.0,
        f: 0.0,
    };

    fn gamma(g: f64) -> Self {
        Self {
            g,
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 0.0,
            e: 0.0,
            f: 0.0,
        }
    }

    fn light(&self, code: f64) -> f64 {
        if code >= self.d {
            (self.a * code + self.b).max(0.0).powf(self.g) + self.e
        } else {
            self.c * code + self.f
        }
    }
}

/// Converts pixels of a photo to sRGB.
#[derive(Clone, Debug)]
pub struct Profile {
    light: Vec<f32>,
    matrix: [[f32; 3]; 3],
    codes: Vec<u8>,
}

fn invert(m: Matrix) -> Option<Matrix> {
    let minor = |r: usize, c: usize| {
        let [r0, r1, c0, c1] = [(r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3];
        m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]
    };
    let determinant: f64 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
    (determinant.abs() > 1e-9)
        .then(|| std::array::from_fn(|r| std::array::from_fn(|c| minor(c, r) / determinant)))
}

impl Profile {
    /// None for colours that are sRGB already.
    fn new(space: Matrix, curve: Curve) -> Option<Self> {
        const STEPS: usize = 4096;
        let to_srgb = invert(SRGB)?;
        let matrix = std::array::from_fn(|r| {
            std::array::from_fn(|c| (0..3).map(|i| to_srgb[r][i] * space[i][c]).sum::<f64>() as f32)
        });
        let profile = Self {
            light: (0..256)
                .map(|code| curve.light(f64::from(code) / 255.0) as f32)
                .collect(),
            matrix,
            codes: (0..=STEPS)
                .map(|step| {
                    // The steps are finer in the shadows.
                    let light = (step as f64 / STEPS as f64).powi(2);
                    let code = if light <= 0.0031308 {
                        12.92 * light
                    } else {
                        1.055 * light.powf(1.0 / 2.4) - 0.055
                    };
                    (255.0 * code).round() as u8
                })
                .collect(),
        };
        let mut sample: Vec<u8> = (0..125)
            .flat_map(|i| [i % 5 * 63, i / 5 % 5 * 63, i / 25 * 63, 255])
            .collect();
        let before = sample.clone();
        profile.convert(&mut sample);
        let same = |(a, b): (&u8, &u8)| a.abs_diff(*b) <= 1;
        (!sample.iter().zip(&before).all(same)).then_some(profile)
    }

    pub fn convert(&self, rgba: &mut [u8]) {
        let last = (self.codes.len() - 1) as f32;
        for pixel in rgba.chunks_exact_mut(4) {
            let light: [f32; 3] = std::array::from_fn(|i| self.light[usize::from(pixel[i])]);
            for (value, row) in pixel.iter_mut().zip(&self.matrix) {
                let light = row[0] * light[0] + row[1] * light[1] + row[2] * light[2];
                let step = light.clamp(0.0, 1.0).sqrt() * last;
                *value = self.codes[(step + 0.5) as usize];
            }
        }
    }

    /// The profile of a HEIF file's photo, unless it is sRGB or unknown.
    pub fn read(file: &mut (impl Read + Seek)) -> Option<Self> {
        const LARGEST: u64 = 4 << 20;
        let end = file.seek(SeekFrom::End(0)).ok()?;
        let mut start = 0;
        while start + 8 <= end {
            file.seek(SeekFrom::Start(start)).ok()?;
            let mut header = Vec::new();
            file.by_ref().take(16).read_to_end(&mut header).ok()?;
            let mut header = Bytes(&header);
            let (kind, size, length) = header.box_header(end - start)?;
            if kind == *b"meta" && size <= LARGEST {
                let mut meta = vec![0; (size - length) as usize];
                file.seek(SeekFrom::Start(start + length)).ok()?;
                file.read_exact(&mut meta).ok()?;
                return primary(&meta);
            }
            start += size;
        }
        None
    }
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self, bytes: usize) -> Option<u64> {
        let taken = self.take(bytes)?;
        Some(
            taken
                .iter()
                .fold(0, |sum, byte| sum << 8 | u64::from(*byte)),
        )
    }

    /// Kind and size of a box, and how much of that its header takes.
    fn box_header(&mut self, room: u64) -> Option<([u8; 4], u64, u64)> {
        let short = self.number(4)?;
        let kind = self.take(4)?.try_into().ok()?;
        let (size, length) = match short {
            0 => (room, 8),
            1 => (self.number(8)?, 16),
            size => (size, 8),
        };
        (size >= length && size <= room).then_some((kind, size, length))
    }

    fn boxes(mut self) -> Vec<([u8; 4], &'a [u8])> {
        let mut boxes = Vec::new();
        while let Some((kind, size, length)) = self.box_header(self.0.len() as u64) {
            match self.take((size - length) as usize) {
                Some(content) => boxes.push((kind, content)),
                None => break,
            }
        }
        boxes
    }
}

fn find<'a>(boxes: &[([u8; 4], &'a [u8])], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let found = boxes.iter().find(|(other, _)| other == kind)?;
    Some(found.1)
}

fn primary(meta: &[u8]) -> Option<Profile> {
    let children = Bytes(meta.get(4..)?).boxes();
    let id = find(&children, b"pitm").and_then(|data| {
        let mut data = Bytes(data);
        let version = data.number(4)? >> 24;
        data.number(if version == 0 { 2 } else { 4 })
    });
    let properties = Bytes(find(&children, b"iprp")?).boxes();
    let container = Bytes(find(&properties, b"ipco")?).boxes();
    let associated: Vec<_> = properties
        .iter()
        .filter(|(kind, _)| kind == b"ipma")
        .flat_map(|(_, data)| associations(data, id).unwrap_or_default())
        .filter_map(|index| container.get(index.checked_sub(1)?))
        .collect();
    let mut colours: Vec<&[u8]> = if associated.is_empty() {
        container.iter().collect()
    } else {
        associated.clone()
    }
    .into_iter()
    .filter(|(kind, _)| kind == b"colr")
    .map(|(_, data)| *data)
    .collect();
    if associated.is_empty() && colours.len() != 1 {
        return None;
    }
    // An embedded profile says more than a named one.
    colours.sort_by_key(|data| data.starts_with(b"nclx"));
    let (space, curve) = colours.into_iter().find_map(colour)?;
    Profile::new(space, curve)
}

/// Numbers of the properties of an item, from one.
fn associations(data: &[u8], id: Option<u64>) -> Option<Vec<usize>> {
    let mut data = Bytes(data);
    let flags = data.number(4)?;
    let large = flags & 1 == 1;
    for _ in 0..data.number(4)? {
        let item = data.number(if flags >> 24 == 0 { 2 } else { 4 })?;
        let count = data.number(1)?;
        let indices: Option<Vec<_>> = (0..count)
            .map(|_| {
                let index = data.number(if large { 2 } else { 1 })?;
                Some(index as usize & if large { 0x7fff } else { 0x7f })
            })
            .collect();
        if Some(item) == id {
            return indices;
        }
    }
    None
}

fn colour(data: &[u8]) -> Option<(Matrix, Curve)> {
    let (kind, content) = data.split_at_checked(4)?;
    match kind {
        b"prof" | b"rICC" => icc(content),
        b"nclx" => {
            let mut content = Bytes(content);
            match (content.number(2)?, content.number(2)?) {
                (12, 13) => Some((DISPLAY_P3, Curve::SRGB)),
                (9, 1 | 14 | 15) => Some((BT2020, Curve::BT709)),
                (1, 13) => Some((SRGB, Curve::SRGB)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn icc(profile: &[u8]) -> Option<(Matrix, Curve)> {
    if profile.get(16..24)? != b"RGB XYZ " {
        return None;
    }
    let number = |at: usize| {
        let bytes = profile.get(at..at + 4)?;
        Some(u32::from_be_bytes(bytes.try_into().ok()?) as usize)
    };
    let tag = |name: &[u8; 4]| {
        (0..number(128)?.min(200))
            .map(|index| 132 + 12 * index)
            .find(|at| profile.get(*at..at + 4) == Some(name))
            .and_then(|at| {
                profile.get(number(at + 4)?..number(at + 4)?.checked_add(number(at + 8)?)?)
            })
    };
    let fixed = |data: &[u8], at: usize| {
        let bytes = data.get(at..at + 4)?;
        Some(f64::from(i32::from_be_bytes(bytes.try_into().ok()?)) / 65536.0)
    };
    let mut matrix = [[0.0; 3]; 3];
    for (column, name) in [b"rXYZ", b"gXYZ", b"bXYZ"].into_iter().enumerate() {
        let data = tag(name).filter(|data| data.starts_with(b"XYZ "))?;
        for (row, values) in matrix.iter_mut().enumerate() {
            values[column] = fixed(data, 8 + 4 * row)?;
        }
    }
    let curve = |data: &[u8]| {
        let value = |index: usize| fixed(data, 12 + 4 * index);
        if data.starts_with(b"curv") {
            return match data.get(8..12)? {
                [0, 0, 0, 0] => Some(Curve::gamma(1.0)),
                [0, 0, 0, 1] => {
                    let gamma = u16::from_be_bytes(data.get(12..14)?.try_into().ok()?);
                    Some(Curve::gamma(f64::from(gamma) / 256.0))
                }
                _ => None,
            };
        }
        if !data.starts_with(b"para") {
            return None;
        }
        let kind = data.get(9)?;
        let g = value(0)?;
        match kind {
            0 => Some(Curve::gamma(g)),
            3 | 4 => Some(Curve {
                g,
                a: value(1)?,
                b: value(2)?,
                c: value(3)?,
                d: value(4)?,
                e: if *kind == 4 { value(5)? } else { 0.0 },
                f: if *kind == 4 { value(6)? } else { 0.0 },
            }),
            _ => None,
        }
    };
    let [red, green, blue] = [b"rTRC", b"gTRC", b"bTRC"].map(|name| tag(name).and_then(curve));
    let red = red?;
    (green == Some(red) && blue == Some(red)).then_some((matrix, red))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let size = (content.len() as u32 + 8).to_be_bytes();
        [&size[..], kind, content].concat()
    }

    /// A file whose first property is of another item.
    fn heif(colour: &[u8]) -> std::io::Cursor<Vec<u8>> {
        let wrong = boxed(b"colr", b"nclx\x00\x01\x00\x0d\x00\x00\x00");
        let container = boxed(b"ipco", &[wrong, boxed(b"colr", colour)].concat());
        let map = boxed(
            b"ipma",
            &[0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 1, 1, 0, 7, 1, 0x82],
        );
        let content = [
            vec![0; 4],
            boxed(b"pitm", &[0, 0, 0, 0, 0, 7]),
            boxed(b"iprp", &[container, map].concat()),
        ]
        .concat();
        let file = [boxed(b"ftyp", b"heic"), boxed(b"meta", &content)].concat();
        std::io::Cursor::new(file)
    }

    #[test]
    fn named_profiles_convert_like_colour_management() {
        let p3 = Profile::read(&mut heif(b"nclx\x00\x0c\x00\x0d\x00\x00\x00")).unwrap();
        // Known values: P3 (200, 100, 50) is sRGB (214, 95, 29); greys stay.
        let mut pixels = [200, 100, 50, 255, 128, 128, 128, 255];
        p3.convert(&mut pixels);
        let close = |a: u8, b: u8| a.abs_diff(b) <= 1;
        assert!(pixels[4..7].iter().all(|v| close(*v, 128)), "{pixels:?}");
        assert!(pixels[0] > 208 && pixels[2] < 38, "{pixels:?}");
        assert_eq!(pixels[3], 255);
        assert!(Profile::read(&mut heif(b"nclx\x00\x01\x00\x0d\x00\x00\x00")).is_none());
        assert!(Profile::read(&mut std::io::Cursor::new(b"\xff\xd8\xff\xe0 no boxes")).is_none());
    }

    #[test]
    fn damaged_files_do_not_panic() {
        let whole = heif(b"nclx\x00\x0c\x00\x0d\x00\x00\x00").into_inner();
        for length in 0..whole.len() {
            Profile::read(&mut std::io::Cursor::new(&whole[..length]));
            let mut wrong = whole.clone();
            wrong[length] = 0xff;
            Profile::read(&mut std::io::Cursor::new(wrong));
        }
    }
}
