//! What is around a picture on its sheet, and what happened to the sheet: its border, its edge, its
//! folds, and what it lies on. `wear.wgsl` does this to a sheet before it is printed on.
//!
//! Lengths are in millimetres of the print, from the top left corner of the picture. The picture
//! stays on the pixels, and the sheet around it is what lies askew. Only what bends the sheet moves both;
//! see [shifts](crate::shifts).
//!
//! The sizes of folds, fringes and deckles are estimates, chosen by eye.

use crate::age::{self, Age};
use crate::darkroom;
use crate::edit::Edit;
use crate::lamp;
use crate::layers;
use crate::mill::Make;
use crate::paper::{PAPERS, Paper};
use crate::parts::{Chosen, Scene};
use crate::settings::Printing;
use crate::shifts::{self, Lies, Shifts};
use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

/// The folds to choose from. [Mount::folds] is the place in this list.
pub const FOLDS: [&str; 4] = ["None", "Half", "Quarter", "Diagonal"];
const DIAGONAL: u32 = 3;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Mount {
    /// Each number is another piece of the same paper or cloth, with wrinkles, threads, ripples and
    /// strokes of the brush of its own.
    pub sheet: u32,
    /// Width of the border, in millimetres. Without one, there is no edge and no shadow either, and
    /// folds only show in the picture.
    pub border: f64,
    /// Whether the border shows how the print was made: the clear film in a filed carrier, or the
    /// strokes of the brush that coated the sheet. Only for papers with a [BorderStyle].
    pub exposed: bool,
    /// How much it was handled, 1 for the usual: how many short tears and rubbed places its sides
    /// have, and how far its corners are bent. Each number of `handled` does it in other places.
    pub handling: f64,
    pub handled: u32,
    /// How it is folded, as a place in [FOLDS]. Each number of `folded` misses in its own way.
    pub folds: u32,
    pub folded: u32,
    /// How many big tears it has. Each number of `torn` places and shapes them differently.
    pub tears: u32,
    pub torn: u32,
    /// How far they reach, 1 for the usual.
    pub tear_length: f64,
    /// How far they gape, and how much of the inside of a stiff sheet shows beside them.
    pub tear_width: f64,
    pub torn_edge: f64,
    /// How far its corners are bent, for how much it was handled.
    pub corners: f64,
    /// How thick a fold is, 1 for the material's own, and how worn, from fresh (0) to torn (1).
    pub thickness: f64,
    pub wear: f64,
    /// Whether a print without a border or folds also lies beside the lamp, where dust and slight
    /// marks show on it.
    pub lit: bool,
    /// How much of that light there is, from the even light of a picture (0) to all of it (1).
    pub light: f64,
    /// How much dust and how many scratches it has there, 1 for the usual. Each number of `dusted`
    /// puts them, the bent corners and the lamp elsewhere.
    pub dust: f64,
    pub dusted: u32,
    /// How it was kept, as a place in [age::AGING]. Each number of `aging_turn` damages it elsewhere.
    pub aging: u32,
    pub aging_turn: u32,
    /// How long, from new (0) to as old as it gets (1), and how far an album yellowed it, from the edge
    /// alone (0) to all of it (1).
    pub age: f64,
    pub yellowing: f64,
    /// Width of the layer for tests; see layers.rs.
    #[cfg(test)]
    pub swatch: f64,
    /// How far the shift for tests moves the print; see shifts.rs.
    #[cfg(test)]
    pub push: f64,
}

impl Default for Mount {
    fn default() -> Self {
        Self {
            sheet: 0,
            border: 0.0,
            exposed: false,
            handling: 1.0,
            handled: 0,
            folds: 0,
            folded: 0,
            tears: 0,
            torn: 0,
            tear_length: 1.0,
            tear_width: 1.0,
            torn_edge: 1.0,
            corners: 1.0,
            thickness: 1.0,
            wear: 0.35,
            lit: false,
            light: 1.0,
            dust: 1.0,
            dusted: 0,
            aging: 0,
            aging_turn: 0,
            age: 0.5,
            yellowing: 0.2,
            #[cfg(test)]
            swatch: 0.0,
            #[cfg(test)]
            push: 0.0,
        }
    }
}

impl Mount {
    /// Millimetres of the image beside the sheet.
    fn margin(&self) -> f64 {
        let around = AROUND * (self.border / NARROW).min(1.0);
        around.max(layers::margin(self))
    }

    /// The seed of the sheet of a photo, and of what is on it in all places.
    pub(crate) fn sheet_seed(&self, seed: u64) -> u64 {
        seed ^ u64::from(self.sheet).wrapping_mul(0x9e37_79b9_7f4a_7c15)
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
    /// Hardly frays, and springs back from a fold.
    Wool,
}

impl Kind {
    /// Whether it gives a lot before it tears.
    fn stretches(self) -> bool {
        matches!(self, Self::Cloth | Self::Wool)
    }
}

/// The thinnest fold, compared with the material's own.
const FINEST: f64 = 0.25;
/// Room around a sheet, for its shadow and its loose threads.
const AROUND: f64 = 7.0;
/// The widest border that the app offers.
const WIDEST: f64 = 20.0;
/// Borders narrower than this get less of it, so that a border can grow out of nothing.
const NARROW: f64 = 3.0;
/// The print that the places of folds are for.
const USUAL_SIZE: f64 = 254.0;

pub(crate) fn paper(film: &Printing) -> Option<&'static Paper> {
    if !film.darkroom() {
        return None;
    }
    PAPERS.get(film.paper as usize - 1)
}

