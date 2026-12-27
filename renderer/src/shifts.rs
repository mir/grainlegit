//! What moves a print out of its place: wrinkles, folds, and whatever else bends or stretches it.
//!
//! The passes of `shift.wgsl` ask every part of [SHIFTS] how high the sheet stands at a place
//! and how far it slid there. Seen a little from the side, what is higher looks further away from the
//! eye. The result is a plate with the way from each pixel to the place of the flat print that shows
//! there, and with the slope of what is soft, which the weave of cloth shades. All later steps look
//! places up through it with `shifted.wgsl`: the weave, the edge and the wear of the sheet, its years,
//! and the picture. So they move together, and none of them knows why.
//!
//! [Printer](crate::printer::Printer) keeps the plate until one of these numbers changes. A print that
//! nothing moves has no plate, and its picture is never resampled.
//!
//! To add something that moves the print:
//!
//! 1. Write `shaders/NAME.wgsl` with `struct Name` for its numbers, and
//!    `fn move_NAME(at: Place, own: Name) -> Moved`; `moved.wgsl` has both structs. It has to be smooth,
//!    as a jump would tear the picture. If it also shades the sheet, take height and slope from one
//!    function, so that light and lines agree. Cloth shades what is in `shade`. For paper, include the
//!    file in the shader that needs the slope, as `wear.wgsl` does with `folds.wgsl`.
//! 2. Add a Rust struct with the same order, and put it into [SHIFTS] with the most that it does.
//!
//! What moves all of the finished image, such as flawed glass over the table too, needs a pass after
//! the print instead.

use crate::darkroom;
use crate::edit::Edit;
use crate::mill::Make;
use crate::mount;
use crate::parts::{self, Chosen, Made, Numbers, Part, Scene, part};
use bytemuck::{Pod, Zeroable};

/// The print that the eye is placed for, in millimetres. It comes closer to a smaller one.
const USUAL_SIZE: f64 = 254.0;
/// How far the eye is from the middle of the print, to the right, down and up. Chosen by eye: from
/// straight above, no line would bend.
const EYE: [f64; 3] = [210.0, 250.0, 700.0];
/// Millimetres from a side over which a print without a border comes to rest, since there is nothing
/// to show beside it. More than one and a half times what moves it.
const HEM: f64 = 15.0;
/// Millimetres that wrinkles never rise or sink further than; see wrinkles.wgsl.
const HIGHEST: f64 = 2.5;
/// The most that the waves of wrinkles.wgsl add up to.
const WAVES: f64 = 3.76;
/// Millimetres between the places where what is soft is worked out.
const GAP: f64 = 0.4;

pub struct Shift {
    part: Part,
    /// The most that it lifts or slides the sheet, in millimetres.
    most: fn(&Edit) -> [f64; 2],
    /// Whether it reads `at.p`. The sheet lies askew by another amount for each border, so while a
    /// border grows, what does not need that can stay.
    askew: bool,
    /// Whether it changes so slowly that it is enough to know it every [GAP] millimetres. That is many
    /// times as fast, but too coarse for anything narrower than a few of them.
    soft: bool,
}

/// Everything that moves a print.
pub static SHIFTS: &[Shift] = &[
    Shift {
        part: part!("wrinkles", "wrinkles.wgsl", |scene| Wrinkles::of(
            scene.edit
        )
        .map(|own| Numbers::of(&own))),
        most: |edit| {
            let high = Wrinkles::of(edit).map_or(0.0, |own| WAVES * f64::from(own.amount));
            [high.min(HIGHEST), 0.0]
        },
        askew: false,
        soft: true,
    },
    Shift {
        part: part!("folds", "folds.wgsl", |scene| {
            let own = mount::folds(scene)?;
            own.any().then(|| Numbers::of(&own))
        }),
        most: |edit| [mount::fold_height(edit), 0.0],
        askew: true,
        soft: false,
    },
    #[cfg(test)]
    Shift {
        part: part!("push", "test-push.wgsl", tests::push),
        most: |edit| [0.0, edit.mount.push.abs()],
        askew: false,
        soft: true,
    },
];

/// The order is shared with wrinkles.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Wrinkles {
    amount: f32,
    /// Whether they are the broad ones of wool.
    wool: u32,
    highest: f32,
    unused: f32,
}

impl Wrinkles {
    fn of(edit: &Edit) -> Option<Self> {
        let film = &edit.film.print;
        let Make::Cloth(cloth) = mount::paper(film)?.make else {
            return None;
        };
        let amount = cloth.made(&film.making).wrinkles;
        (amount > 0.0).then_some(Self {
            amount: amount as f32,
            wool: u32::from(cloth.nap.is_some()),
            highest: HIGHEST as f32,
            unused: 0.0,
        })
    }
}

/// The order is shared with shift.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Params {
    size: [f32; 2],
    origin: [i32; 2],
    moved: [f32; 2],
    eye: [f32; 2],
    seed: [u32; 2],
    salts: [u32; 2],
    first: [i32; 2],
    gap: i32,
    turn: f32,
    pitch: f32,
    high: f32,
    hem: f32,
    /// How freely the sides move, from not at all (0) to like the rest (1).
    free: f32,
    /// 1, or 0 for a print that only gets the light.
    seen: f32,
    unused: f32,
}

/// How a sheet lies, for [Shifts::new].
pub struct Lies {
    pub origin: [i32; 2],
    pub moved: [f32; 2],
    pub turn: f32,
    pub pitch: f64,
    pub seed: [u32; 2],
    pub salts: [u32; 2],
    pub free: f64,
    /// Whether it moves the print, or only shades its cloth, as for a chart.
    pub seen: bool,
}

