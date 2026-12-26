//! What is around a picture on its sheet, and what happened to the sheet: its border, its edge, its
//! folds, and what it lies on. `wear.wgsl` does this to a sheet before it is printed on.
//!
//! Lengths are in millimetres of the print, from the top left corner of the picture. The picture
//! stays on the pixels, so that its grain is not resampled. The sheet around it is what lies askew.
//!
//! The sizes of folds, fringes and deckles are estimates, chosen by eye.

use crate::darkroom;
use crate::edit::Edit;
use crate::mill::Make;
use crate::paper::{PAPERS, Paper};
use crate::settings::Settings;
use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

/// The folds to choose from. [Mount::folds] is the place in this list.
pub const FOLDS: [&str; 4] = ["None", "Half", "Quarter", "Diagonal"];
const DIAGONAL: u32 = 3;

/// What a print can lie on: a name and its sRGB code values. [Mount::ground] is the place here.
pub const GROUNDS: [(&str, [u8; 3]); 3] = [
    ("Off-white", [233, 230, 223]),
    ("White", [255, 255, 255]),
    ("Dark", [43, 40, 38]),
];

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Mount {
    /// Width of the border, in millimetres. Without one, there is no edge and no table either, and
    /// folds only show in the picture.
    pub border: f64,
    /// Whether the border shows how the print was made: the clear film in a filed carrier, or the
    /// strokes of the brush that coated the sheet. Only for papers with a [BorderStyle].
    pub exposed: bool,
    /// Each number places the picture a little differently on the sheet.
    pub placed: u32,
    /// How it is folded, as a place in [FOLDS]. Each number of `folded` misses in its own way.
    pub folds: u32,
    pub folded: u32,
    /// How thick a fold is, 1 for the material's own, and how worn, from fresh (0) to torn (1).
    pub thickness: f64,
    pub wear: f64,
    /// What it lies on, as a place in [GROUNDS].
    pub ground: u32,
}

impl Default for Mount {
    fn default() -> Self {
        Self {
            border: 0.0,
            exposed: false,
            placed: 0,
            folds: 0,
            folded: 0,
            thickness: 1.0,
            wear: 0.35,
            ground: 0,
        }
    }
}

/// A border that shows how a print was made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BorderStyle {
    /// The clear film around the picture, in a carrier that was filed open.
    Carrier,
    /// The strokes of the brush.
    Brushed,
}

/// The order is shared with wear.wgsl.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Plastic,
    Baryta,
    Rag,
    Cloth,
    Hide,
    /// Hardly frays, and springs back from a fold.
    Wool,
}

/// Table that shows around a sheet, for its shadow and its loose threads.
const TABLE: f64 = 7.0;
/// The widest border that the app offers.
const WIDEST: f64 = 20.0;
/// Borders narrower than this get less of it, so that a border can grow out of nothing.
const NARROW: f64 = 3.0;
/// The print that the places of folds are for.
const USUAL_SIZE: f64 = 254.0;

fn paper(film: &Settings) -> Option<&'static Paper> {
    if !(film.milled() && film.darkroom()) {
        return None;
    }
    PAPERS.get(film.paper as usize - 1)
}

fn kind(paper: &Paper) -> Kind {
    match paper.make {
        Make::Plastic(_) => Kind::Plastic,
        Make::Baryta { .. } => Kind::Baryta,
        Make::Rag { .. } => Kind::Rag,
        Make::Hide(_) => Kind::Hide,
        Make::Cloth(cloth) if cloth.nap.is_some() => Kind::Wool,
        Make::Cloth(_) => Kind::Cloth,
    }
}

impl Settings {
    /// Whether the print has a sheet that can have a border.
    pub fn mounts(&self) -> bool {
        paper(self).is_some()
    }

    /// Whether its sheet keeps a fold.
    pub fn creases(&self) -> bool {
        paper(self).is_some_and(|paper| kind(paper) != Kind::Wool)
    }

    /// The other border that its paper can have, besides a plain one.
    pub fn border_style(&self) -> Option<BorderStyle> {
        match kind(paper(self)?) {
            Kind::Baryta => Some(BorderStyle::Carrier),
            Kind::Rag => Some(BorderStyle::Brushed),
            _ => None,
        }
    }
}

/// A part of the sheet, in pixels from the corner of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub origin: [i32; 2],
    pub extent: [u32; 2],
}

impl Region {
    pub(crate) fn size(self) -> wgpu::Extent3d {
        let [width, height] = self.extent;
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        }
    }
}