fn kind(paper: &Paper) -> Kind {
    match paper.make {
        Make::Plastic(_) => Kind::Plastic,
        Make::Baryta { .. } => Kind::Baryta,
        Make::Rag { .. } => Kind::Rag,
        Make::Cloth(cloth) if cloth.nap.is_some() => Kind::Wool,
        Make::Cloth(_) => Kind::Cloth,
    }
}

impl Printing {
    /// Whether the print has a sheet that can have a border.
    pub fn mounts(&self) -> bool {
        paper(self).is_some()
    }

    /// Whether its sheet keeps a fold.
    pub fn creases(&self) -> bool {
        paper(self).is_some_and(|paper| kind(paper) != Kind::Wool)
    }

    /// Whether its corners stay bent, and a tear shows its inside. Cloth is limp and does neither.
    pub fn stiff(&self) -> bool {
        paper(self).is_some_and(|paper| !kind(paper).stretches())
    }

    /// The ways of [age::AGING] in which it gets old, besides none. Gelatin on a smooth base sticks and
    /// cracks, and cloth fades and frays.
    pub fn agings(&self) -> &'static [u32] {
        match paper(self).map(kind) {
            Some(Kind::Plastic | Kind::Baryta) => &[age::GLASS, age::ALBUM],
            Some(Kind::Cloth | Kind::Wool) => &[age::SUN],
            _ => &[],
        }
    }

    /// Whether its sheet has soft wrinkles.
    pub fn wrinkles(&self) -> bool {
        paper(self).is_some_and(|paper| kind(paper).stretches())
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
        let folded = self.mount.folds > 0 && self.film.print.creases();
        let wears = self.mount.border > 0.0 || folded || self.mount.lit || self.ages();
        self.film.print.mounts() && wears
    }

    /// Whether years left something on its print.
    fn ages(&self) -> bool {
        let mount = &self.mount;
        mount.age > 0.0 && self.film.print.agings().contains(&mount.aging)
    }

    /// Whether parts of the finished image can be clear: beside the sheet, or where a fold split it.
    pub fn is_clear(&self) -> bool {
        let folded = self.mount.folds > 0 && self.film.print.creases();
        self.film.print.mounts() && (self.mount.border > 0.0 || folded)
    }

    /// Pixels that a frame of this size gets on each side for the border and what is around the sheet.
    pub fn inset(&self, frame: [u32; 2]) -> u32 {
        if !self.has_mount() {
            return 0;
        }
        let border = self.mount.border;
        let edge = frame[0].max(frame[1]);
        ((border + self.mount.margin()) / darkroom::pitch_mm(edge, &self.film.print)).ceil() as u32
    }

    /// The side and the place along it, in millimetres, of the first big tear in a square print.
    pub(crate) fn first_tear(&self, size: f64, seed: u64) -> Option<(usize, f64)> {
        let kind = kind(paper(&self.film.print)?);
        let mut dice = Dice::new(seed, self.mount.torn, 10);
        let [first, ..] = rips(&mut dice, [size; 2], &self.mount, kind, 0.0);
        (first.side >= 0.0).then_some((first.side as usize, f64::from(first.along)))
    }

    /// The same as [Self::inset] for the widest border.
    pub(crate) fn room(&self, frame: [u32; 2]) -> u32 {
        let pitch = darkroom::pitch_mm(frame[0].max(frame[1]), &self.film.print);
        ((WIDEST + AROUND) / pitch).ceil() as u32
    }

    /// Pixels to the side that ink runs further than when it was new, where cloth got wet.
    pub(crate) fn bleeds(&self, frame: [u32; 2]) -> u32 {
        if self.ages() && self.mount.aging == age::SUN {
            darkroom::bleeding(frame[0].max(frame[1]), &self.film.print)
        } else {
            0
        }
    }

    /// Pixels to the side that loose threads stray, or that the rim of the sheet depends on; see
    /// wear.wgsl and lamp.wgsl.
    pub(crate) fn strays(&self, frame: [u32; 2]) -> u32 {
        let Some(paper) = paper(&self.film.print).filter(|_| self.has_mount()) else {
            return 0;
        };
        let [.., fray] = body(kind(paper), yarn(paper, &self.film.print), &self.film.print);
        let pitch = darkroom::pitch_mm(frame[0].max(frame[1]), &self.film.print);
        ((1.05 * fray).max(0.5) / pitch).ceil() as u32 + 1
    }

    /// Pixels to the side that its picture may come from, where wrinkles and folds move it.
    pub(crate) fn moves(&self, frame: [u32; 2]) -> u32 {
        if self.has_mount() {
            shifts::reach(self, frame)
        } else {
            0
        }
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
            inset if roomy => inset.max(self.room(frame)),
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
    wide: f32,
    wear: f32,
    fray: f32,
    thick: f32,
    relief: f32,
    exposed: u32,
    limp: u32,
    folds: Folds,
    yarn: [f32; 2],
    strain: f32,
    wander: f32,
    seed: [u32; 2],
    salts: [u32; 2],
    marks: [[f32; 4]; MARKS],
    rips: [Rip; RIPS],
}