/// All that moves one print.
#[derive(Clone, Debug, PartialEq)]
pub struct Shifts {
    params: Params,
    parts: Chosen,
}

impl Shifts {
    /// None if nothing does.
    pub fn new(scene: &Scene, lies: Lies) -> Option<Self> {
        let parts = Chosen::new(SHIFTS.iter().map(|shift| &shift.part), scene);
        if parts.is_empty() {
            return None;
        }
        let askew = parts.made().iter().any(|(place, _)| SHIFTS[*place].askew);
        let (moved, turn) = if askew {
            (lies.moved, lies.turn)
        } else {
            ([0.0; 2], 0.0)
        };
        let gap = ((GAP / lies.pitch) as i32).clamp(1, 64);
        let scale = scale(scene.size);
        let eye = [0, 1].map(|i| (0.5 * scene.size[i] + scale * EYE[i]) as f32);
        Some(Self {
            params: Params {
                size: scene.size.map(|side| side as f32),
                origin: lies.origin,
                moved,
                eye,
                seed: lies.seed,
                salts: lies.salts,
                first: lies.origin.map(|first| first.div_euclid(gap)),
                gap,
                turn,
                pitch: lies.pitch as f32,
                high: (scale * EYE[2]) as f32,
                hem: (scale * HEM) as f32,
                free: lies.free as f32,
                seen: f32::from(u8::from(lies.seen)),
                unused: 0.0,
            },
            parts,
        })
    }

    /// Nodes of the grid for what is soft under a part of the print, or none if nothing is.
    pub fn nodes(&self, extent: wgpu::Extent3d) -> Option<wgpu::Extent3d> {
        let made = self.made();
        if !made.iter().any(|(place, _)| SHIFTS[*place].soft) {
            return None;
        }
        let along = |axis: usize, side: u32| {
            let last = self.params.origin[axis] + side as i32 - 1;
            // And the next one, to read between them.
            (last.div_euclid(self.params.gap) - self.params.first[axis] + 2) as u32
        };
        Some(wgpu::Extent3d {
            width: along(0, extent.width),
            height: along(1, extent.height),
            depth_or_array_layers: 1,
        })
    }

    pub fn params(&self) -> &impl Pod {
        &self.params
    }

    pub fn made(&self) -> Made {
        self.parts.made()
    }

    pub fn numbers(&self) -> impl Iterator<Item = (u32, &[u8])> {
        self.parts.numbers()
    }
}

/// Bytes of the numbers that every shader of shifts reads.
pub const PARAMS: usize = size_of::<Params>();

fn scale(size: [f64; 2]) -> f64 {
    size[0].max(size[1]) / USUAL_SIZE
}

/// What moves prints on cloth, folded paper, and folded cloth, to compile ahead.
pub fn usual() -> [Made; 3] {
    let [wrinkles, folds] = [(0, size_of::<Wrinkles>()), (1, size_of::<mount::Folds>())];
    [vec![wrinkles], vec![folds], vec![wrinkles, folds]]
}

/// Pixels to the side that some place of the print may come from.
pub fn reach(edit: &Edit, frame: [u32; 2]) -> u32 {
    let pitch = darkroom::pitch_mm(frame[0].max(frame[1]), &edit.film.print);
    let most = SHIFTS.iter().map(|shift| (shift.most)(edit));
    let [high, slide] = most.fold([0.0; 2], |sum, own| [sum[0] + own[0], sum[1] + own[1]]);
    if high + slide == 0.0 {
        return 0;
    }
    // From the far corner, half a print further away.
    let slant = (EYE[0].max(EYE[1]) + 0.5 * USUAL_SIZE) / EYE[2];
    // And what the filter reads around it.
    ((high * slant + slide) / pitch).ceil() as u32 + 2
}

/// The files of these parts, and code that adds up what they do.
pub fn shaders(made: &Made) -> Vec<(&'static str, &'static str)> {
    let part = |place: usize| &SHIFTS[place].part;
    let mut files: Vec<_> = made.iter().map(|(place, _)| part(*place).shader).collect();
    let sum = |soft: bool| {
        let own = made.iter().filter(|(place, _)| SHIFTS[*place].soft == soft);
        let calls: String = own
            .map(|(place, _)| {
                let name = part(*place).name;
                format!("    sum = both(sum, move_{name}(at, {name}));\n")
            })
            .collect();
        let name = if soft { "soft" } else { "fine" };
        format!(
            "fn {name}_moved(at: Place) -> Moved {{\n    var sum = Moved(0.0, vec2(0.0), vec2(0.0), vec2(0.0));\n{calls}    return sum;\n}}\n"
        )
    };
    let text = parts::bound(made, part) + &sum(true) + &sum(false);
    // Each set of parts is compiled once.
    files.push(("shifts", text.leak()));
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As small as a shift can be: all of the print a little to the right.
    pub fn push(scene: &Scene) -> Option<Numbers> {
        let far = scene.edit.mount.push;
        (far != 0.0).then(|| Numbers::of(&[far as f32, 0.0, 0.0, 0.0]))
    }

    #[test]
    fn a_shader_has_only_what_moves_its_print() {
        let [cloth, paper, both] = usual();
        let files = |made: &Made| {
            shaders(made)
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
        };
        assert_eq!(files(&cloth), ["wrinkles.wgsl", "shifts"]);
        assert_eq!(files(&paper), ["folds.wgsl", "shifts"]);
        assert_eq!(files(&both), ["wrinkles.wgsl", "folds.wgsl", "shifts"]);
    }

    #[test]
    fn a_flat_print_needs_nothing_beside_it() {
        assert_eq!(reach(&Edit::default(), [4000, 3000]), 0);
    }
}