impl Edit {
    fn has_mount(&self) -> bool {
        let folded = self.mount.folds > 0 && self.film.creases();
        self.film.mounts() && (self.mount.border > 0.0 || folded)
    }

    /// Pixels that a frame of this size gets on each side for the border and what the sheet lies on.
    pub fn inset(&self, frame: [u32; 2]) -> u32 {
        if !self.has_mount() {
            return 0;
        }
        let border = self.mount.border;
        let table = TABLE * (border / NARROW).min(1.0);
        let edge = frame[0].max(frame[1]);
        ((border + table) / darkroom::pitch_mm(edge, &self.film)).ceil() as u32
    }

    /// Pixels that loose threads stray to the side; see wear.wgsl.
    pub(crate) fn strays(&self, frame: [u32; 2]) -> u32 {
        let Some(paper) = paper(&self.film).filter(|_| self.has_mount()) else {
            return 0;
        };
        let [.., fray] = body(kind(paper), yarn(paper, &self.film), &self.film);
        let pitch = darkroom::pitch_mm(frame[0].max(frame[1]), &self.film);
        (1.05 * fray / pitch).ceil() as u32
    }

    /// Size of the finished picture for a frame of this size.
    pub fn framed(&self, frame: [u32; 2]) -> [u32; 2] {
        let inset = self.inset(frame);
        frame.map(|side| side + 2 * inset)
    }

    /// The sheet under a part of the frame, with the border beside it if the part ends where the
    /// frame does. None without a mount. One with room is as large as for the widest border, so that
    /// a border can grow without another sheet and other textures.
    pub(crate) fn region(
        &self,
        origin: [u32; 2],
        extent: [u32; 2],
        frame: [u32; 2],
        roomy: bool,
    ) -> Option<Region> {
        if !self.has_mount() {
            return None;
        }
        let inset = match self.inset(frame) {
            0 => 0,
            inset if roomy => {
                let pitch = darkroom::pitch_mm(frame[0].max(frame[1]), &self.film);
                inset.max(((WIDEST + TABLE) / pitch).ceil() as u32)
            }
            inset => inset,
        };
        let before = origin.map(|first| if first == 0 { inset } else { 0 });
        let after = [0, 1].map(|i| {
            if origin[i] + extent[i] == frame[i] {
                inset
            } else {
                0
            }
        });
        Some(Region {
            origin: [0, 1].map(|i| origin[i] as i32 - before[i] as i32),
            extent: [0, 1].map(|i| before[i] + extent[i] + after[i]),
        })
    }

    /// The edit without a border or folds, for what shows only the picture.
    pub fn unmounted(self) -> Self {
        Self {
            mount: Mount::default(),
            ..self
        }
    }
}

// The order is shared with wear.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Params {
    size: [f32; 2],
    origin: [i32; 2],
    moved: [f32; 2],
    turn: f32,
    pitch: f32,
    kind: u32,
    folds: u32,
    wide: f32,
    wear: f32,
    bend: f32,
    fray: f32,
    thick: f32,
    relief: f32,
    skew: [f32; 4],
    slant: [f32; 4],
    yarn: [f32; 2],
    strain: f32,
    wander: f32,
    seed: [u32; 2],
    salts: [u32; 2],
    upright: u32,
    exposed: u32,
    unused: [u32; 2],
}

/// The sheet around a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mounting {
    pub region: Region,
    pub params: Params,
    /// Light from what it lies on, and from its inside where it is torn.
    ground: [f32; 4],
    core: [f32; 4],
}

impl Mounting {
    /// The numbers of a print on this sheet. `at` is the place of the negative in the frame.
    pub fn print(&self, params: &mut darkroom::Params, at: [u32; 2]) {
        params.origin = self.region.origin.map(|v| v as u32);
        params.inset = [0, 1].map(|i| at[i] as i32 - self.region.origin[i]);
        params.exposed = self.params.exposed;
        params.size = self.params.size;
        params.ground = self.ground;
        params.core = self.core;
        // The sheet has it already.
        params.relief = 1.0;
    }
}

/// Random numbers that stay the same for a seed.
struct Dice(u64);

impl Dice {
    fn new(seed: u64, turn: u32, layer: u64) -> Self {
        Self(seed ^ (u64::from(turn) << 32) ^ layer.wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }

    fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + self.unit() * (high - low)
    }

    fn side(&mut self) -> f64 {
        if self.unit() < 0.5 { -1.0 } else { 1.0 }
    }