/// The sheet around a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Mounting {
    pub region: Region,
    pub params: Params,
    pub lamp: lamp::Params,
    pub layers: Chosen,
    /// None if nothing moves the print.
    pub shifts: Option<Shifts>,
    /// None for one that is as new.
    pub age: Option<Age>,
}

impl Params {
    /// Whether the shader needs the code of limp cloth.
    pub fn limp(&self) -> bool {
        self.limp != 0
    }
}

impl Mounting {
    /// The numbers of a print on this sheet. `at` is the place of the negative in the frame.
    pub fn print(&self, params: &mut darkroom::Params, at: [u32; 2]) {
        params.origin = self.region.origin.map(|v| v as u32);
        params.inset = [0, 1].map(|i| at[i] as i32 - self.region.origin[i]);
        params.exposed = self.params.exposed;
        params.size = self.params.size;
        params.lamp = self.lamp.share;
        // The sheet has it already.
        params.relief = 1.0;
    }
}

/// Random numbers that stay the same for a seed.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64, turn: u32, layer: u64) -> Self {
        Self(seed ^ (u64::from(turn) << 32) ^ layer.wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }

    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn unit(&mut self) -> f64 {
        (self.bits() >> 11) as f64 / (1_u64 << 53) as f64
    }

    pub fn between(&mut self, low: f64, high: f64) -> f64 {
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

/// The most marks that handling leaves on the sides of a sheet, and the most that are usual.
const MARKS: usize = 15;
const USUAL_MARKS: usize = 10;
/// The handling that leaves all of them.
const WORST: f64 = 3.0;
/// Kinds of marks. The order is shared with wear.wgsl.
const TEAR: u32 = 0;
const RUB: u32 = 1;
/// Half the length of a rubbed place, in depths. As in wear.wgsl.
const RUBBED: f64 = 7.0;

/// Up to [MARKS] slight marks on the sides of a sheet: short tears and rubbed places. More handling
/// adds some to those that there are, and the last one grows out of nothing. Each has the side plus four times the kind, the place along the side, the depth, and the lean. A side below
/// zero is no mark. Where they are does not depend on the border, so they stay while it grows.
fn marks(
    dice: &mut Dice,
    [width, height]: [f64; 2],
    wide: f64,
    sheet: Kind,
    fray: f64,
    handling: f64,
) -> [[f32; 4]; MARKS] {
    let mut marks = [[-1.0; 4]; MARKS];
    // The fringe of cloth is gone already, so its marks begin behind it. None reaches the picture.
    let fringe = if sheet == Kind::Cloth { fray } else { 0.0 };
    let room = 0.75 * wide - fringe;
    if room <= 0.0 {
        return marks;
    }
    let usual = (dice.unit() * (USUAL_MARKS + 1) as f64).floor();
    let amount = if handling <= 1.0 {
        usual * handling.max(0.0)
    } else {
        let more = ((handling - 1.0) / (WORST - 1.0)).min(1.0);
        usual + (MARKS as f64 - usual) * more
    };
    let count = amount.ceil() as usize;
    let mut taken: Vec<(u32, f64, f64)> = Vec::new();
    // Two marks in one place look like a mistake. A few more tries find room for most of them.
    for _ in 0..4 * count.max(usual as usize) {
        if taken.len() == count {
            break;
        }
        // Left, top, right and bottom. A longer side gets more of them.
        let upright = dice.unit() * (width + height) < height;
        let side = 2 * u32::from(dice.unit() < 0.5) + u32::from(!upright);
        let along = if upright { height } else { width } * dice.between(0.02, 0.98);
        let kind = if dice.unit() < 0.5 { TEAR } else { RUB };
        let large = dice.unit().powf(1.5);
        let lean = dice.miss(0.1, 0.7);
        let (depth, reach) = match kind {
            TEAR => (2.2 + 3.6 * large, 5.0),
            _ => {
                let depth = 0.8 + 1.2 * large;
                (depth, RUBBED * depth)
            }
        };
        if taken
            .iter()
            .any(|&(other, at, far)| other == side && (at - along).abs() < far + reach)
        {
            continue;
        }
        let grown = (amount - taken.len() as f64).min(1.0);
        marks[taken.len()] = [
            f64::from(side + 4 * kind),
            along,
            fringe + grown * depth.min(room),
            lean,
        ]
        .map(|value| value as f32);
        taken.push((side, along, reach));
    }
    marks
}

/// A big tear, which may reach into the picture. The order is shared with wear.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Rip {
    /// Left, top, right and bottom, or below zero for none.
    side: f32,
    /// Its place along the side, from the corner of the picture, and its depth from the edge.
    along: f32,
    depth: f32,
    /// Half its width at the edge.
    half: f32,
    /// How far it goes sideways for its depth, evenly and more and more.
    lean: f32,
    bend: f32,
    /// Width of the inside that shows beside it, on the side of its sign.
    lip: f32,
    /// Its place in the noise.
    salt: f32,
}

