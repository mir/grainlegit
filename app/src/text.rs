//! Measures text, and rasterises the system font into one texture.

use crate::scene::Rect;
use ab_glyph::{Font, FontVec, PxScale, ScaleFont, VariableFont, point};
use std::collections::HashMap;
use std::sync::OnceLock;

pub const ATLAS: u32 = 1024;

#[cfg(target_os = "android")]
const FONT: &str = "/system/fonts/Roboto-Regular.ttf";
#[cfg(not(target_os = "android"))]
const FONT: &str = "/System/Library/Fonts/Supplemental/Arial.ttf";

/// The normal and the bold font.
fn fonts() -> &'static [FontVec; 2] {
    static FONTS: OnceLock<[FontVec; 2]> = OnceLock::new();
    FONTS.get_or_init(|| {
        [450.0, 600.0].map(|weight| {
            let bytes = std::fs::read(FONT).expect("the system font");
            let mut font = FontVec::try_from_vec(bytes).expect("a valid system font");
            font.set_variation(b"wght", weight);
            font
        })
    })
}

/// Calls `place` with every character and its distance from the start, and returns the width.
fn walk(text: &str, size: f32, bold: bool, mut place: impl FnMut(char, f32)) -> f32 {
    let font = &fonts()[usize::from(bold)];
    let scaled = font.as_scaled(scale(font, size));
    let mut pen = 0.0;
    let mut last = None;
    for character in text.chars() {
        let id = font.glyph_id(character);
        if let Some(last) = last.replace(id) {
            pen += scaled.kern(last, id);
        }
        place(character, pen);
        pen += scaled.h_advance(id);
    }
    pen
}

/// ab_glyph scales by the line height, but a font size is the height of the em.
fn scale(font: &FontVec, size: f32) -> PxScale {
    let em = font.units_per_em().unwrap_or(1000.0);
    PxScale::from(size * font.height_unscaled() / em)
}

pub fn width(text: &str, size: f32, bold: bool) -> f32 {
    walk(text, size, bold, |_, _| {})
}

#[derive(Clone, Copy)]
struct Glyph {
    /// Place in the atlas.
    cell: Rect,
    /// Offset of the cell from the pen on the baseline.
    offset: [f32; 2],
}

pub struct Atlas {
    texture: wgpu::Texture,
    /// None is a glyph without an outline, such as a space.
    glyphs: HashMap<(char, u32, bool), Option<Glyph>>,
    next: [u32; 2],
    row: u32,
}

impl Atlas {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            texture: device.create_texture(&wgpu::TextureDescriptor {
                label: Some("glyphs"),
                size: wgpu::Extent3d {
                    width: ATLAS,
                    height: ATLAS,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            }),
            glyphs: HashMap::new(),
            next: [0; 2],
            row: 0,
        }
    }

    pub fn view(&self) -> wgpu::TextureView {
        self.texture.create_view(&Default::default())
    }

    /// Calls `draw` with the screen rectangle and atlas cell of every glyph.
    pub fn lay_out(
        &mut self,
        queue: &wgpu::Queue,
        text: &str,
        [x, y]: [f32; 2],
        size: f32,
        bold: bool,
        mut draw: impl FnMut(Rect, Rect),
    ) {
        walk(text, size, bold, |character, pen| {
            if let Some(glyph) = self.glyph(queue, character, size, bold) {
                // Whole pixels keep the rasterised edges sharp.
                let rect = Rect {
                    x: (x + pen + glyph.offset[0]).round(),
                    y: (y + glyph.offset[1]).round(),
                    ..glyph.cell
                };
                draw(rect, glyph.cell);
            }
        });
    }

    fn glyph(
        &mut self,
        queue: &wgpu::Queue,
        character: char,
        size: f32,
        bold: bool,
    ) -> Option<Glyph> {
        let key = (character, size.to_bits(), bold);
        if let Some(glyph) = self.glyphs.get(&key) {
            return *glyph;
        }
        let font = &fonts()[usize::from(bold)];
        let glyph = font
            .glyph_id(character)
            .with_scale_and_position(scale(font, size), point(0.0, 0.0));
        let glyph = font.outline_glyph(glyph).and_then(|outline| {
            let bounds = outline.px_bounds();
            let [width, height] = [bounds.width() as u32, bounds.height() as u32];
            if self.next[0] + width > ATLAS {
                self.next = [0, self.next[1] + self.row + 1];
                self.row = 0;
            }
            // The interface needs a few hundred glyphs, so a full atlas would be a bug.
            if width > ATLAS || self.next[1] + height > ATLAS {
                return None;
            }
            let mut coverage = vec![0; (width * height) as usize];
            outline.draw(|x, y, value| {
                coverage[(y * width + x) as usize] = (value * 255.0).round() as u8;
            });
            let [x, y] = self.next;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    ..self.texture.as_image_copy()
                },
                &coverage,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            self.next[0] += width + 1;
            self.row = self.row.max(height);
            Some(Glyph {
                cell: Rect::new(x as f32, y as f32, width as f32, height as f32),
                offset: [bounds.min.x, bounds.min.y],
            })
        });
        self.glyphs.insert(key, glyph);
        glyph
    }
}