    /// Off to one side or the other by this much.
    fn miss(&mut self, low: f64, high: f64) -> f64 {
        self.side() * self.between(low, high)
    }
}

/// A point on a random diagonal fold, and its direction. Most take off a corner of the sheet, small
/// ones more often than large ones, and about one in seven crosses the picture.
fn diagonal(dice: &mut Dice, [width, height]: [f64; 2], wide: f64) -> [f64; 4] {
    let scale = width.max(height) / USUAL_SIZE;
    if dice.unit() < 0.15 {
        let at = [width, height].map(|side| side * dice.between(0.4, 0.6));
        let (sin, cos) = dice.miss(0.3, 1.25).sin_cos();
        return [at[0], at[1], cos, sin];
    }
    let [right, low] = [dice.side(), dice.side()];
    let corner = |side: f64, length: f64| if side > 0.0 { length + wide } else { -wide };
    // How far from the corner it meets the two sides.
    let along = scale * (24.0 + 76.0 * dice.unit().powf(1.7));
    let down = (along * dice.between(0.6, 1.6)).min(110.0 * scale);
    let far = along.hypot(down);
    [
        corner(right, width) - right * along / 2.0,
        corner(low, height) - low * down / 2.0,
        along / far,
        -low * right * down / far,
    ]
}

/// Half the width of a fold, how thick the sheet is, and how deep a cut frays, in millimetres.
fn body(kind: Kind, yarn: [f64; 2], film: &Settings) -> [f64; 3] {
    match kind {
        Kind::Plastic => [0.35, 0.2, 0.0],
        Kind::Baryta => [0.4, 0.25, 0.0],
        Kind::Rag => [0.9, 0.42, 0.0],
        // Loose, thick threads fall out of the weave more easily.
        Kind::Cloth => [1.2, 0.8 * yarn[1], (0.9 + 2.0 * yarn[1]).min(2.4)],
        Kind::Hide => [2.4, 0.75, 0.0],
        // Here it is the longest hair at the cut.
        Kind::Wool => {
            let made = &film.making;
            [
                1.0,
                0.6,
                (2.2 * made.fluff.clamp(0.0, 1.5) * made.length).min(4.0),
            ]
        }
    }
}

/// Millimetres between the warp and between the weft of cloth.
fn yarn(paper: &Paper, film: &Settings) -> [f64; 2] {
    match paper.make {
        Make::Cloth(cloth) => {
            let cloth = cloth.made(&film.making);
            [cloth.warp.spacing, cloth.weft.spacing]
        }
        _ => [1.0; 2],
    }
}

/// Light from the inside of a torn sheet: brown pulp, white pulp between plastic, or rough hide.
fn core(kind: Kind) -> [f32; 4] {
    match kind {
        Kind::Baryta => [0.60, 0.52, 0.41, 0.0],
        Kind::Hide => [0.44, 0.29, 0.17, 0.0],
        _ => [0.74, 0.71, 0.65, 0.0],
    }
}