/// The most big tears that a print can have.
const RIPS: usize = 4;

/// Borders for which tears are kept apart. The sides of the sheet move with its border, and tears
/// have to stay in their places while it grows.
const BORDERS: [f64; 5] = [0.0, 5.0, 10.0, 15.0, WIDEST];

/// Places along a tear for each of [BORDERS]: its smooth line, from the edge to its end.
type Path = [[[f64; 2]; 24]; BORDERS.len()];

fn path(
    [width, height]: [f64; 2],
    side: u32,
    along: f64,
    depth: f64,
    lean: f64,
    bend: f64,
) -> Path {
    BORDERS.map(|wide| {
        std::array::from_fn(|step| {
            let c = depth * step as f64 / 23.0;
            let beside = along + lean * c + bend * c * c / depth;
            match side {
                0 => [c - wide, beside],
                1 => [beside, c - wide],
                2 => [width + wide - c, beside],
                _ => [beside, height + wide - c],
            }
        })
    })
}

/// Whether two tears come closer than this for any border.
fn meet(one: &Path, other: &Path, spare: f64) -> bool {
    one.iter().zip(other).any(|(one, other)| {
        one.iter().any(|a| {
            other
                .iter()
                .any(|b| (a[0] - b[0]).hypot(a[1] - b[1]) < spare)
        })
    })
}

/// The most that a big tear strays from its smooth line; see wear.wgsl.
fn strays(sheet: Kind) -> f64 {
    match sheet {
        // With how far a thread is from straight.
        Kind::Cloth => 4.0,
        Kind::Wool => 1.5,
        _ => 4.1,
    }
}

/// Takes away the small tears that would run into big ones.
fn clear(marks: &mut [[f32; 4]; MARKS], rips: &[Rip; RIPS], size: [f64; 2], sheet: Kind) {
    let paths: Vec<_> = rips
        .iter()
        .filter(|rip| rip.side >= 0.0)
        .map(|rip| {
            let [along, depth, lean, bend] =
                [rip.along, rip.depth, rip.lean, rip.bend].map(f64::from);
            path(size, rip.side as u32, along, depth, lean, bend)
        })
        .collect();
    let kept: Vec<_> = marks
        .iter()
        .copied()
        .filter(|mark| {
            if mark[0] < 0.0 || mark[0] as u32 / 4 != TEAR {
                return mark[0] >= 0.0;
            }
            // As deep as the deepest, so that a growing border does not change which ones stay.
            let own = path(
                size,
                mark[0] as u32 % 4,
                mark[1].into(),
                8.2,
                mark[3].into(),
                0.0,
            );
            !paths.iter().any(|rip| meet(rip, &own, strays(sheet) + 2.0))
        })
        .collect();
    *marks = [[-1.0; 4]; MARKS];
    marks[..kept.len()].copy_from_slice(&kept);
}

/// As many big tears as the mount has, of all sizes and directions.
fn rips(
    dice: &mut Dice,
    [width, height]: [f64; 2],
    mount: &Mount,
    sheet: Kind,
    fray: f64,
) -> [Rip; RIPS] {
    let none = Rip {
        side: -1.0,
        ..Rip::zeroed()
    };
    let mut rips = [none; RIPS];
    let wide = mount.border;
    if wide <= 0.0 || mount.tear_length <= 0.0 {
        return rips;
    }
    // Shorter ones keep the places of the usual ones.
    let longest = mount.tear_length.max(1.0);
    let share = mount.tear_length / longest;
    // They grow with the print, and out of nothing with the border.
    let scale = width.max(height) / USUAL_SIZE;
    let grown = (wide / NARROW).min(1.0);
    let fringe = if sheet == Kind::Cloth { fray } else { 0.0 };
    let count = (mount.tears as usize).min(RIPS);
    let mut paths: Vec<Path> = Vec::new();
    for index in 0..count {
        const ATTEMPTS: u32 = 60;
        for attempt in 0..ATTEMPTS {
            let upright = dice.unit() * (width + height) < height;
            let side = 2 * u32::from(dice.unit() < 0.5) + u32::from(!upright);
            let along = if upright { height } else { width } * dice.between(0.06, 0.94);
            let depth = longest * scale * (13.0 + 35.0 * dice.unit().powf(1.4));
            // Its sides still nearly meet, since nothing is missing between them.
            let open = dice.between(0.004, 0.017);
            let [lean, bend] = [dice.miss(0.0, 0.6), dice.miss(0.1, 0.5)];
            let lip = dice.side() * scale * dice.between(0.25, 1.1);
            let salt = dice.between(200.0, 900.0);
            // Threads lead a tear in cloth straight in.
            let (depth, open, turn) = match sheet {
                // Pulled, they open, and only felt lets a tear go where it wants.
                Kind::Cloth => (depth, 0.008 + 1.6 * open, 0.03),
                Kind::Wool => (depth, 0.01 + 1.6 * open, 0.6),
                _ => (depth, open, 1.0),
            };
            // They get shorter as long as there is no room for them.
            let depth = depth * (1.0 - f64::from(attempt) / f64::from(ATTEMPTS + 10));
            let [lean, bend] = [turn * lean, turn * bend];
            let near = |other: &Rip| {
                other.side == side as f32 && (f64::from(other.along) - along).abs() < 16.0 * scale
            };
            let shortest = 0.42 * width.min(height);
            let own = path(
                [width, height],
                side,
                along,
                (depth + fringe).min(shortest),
                lean,
                bend,
            );
            let spare = 2.0 * strays(sheet) + if sheet.stretches() { 4.0 } else { 2.0 };
            let meets = paths.iter().any(|other| meet(other, &own, spare));
            if attempt + 1 < ATTEMPTS && (meets || rips[..index].iter().any(near)) {
                continue;
            }
            paths.push(own);
            let depth = (share * grown * depth + fringe).min(shortest);
            rips[index] = Rip {
                side: side as f32,
                along: along as f32,
                depth: depth as f32,
                half: (mount.tear_width * open * depth) as f32,
                lean: lean as f32,
                bend: bend as f32,
                lip: (mount.torn_edge * share * grown * lip) as f32,
                salt: salt as f32,
            };
            break;
        }
    }
    rips
}

