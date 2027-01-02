//! What the camera's answers say.

use crate::{Error, Result};

/// Reads one value after another.
pub struct Fields<'a>(pub &'a [u8]);

impl<'a> Fields<'a> {
    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self
            .0
            .split_at_checked(count)
            .ok_or(Error::Nonsense("an answer that ends early"))?;
        self.0 = rest;
        Ok(taken)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16> {
        let bytes = self.take(2)?.try_into().expect("two bytes");
        Ok(u16::from_le_bytes(bytes))
    }

    pub fn u32(&mut self) -> Result<u32> {
        let bytes = self.take(4)?.try_into().expect("four bytes");
        Ok(u32::from_le_bytes(bytes))
    }

    /// Text after its length, with a zero at its end.
    pub fn text(&mut self) -> Result<String> {
        let length = usize::from(self.u8()?);
        let units = self.take(length * 2)?;
        Ok(utf16(units))
    }

    fn list<T>(&mut self, size: usize, value: fn(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let count = self.u32()? as usize;
        // Checked before there is room for them.
        if count > self.0.len() / size {
            return Err(Error::Nonsense("a list that ends early"));
        }
        (0..count).map(|_| value(self)).collect()
    }

    pub fn u16s(&mut self) -> Result<Vec<u16>> {
        self.list(2, Self::u16)
    }

    pub fn u32s(&mut self) -> Result<Vec<u32>> {
        self.list(4, Self::u32)
    }
}

/// Text up to its first zero.
pub fn utf16(bytes: &[u8]) -> String {
    let units = bytes
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]));
    let units: Vec<u16> = units.take_while(|unit| *unit != 0).collect();
    String::from_utf16_lossy(&units)
}

/// The camera itself, without its serial number, which nothing here needs.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceInfo {
    pub model: String,
    pub firmware: String,
    pub operations: Vec<u16>,
}

impl DeviceInfo {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut fields = Fields(bytes);
        // The versions of the standard and of its extension.
        fields.take(2 + 4 + 2)?;
        fields.text()?;
        fields.u16()?;
        let operations = fields.u16s()?;
        // Events, properties, and the formats of captures and of images.
        for _ in 0..4 {
            fields.u16s()?;
        }
        fields.text()?;
        Ok(Self {
            model: fields.text()?,
            firmware: fields.text()?,
            operations,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Jpeg,
    Heif,
    Raw,
    Tiff,
    Video,
    Folder,
    Other,
}

/// Something on a card.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectInfo {
    pub handle: u32,
    pub kind: Kind,
    /// In bytes. None from 4 GiB on.
    pub length: Option<u32>,
    pub size: [u32; 2],
    /// As the camera tells it, which may be anything. See [safe_name].
    pub name: String,
    /// Such as 20270102T153000, in the time of the camera.
    pub taken: String,
}

impl ObjectInfo {
    pub fn parse(handle: u32, bytes: &[u8]) -> Result<Self> {
        let mut fields = Fields(bytes);
        fields.u32()?; // The card.
        let format = fields.u16()?;
        fields.u16()?; // Whether it is protected.
        let length = fields.u32()?;
        fields.take(2 + 4 * 3)?; // The thumbnail.
        let size = [fields.u32()?, fields.u32()?];
        // Bit depth, the folder, its kind and description, and a number.
        fields.take(4 + 4 + 2 + 4 + 4)?;
        let name = fields.text()?;
        Ok(Self {
            handle,
            kind: kind(format, &name),
            length: (length != u32::MAX).then_some(length),
            size,
            taken: fields.text()?,
            name,
        })
    }
}

/// Nikon has formats of its own, so the name decides except for folders.
fn kind(format: u16, name: &str) -> Kind {
    const FOLDER: u16 = 0x3001;
    if format == FOLDER {
        return Kind::Folder;
    }
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    match ending.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Kind::Jpeg,
        "hif" | "heif" | "heic" => Kind::Heif,
        "nef" | "nrw" => Kind::Raw,
        "tif" | "tiff" => Kind::Tiff,
        "mov" | "mp4" | "nev" | "r3d" => Kind::Video,
        _ => Kind::Other,
    }
}

/// A name to save a file by, if the camera's is nothing but that.
pub fn safe_name(name: &str) -> Option<&str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let safe = !name.is_empty() && !name.starts_with('.') && name.chars().all(plain);
    (safe && name.len() <= 64).then_some(name)
}

/// The digits that the camera shows, which come as numbers after their count.
pub fn pairing_code(bytes: &[u8]) -> Result<String> {
    let mut fields = Fields(bytes);
    let count = fields.u32()? as usize;
    let digits = fields.take(count)?;
    if digits.is_empty() || digits.iter().any(|digit| *digit > 9) {
        return Err(Error::Nonsense("a pairing code without digits"));
    }
    Ok(digits
        .iter()
        .map(|digit| char::from(b'0' + digit))
        .collect())
}