/// The part of the sheet around a frame. None without a mount.
pub fn mounting(edit: &Edit, frame: [u32; 2], seed: u64, region: Region) -> Option<Mounting> {
    if !edit.has_mount() {
        return None;
    }
    let (film, mount) = (&edit.film, &edit.mount);
    let paper = paper(film)?;
    let kind = kind(paper);
    let pitch = darkroom::pitch_mm(frame[0].max(frame[1]), film);
    let size = frame.map(|side| f64::from(side) * pitch);
    let wide = mount.border;
    let scale = size[0].max(size[1]) / USUAL_SIZE;

    let mut dice = Dice::new(seed, mount.placed, 1);
    // Up to a ninth of the border off the middle, and up to a quarter of a degree askew. Without a
    // border there is no room for that.
    let moved = [(); 2].map(|()| wide * dice.miss(0.02, 0.11));
    let turn = dice.miss(0.0008, 0.0042) * (wide / 6.0).min(1.0);
    let edge_salt = dice.bits() as u32;

    let mut dice = Dice::new(seed, mount.folded, 2 + u64::from(mount.folds));
    // Half and quarter are meant to be straight, and miss by up to two degrees.
    let skew = [(); 2].map(|()| [dice.miss(0.012, 0.036), scale * dice.miss(0.6, 4.0)]);
    let slant = diagonal(&mut dice, size, wide);
    let fold_salt = dice.bits() as u32;

    let yarn = yarn(paper, film);
    let (strain, wander) = match paper.make {
        Make::Cloth(cloth) => {
            let cloth = cloth.made(&film.making);
            (cloth.strain, cloth.wander)
        }
        _ => (0.0, 0.0),
    };
    let [bend, thick, fray] = body(kind, yarn, film);
    let linear = |code: u8| {
        let code = f32::from(code) / 255.0;
        if code <= 0.04045 {
            code / 12.92
        } else {
            ((code + 0.055) / 1.055).powf(2.4)
        }
    };
    let ground = GROUNDS.get(mount.ground as usize).unwrap_or(&GROUNDS[0]).1;
    let [red, green, blue] = ground.map(linear);
    let exposed = match film.border_style().filter(|_| mount.exposed) {
        None => 0,
        Some(BorderStyle::Carrier) => 1,
        Some(BorderStyle::Brushed) => 2,
    };
    let floats = |values: [f64; 2]| values.map(|value| value as f32);
    let seed = seed ^ crate::emulsion::PRINT_SEED_MASK;
    let params = Params {
        size: floats(size),
        origin: region.origin,
        moved: floats(moved),
        turn: turn as f32,
        pitch: pitch as f32,
        kind: kind as u32,
        folds: if film.creases() {
            mount.folds.min(DIAGONAL)
        } else {
            0
        },
        wide: wide as f32,
        wear: mount.wear.clamp(0.0, 1.0) as f32,
        bend: (bend * mount.thickness.clamp(0.1, 4.0)) as f32,
        fray: fray as f32,
        thick: thick as f32,
        relief: film.paper_texture.max(0.0) as f32,
        skew: [skew[0][0], skew[0][1], skew[1][0], skew[1][1]].map(|value| value as f32),
        slant: slant.map(|value| value as f32),
        yarn: floats(yarn),
        strain: strain as f32,
        wander: wander as f32,
        seed: [seed as u32, (seed >> 32) as u32],
        salts: [edge_salt, fold_salt],
        upright: u32::from(size[1] > size[0]),
        exposed,
        unused: [0; 2],
    };
    Some(Mounting {
        region,
        params,
        ground: [red, green, blue, 0.0],
        core: core(kind),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printed(id: &str, mount: Mount) -> Edit {
        let paper = PAPERS.iter().position(|paper| paper.id == id).unwrap() as u32 + 1;
        Edit {
            film: Settings {
                film_model: crate::settings::FILM_MODEL,
                paper,
                ..Settings::default()
            },
            mount,
            ..Edit::default()
        }
    }

    #[test]
    fn a_border_goes_around_the_picture() {
        let border = |border| Mount {
            border,
            ..Mount::default()
        };
        let frame = [2540, 1690];
        assert_eq!(printed("soft", border(0.0)).framed(frame), frame);
        // Ten pixels to a millimetre.
        assert_eq!(printed("soft", border(10.0)).inset(frame), 170);
        // It grows out of nothing.
        assert!(printed("soft", border(0.5)).inset(frame) < 20);
        let mut scan = printed("soft", border(10.0));
        scan.film.paper = 0;
        assert_eq!(scan.inset(frame), 0, "a scan has no sheet");
    }

    #[test]
    fn wool_springs_back_from_a_fold() {
        let folded = Mount {
            folds: 1,
            ..Mount::default()
        };
        assert_eq!(printed("wool", folded).inset([1000; 2]), 0);
        let frame = [1000; 2];
        let region = |id| printed(id, folded).region([0, 0], frame, frame, true);
        assert_eq!(region("wool"), None);
        // Folds alone leave the picture as large as it is.
        let whole = Region {
            origin: [0, 0],
            extent: frame,
        };
        assert_eq!(region("linen"), Some(whole));
    }

    #[test]
    fn random_folds_meet_the_sheet() {
        let size = [254.0, 169.0];
        for seed in 0..500 {
            let [x, y, right, down] = diagonal(&mut Dice::new(seed, 0, 5), size, 10.0);
            assert!((-10.0..=264.0).contains(&x) && (-10.0..=179.0).contains(&y));
            assert!((right.hypot(down) - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_growing_border_keeps_its_textures() {
        let frame = [1600, 1200];
        let region = |border| {
            let mount = Mount {
                border,
                ..Mount::default()
            };
            printed("soft", mount).region([0, 0], frame, frame, true)
        };
        assert_eq!(region(0.5), region(20.0));
        assert_eq!(region(0.0), None);
    }
}