/// Half the width of a fold, how thick the sheet is, and how deep a cut frays, in millimetres.
fn body(kind: Kind, yarn: [f64; 2], film: &Printing) -> [f64; 3] {
    match kind {
        Kind::Plastic => [0.35, 0.2, 0.0],
        Kind::Baryta => [0.4, 0.25, 0.0],
        Kind::Rag => [0.9, 0.42, 0.0],
        // Loose, thick threads fall out of the weave more easily.
        Kind::Cloth => [1.2, 0.8 * yarn[1], (0.9 + 2.0 * yarn[1]).min(2.4)],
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
fn yarn(paper: &Paper, film: &Printing) -> [f64; 2] {
    match paper.make {
        Make::Cloth(cloth) => {
            let cloth = cloth.made(&film.making);
            [cloth.warp.spacing, cloth.weft.spacing]
        }
        _ => [1.0; 2],
    }
}

/// Light from the inside of a torn sheet: brown pulp, or white pulp between plastic.
fn core(kind: Kind) -> [f32; 4] {
    match kind {
        Kind::Baryta => [0.60, 0.52, 0.41, 0.0],
        _ => [0.74, 0.71, 0.65, 0.0],
    }
}

/// The folds of a sheet, if any. The order is shared with folds.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Folds {
    skew: [f32; 4],
    slant: [f32; 4],
    kind: u32,
    upright: u32,
    bend: f32,
    crease: f32,
    ridge: f32,
    unused: [f32; 3],
}

impl Folds {
    pub fn any(&self) -> bool {
        self.kind > 0
    }
}

/// Where the folds of a print miss, and the salt of what is uneven about them.
fn fold_dice(scene: &Scene) -> ([[f64; 2]; 2], [f64; 4], u32) {
    let mount = &scene.edit.mount;
    let scale = scene.size[0].max(scene.size[1]) / USUAL_SIZE;
    let mut dice = Dice::new(scene.seed, mount.folded, 2 + u64::from(mount.folds));
    // Half and quarter are meant to be straight, and miss by up to two degrees.
    let skew = [(); 2].map(|()| [dice.miss(0.012, 0.036), scale * dice.miss(0.6, 4.0)]);
    let slant = diagonal(&mut dice, scene.size, mount.border);
    (skew, slant, dice.bits() as u32)
}

/// How deep a fold is and half its width, for this sheet.
fn fold_shape(edit: &Edit) -> Option<[f64; 3]> {
    let film = &edit.film.print;
    let paper = paper(film)?;
    let kind = kind(paper);
    let [bend, ..] = body(kind, yarn(paper, film), film);
    // A fold can't get finer than this, and gets flatter instead.
    let thickness = edit.mount.thickness.clamp(0.0, 4.0);
    let bend = bend * thickness.max(FINEST);
    // Cloth is limp, and does not keep a sharp ridge.
    let ridge = if kind.stretches() { 0.2 } else { 0.5 };
    let ridge = ridge * bend.sqrt().recip().min(1.0);
    Some([bend, (thickness / FINEST).min(1.0), ridge])
}

/// None without a sheet. One that is not folded has the kind 0.
pub(crate) fn folds(scene: &Scene) -> Option<Folds> {
    let edit = scene.edit;
    let [bend, crease, ridge] = fold_shape(edit)?.map(|value| value as f32);
    let (skew, slant, _) = fold_dice(scene);
    let creases = edit.film.print.creases();
    Some(Folds {
        skew: [skew[0][0], skew[0][1], skew[1][0], skew[1][1]].map(|value| value as f32),
        slant: slant.map(|value| value as f32),
        kind: if creases {
            edit.mount.folds.min(DIAGONAL)
        } else {
            0
        },
        upright: u32::from(scene.size[1] > scene.size[0]),
        bend,
        crease,
        ridge,
        unused: [0.0; 3],
    })
}

/// The most that folds lift a sheet above its place or below it, in millimetres.
pub(crate) fn fold_height(edit: &Edit) -> f64 {
    let count = match edit.mount.folds {
        0 => return 0.0,
        2 => 2.0,
        _ => 1.0,
    };
    let Some([bend, crease, ridge]) = fold_shape(edit).filter(|_| edit.film.print.creases()) else {
        return 0.0;
    };
    // The halves, and the ridge at its widest; see `folded` in folds.wgsl.
    count * crease * (0.5 * 0.049 * 75.0 + 1.35 * bend * ridge * 0.5_f64.exp())
}

/// The wrinkles of a print without a mount, such as a chart. They shade it and leave the picture alone.
pub fn unmoved(edit: &Edit, frame: [u32; 2], seed: u64, origin: [u32; 2]) -> Option<Shifts> {
    let film = &edit.film.print;
    let pitch = darkroom::pitch_mm(frame[0].max(frame[1]), film);
    let scene = Scene {
        edit,
        size: frame.map(|side| f64::from(side) * pitch),
        wide: 0.0,
        material: &paper(film)?.material,
        seed,
    };
    let seed = edit.mount.sheet_seed(seed) ^ crate::emulsion::PRINT_SEED_MASK;
    Shifts::new(
        &scene,
        Lies {
            origin: origin.map(|first| first as i32),
            moved: [0.0; 2],
            turn: 0.0,
            pitch,
            seed: [seed as u32, (seed >> 32) as u32],
            salts: [0; 2],
            free: 0.0,
            seen: false,
        },
    )
}

/// The part of the sheet around a frame. None without a mount.
pub fn mounting(edit: &Edit, frame: [u32; 2], seed: u64, region: Region) -> Option<Mounting> {
    if !edit.has_mount() {
        return None;
    }
    let (film, mount) = (&edit.film.print, &edit.mount);
    let paper = paper(film)?;
    let kind = kind(paper);
    let pitch = darkroom::pitch_mm(frame[0].max(frame[1]), film);
    let size = frame.map(|side| f64::from(side) * pitch);
    let wide = mount.border;

    let scene = Scene {
        edit,
        size,
        wide,
        material: &paper.material,
        seed,
    };
    let layers = layers::of(&scene);

    let age = edit.ages().then(|| {
        Age::new(
            [mount.aging, mount.aging_turn],
            seed,
            [size[0], size[1]],
            wide,
            pitch,
            [mount.age, mount.yellowing],
        )
    });

    let mut dice = Dice::new(seed, mount.handled, 1);
    // Up to a ninth of the border off the middle, and up to a quarter of a degree askew. Without a
    // border there is no room for that.
    let moved = [(); 2].map(|()| wide * dice.miss(0.02, 0.11));
    let turn = dice.miss(0.0008, 0.0042) * (wide / 6.0).min(1.0);
    let edge_salt = dice.bits() as u32;

    let folds = folds(&scene)?;
    let fold_salt = fold_dice(&scene).2;

    let yarn = yarn(paper, film);
    let (strain, wander) = match paper.make {
        Make::Cloth(cloth) => {
            let cloth = cloth.made(&film.making);
            (cloth.strain, cloth.wander)
        }
        _ => (0.0, 0.0),
    };
    let [_, thick, fray] = body(kind, yarn, film);
    let mut marks = marks(
        &mut Dice::new(seed, mount.handled, 9),
        size,
        wide,
        kind,
        fray,
        mount.handling,
    );
    let rips = rips(
        &mut Dice::new(seed, mount.torn, 10),
        size,
        mount,
        kind,
        fray,
    );
    clear(&mut marks, &rips, size, kind);
    let exposed = match film.border_style().filter(|_| mount.exposed) {
        None => 0,
        Some(BorderStyle::Carrier) => 1,
        Some(BorderStyle::Brushed) => 2,
    };
    let floats = |values: [f64; 2]| values.map(|value| value as f32);
    let mut dust = Dice::new(seed, mount.dusted, 20);
    let seed = mount.sheet_seed(seed) ^ crate::emulsion::PRINT_SEED_MASK;
    let params = Params {
        size: floats(size),
        origin: region.origin,
        moved: floats(moved),
        turn: turn as f32,
        pitch: pitch as f32,
        kind: kind as u32,
        wide: wide as f32,
        wear: mount.wear.clamp(0.0, 1.0) as f32,
        fray: fray as f32,
        thick: thick as f32,
        relief: film.paper_texture.max(0.0) as f32,
        folds,
        yarn: floats(yarn),
        strain: strain as f32,
        wander: wander as f32,
        seed: [seed as u32, (seed >> 32) as u32],
        salts: [edge_salt, fold_salt],
        exposed,
        limp: u32::from(kind.stretches()),
        marks,
        rips,
    };
    let shifts = Shifts::new(
        &scene,
        Lies {
            origin: params.origin,
            moved: params.moved,
            turn: params.turn,
            pitch,
            seed: params.seed,
            salts: params.salts,
            free: (wide / NARROW).min(1.0),
            seen: true,
        },
    );
    let lamp = lamp::Params::new(
        &mut dust,
        size,
        wide,
        &paper.material,
        lamp::Amounts {
            dust: mount.dust,
            handling: mount.handling,
            corners: mount.corners,
            light: mount.light,
        },
        core(kind),
        mount.margin(),
    );
    Some(Mounting {
        region,
        params,
        lamp,
        layers,
        shifts,
        age,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    fn printed(id: &str, mount: Mount) -> Edit {
        let paper = PAPERS.iter().position(|paper| paper.id == id).unwrap() as u32 + 1;
        Edit {
            film: Settings {
                print: Printing {
                    paper,
                    ..Printing::default()
                },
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
        assert_eq!(printed("cinema", border(0.0)).framed(frame), frame);
        // Ten pixels to a millimetre.
        assert_eq!(printed("cinema", border(10.0)).inset(frame), 170);
        // It grows out of nothing.
        assert!(printed("cinema", border(0.5)).inset(frame) < 20);
        let mut scan = printed("cinema", border(10.0));
        scan.film.print.paper = 0;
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
    fn marks_are_few_apart_and_outside_the_picture() {
        let size = [254.0, 169.0];
        let sheets = [
            (Kind::Plastic, 0.0),
            (Kind::Baryta, 0.0),
            (Kind::Rag, 0.0),
            (Kind::Cloth, 2.4),
            (Kind::Wool, 2.2),
        ];
        for (sheet, fray) in sheets {
            let mut counts = [0; USUAL_MARKS + 1];
            let mut kinds = [0; 2];
            for seed in 0..2000 {
                let of = |wide| marks(&mut Dice::new(seed, 0, 9), size, wide, sheet, fray, 1.0);
                let found = of(12.0);
                let found: Vec<_> = found.iter().filter(|mark| mark[0] >= 0.0).collect();
                counts[found.len()] += 1;
                for (i, mark) in found.iter().enumerate() {
                    let side = mark[0] as usize % 4;
                    kinds[mark[0] as usize / 4] += 1;
                    assert!((0.0..=size[1 - side % 2] as f32).contains(&mark[1]));
                    assert!(mark[2] > 0.0 && mark[2] <= 0.75 * 12.0);
                    for other in &found[..i] {
                        let apart = (mark[1] - other[1]).abs();
                        assert!(other[0] as usize % 4 != side || apart > 8.0);
                    }
                }
                // They stay where they are while the border grows.
                for (thin, wide) in of(5.0).iter().zip(of(20.0)) {
                    assert_eq!(thin[..2], wide[..2]);
                    assert!(thin[2] <= wide[2]);
                }
                assert!(of(0.0).iter().all(|mark| mark[0] < 0.0));
            }
            assert!(counts.iter().all(|&count| count > 100), "{counts:?}");
            assert!(kinds.iter().all(|&count| count > 4000), "{kinds:?}");
        }
    }

    #[test]
    fn handling_adds_marks_and_keeps_those_that_there_are() {
        for seed in 0..500 {
            let of = |handling: f64| {
                let dice = &mut Dice::new(seed, 0, 9);
                let marks = marks(dice, [254.0, 169.0], 12.0, Kind::Plastic, 0.0, handling);
                marks.into_iter().filter(|mark| mark[0] >= 0.0).collect()
            };
            let mut before: Vec<[f32; 4]> = of(0.0);
            assert!(before.is_empty());
            for step in 1..=60 {
                let now = of(f64::from(step) / 20.0);
                assert!(now.len() >= before.len());
                for (old, new) in before.iter().zip(&now) {
                    assert_eq!(old[..2], new[..2]);
                    // None appears at once: a step adds at most a part of one.
                    assert!(old[2] <= new[2] && new[2] - old[2] < 3.0, "{old:?} {new:?}");
                }
                before = now;
            }
            assert!(before.len() > 10, "{}", before.len());
        }
    }

    #[test]
    fn a_shorter_tear_stays_in_its_place() {
        for torn in 0..200 {
            let of = |tear_length| {
                let mount = Mount {
                    border: 12.0,
                    tears: 3,
                    tear_length,
                    ..Mount::default()
                };
                let dice = &mut Dice::new(5, torn, 10);
                rips(dice, [254.0, 169.0], &mount, Kind::Rag, 0.0)
            };
            assert!(of(0.0).iter().all(|rip| rip.side < 0.0));
            for (short, long) in of(0.3).iter().zip(of(1.0)).take(3) {
                assert_eq!((short.side, short.along), (long.side, long.along));
                assert!(short.depth < 0.4 * long.depth);
            }
        }
    }

    #[test]
    fn there_are_as_many_big_tears_as_chosen() {
        let size = [254.0, 169.0];
        let rolled = |tears, torn, border, sheet| {
            let mount = Mount {
                border,
                tears,
                torn,
                ..Mount::default()
            };
            rips(&mut Dice::new(5, torn, 10), size, &mount, sheet, 2.0)
        };
        let count = |rips: &[Rip]| rips.iter().filter(|rip| rip.side >= 0.0).count();
        for sheet in [Kind::Plastic, Kind::Rag, Kind::Cloth, Kind::Wool] {
            for torn in 0..300 {
                for tears in [0, 1, 4, 99] {
                    let rips = rolled(tears, torn, 12.0, sheet);
                    assert_eq!(count(&rips), tears.min(4) as usize);
                    for rip in &rips[..count(&rips)] {
                        assert!(rip.depth > 8.0 && rip.depth < 0.43 * (169.0 + 24.0));
                        assert!(rip.half > 0.02 && rip.half < 2.0, "{rip:?}");
                    }
                }
                assert_eq!(count(&rolled(3, torn, 0.0, sheet)), 0);
                assert_ne!(
                    rolled(3, torn, 12.0, sheet),
                    rolled(3, torn + 1, 12.0, sheet)
                );
                // They stay in their places while the border grows.
                let places =
                    |border| rolled(4, torn, border, sheet).map(|rip| (rip.side, rip.along));
                assert_eq!(places(4.0), places(20.0));
            }
        }
    }

    #[test]
    fn tears_never_meet() {
        // The lines as wear.wgsl draws them, without how they stray.
        let line = |[width, height]: [f64; 2], wide: f64, at: [f32; 5]| {
            let [side, along, depth, lean, bend] = at.map(f64::from);
            (0..=60).map(move |step| {
                let c = depth * f64::from(step) / 60.0;
                let beside = along + lean * c + bend * c * c / depth;
                match side as u32 {
                    0 => [c - wide, beside],
                    1 => [beside, c - wide],
                    2 => [width + wide - c, beside],
                    _ => [beside, height + wide - c],
                }
            })
        };
        for size in [
            [254.0, 169.0],
            [100.0, 66.0],
            [1000.0, 700.0],
            [120.0, 254.0],
        ] {
            for sheet in [Kind::Plastic, Kind::Rag, Kind::Cloth, Kind::Wool] {
                for torn in 0..150 {
                    for border in [2.0, 7.3, 12.0, 20.0] {
                        let mount = Mount {
                            border,
                            tears: 4,
                            torn,
                            ..Mount::default()
                        };
                        let rips = rips(&mut Dice::new(5, torn, 10), size, &mount, sheet, 2.0);
                        let mut marks = marks(
                            &mut Dice::new(torn.into(), 0, 9),
                            size,
                            border,
                            sheet,
                            2.0,
                            1.0,
                        );
                        clear(&mut marks, &rips, size, sheet);
                        let big = rips.map(|rip| {
                            let at = [rip.side, rip.along, rip.depth, rip.lean, rip.bend];
                            line(size, border, at).collect::<Vec<_>>()
                        });
                        let small = marks
                            .iter()
                            .filter(|mark| mark[0] >= 0.0 && mark[0] as u32 / 4 == TEAR)
                            .map(|mark| {
                                let at = [mark[0] % 4.0, mark[1], mark[2], mark[3], 0.0];
                                line(size, border, at).collect::<Vec<_>>()
                            });
                        let apart = |one: &[[f64; 2]], other: &[[f64; 2]]| {
                            one.iter()
                                .flat_map(|a| {
                                    other.iter().map(|b| (a[0] - b[0]).hypot(a[1] - b[1]))
                                })
                                .fold(f64::MAX, f64::min)
                        };
                        for (i, one) in big.iter().enumerate() {
                            for other in &big[..i] {
                                let gap = apart(one, other);
                                assert!(
                                    gap > 2.0 * strays(sheet),
                                    "{gap} {size:?} {sheet:?} {torn}"
                                );
                            }
                        }
                        for one in small {
                            for other in &big {
                                let gap = apart(&one, other);
                                assert!(gap > strays(sheet), "{gap} {size:?} {sheet:?} {torn}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_first_tear_is_where_the_print_has_it() {
        let frame = [1000; 2];
        for torn in 0..50 {
            let mount = Mount {
                border: 12.0,
                tears: 3,
                torn,
                ..Mount::default()
            };
            let mut edit = printed("linen", mount);
            edit.film.print.paper_size = 254.0;
            let region = edit.region([0, 0], frame, frame, false).unwrap();
            let first = mounting(&edit, frame, 457, region).unwrap().params.rips[0];
            let (side, along) = edit.first_tear(254.0, 457).unwrap();
            assert_eq!(side, first.side as usize);
            assert!((along - f64::from(first.along)).abs() < 0.01);
        }
    }

    #[test]
    fn the_corner_that_explains_a_border_has_both_marks() {
        use crate::film::{CORNER_PITCH, CORNER_SEED, MOUNT_SIZE};
        // Twenty millimetres of the picture at the least.
        assert!(424.0 * CORNER_PITCH - WIDEST - AROUND > 20.0);
        for sheet in [Kind::Plastic, Kind::Cloth, Kind::Wool] {
            let marks = marks(
                &mut Dice::new(CORNER_SEED, 0, 9),
                [MOUNT_SIZE; 2],
                12.0,
                sheet,
                1.5,
                1.0,
            );
            for kind in [TEAR, RUB] {
                let shown = |mark: &&[f32; 4]| {
                    mark[0] >= 0.0
                        && mark[0] as u32 / 4 == kind
                        && mark[0] as u32 % 4 >= 2
                        && f64::from(mark[1]) > MOUNT_SIZE - 20.0
                };
                assert_eq!(marks.iter().filter(shown).count(), 1, "{sheet:?} {kind}");
            }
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
            printed("cinema", mount).region([0, 0], frame, frame, true)
        };
        assert_eq!(region(0.5), region(20.0));
        assert_eq!(region(0.0), None);
    }
}
