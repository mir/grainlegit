//! What years behind glass, in an album, or in the sun do to a print.
//!
//! A [History] says when things happen to each place of a sheet, not what it looks like at some age.
//! It is worked out once for a photo. `age.wgsl` then compares it with the age, so the sliders for
//! age and yellowing only move a threshold, and damage grows in size and number instead of fading in.
//!
//! **Stuck to glass.** In damp air gelatin softens and sticks where the print is closest to the glass.
//! Each contact spreads from there, and slows down as the sheet has to bend further: its radius goes
//! with the root of time. What touched long enough holds on to the glass better than to its base, so the
//! middle of a contact tears off, the top layer first.
//!
//! **Old album.** Four things happen, each because of the one before:
//!
//! 1. Air seeps between the pages, and the paper uses up what is harmful in it. With a gap `h`, the
//!    steady state is `D ∇·(h ∇c) = k c`, so `c` falls as exp(-x / λ) with λ = √(D h / k): about 3 mm
//!    for a gap of 0.1 mm (after Di Pietro and Ligterink, Journal of the American Institute for
//!    Conservation 41, 2002, who had silver on glass plates). A stiff sheet bends in long waves, which
//!    makes the gap and so the depth uneven. Yellow follows the dose, 1 - exp(-c t).
//! 2. Damp comes in from one side. It is drawn in as √t until as much dries off as comes after it,
//!    which is the same equation. Each soaking leaves a tide line where it stopped.
//! 3. Gelatin swells and shrinks again, but its base does not. A crack runs where the energy that it
//!    sets free is more than the layer resists. At an edge only the stress along it is left, so cracks
//!    run in at right angles to it. Each relieves its neighbours, so fewer of them get far. Between two
//!    of them, the stress along them is left, so later cracks cross at right angles.
//! 4. A piece with cracks all around it comes off when the damp has weakened its glue.
//!
//! **Sun and damp**, for cloth. Something covered most of it, and one side stayed free:
//!
//! 1. Harm from light goes with its dose, so with the time in the sun. Ink fades as exp(-k t), magenta
//!    first. The cover was moved now and then, and each of its places left an edge, soft because light
//!    creeps under it. Cotton and linen are bleached, which is how linen was made white. Wool is bleached
//!    a little at first, and then turns yellow for as long as the sun shines (Lennox and King, Textile
//!    Research Journal 38, 1968).
//! 2. Water is drawn in along the threads, as √t until as much dries off. In cotton and linen, a brown
//!    line forms where it stopped, even with pure water (Bone, 1934; see Hutchins, Journal of the
//!    American Institute for Conservation 22, 1983). Wool is greasy outside, so it gets less far, and has
//!    no such line. What was wet shrinks, and the cloth beside it puckers.
//! 3. Light also weakens fibres, more so damp ones. A thread breaks at its weakest place, and those beside
//!    it have to carry its load. So the side frays, further in with time.
//!
//! The forms of these laws are physics. The rates and sizes were chosen by eye, as was the idea that a
//! larger sheet lies less flat, so that everything grows with the print. All lengths here are for a
//! print whose longer side has [LONG] millimetres.

use crate::mount::Dice;
use bytemuck::{Pod, Zeroable};
use std::f64::consts::TAU;

/// How a print was kept. [crate::Mount::aging] is the place in this list.
pub const AGING: [&str; 4] = ["None", "Stuck to glass", "Old album", "Sun and damp"];
/// The places of these. As in age.wgsl.
pub(crate) const GLASS: u32 = 1;
pub(crate) const ALBUM: u32 = 2;
pub(crate) const SUN: u32 = 3;

/// Longer side of the sheet of a history.
pub const LONG: f64 = 254.0;
/// Between the nodes of the maps of contact, air and damp.
const STEP: f64 = 2.0;
/// Between those of the pieces that come off.
const PIECE_STEP: f64 = 0.5;
/// Side of the cells that list the cracks close to them, and how close that is. As in age.wgsl.
const CELL: f64 = 2.0;
const NEAR: f64 = 1.5;
/// Later than any age.
const NEVER: f64 = 9.0;

/// Depth of the air at an even gap and full yellowing, and of the damp.
const AIR: f64 = 12.0;
const DAMP: f64 = 36.0;

/// What a history depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub aging: u32,
    pub seed: u64,
    /// Each number gives another history.
    pub turn: u32,
    /// Of the sheet, in whole units of [LONG].
    pub size: [u32; 2],
}

/// How an album was soaked: when, how far at the most, and how dark a line it left.
#[derive(Clone, Copy, Debug)]
struct Soak {
    begins: f64,
    reach: f64,
    line: f64,
}

/// How long a soaking takes to get as far as it does.
const SOAKING: f64 = 0.1;

impl Soak {
    /// How far it got at an age, in depths of the damp.
    fn front(self, age: f64) -> f64 {
        self.reach * ((age - self.begins) / SOAKING).clamp(0.0, 1.0).sqrt()
    }
}

fn soaks(key: &Key) -> [Soak; 3] {
    let mut dice = Dice::new(key.seed, key.turn, 31);
    let first = dice.between(0.08, 0.16);
    let farthest = (dice.unit() * 3.0) as usize;
    std::array::from_fn(|i| Soak {
        begins: first + [0.0, 0.17, 0.36][i] + dice.between(-0.02, 0.02),
        reach: if i == farthest {
            dice.between(1.05, 1.35)
        } else {
            dice.between(0.55, 0.95)
        },
        line: dice.between(0.6, 1.0),
    })
}

/// The places that the cover of cloth had one after the other: how far in, as a share of the usual, and
/// from when to when.
fn covers(key: &Key) -> [[f64; 3]; 3] {
    let mut dice = Dice::new(key.seed, key.turn, 35);
    // It lay furthest in for the longest time.
    let mut places = [1.0, dice.between(0.62, 0.8), dice.between(0.3, 0.5)];
    let first = dice.between(0.3, 0.42);
    let ends = [first, first + dice.between(0.2, 0.32), 1.0];
    // Never the closest one first, or a young print would show nothing in the picture.
    if dice.unit() < 0.5 {
        places.swap(0, 1);
    }
    let begins = [0.0, ends[0], ends[1]];
    std::array::from_fn(|i| [places[i], begins[i], ends[i]])
}

/// The side of cloth that was in the sun: left, top, right or bottom.
fn exposed(key: &Key) -> usize {
    (Dice::new(key.seed, key.turn, 36).unit() * 4.0) as usize
}

// The order is shared with years.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Params {
    /// Millimetres of the history per millimetre of the sheet, along each side.
    scale: [f32; 2],
    /// Those in a pixel.
    pixel: f32,
    age: f32,
    /// How far each soaking got, and how dark its line is by now.
    fronts: [f32; 4],
    lines: [f32; 4],
    /// Depth of the yellowing, in depths of the air.
    reach: f32,
    aging: u32,
    salt: u32,
    /// Cells in a row, or none without cracks. For cloth, the side that was in the sun.
    row: u32,
    /// How far in the sun got with each place of the cover, and usually, in millimetres of the history.
    /// Then how long it did so far.
    bands: [f32; 4],
    suns: [f32; 4],
}

/// The age of a print, for the shaders.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Age {
    pub key: Key,
    pub params: Params,
}

impl Age {
    /// `picture` is the size of the picture in millimetres, `wide` that of its border, and `pitch`
    /// that of a pixel. The border stretches the history a little instead of changing it, so damage
    /// stays in its place while a border grows.
    pub fn new(
        [aging, turn]: [u32; 2],
        seed: u64,
        picture: [f64; 2],
        wide: f64,
        pitch: f64,
        [age, yellowing]: [f64; 2],
    ) -> Self {
        let whole = LONG / picture[0].max(picture[1]);
        let key = Key {
            aging,
            seed,
            turn,
            size: picture.map(|side| (side * whole).round().max(8.0) as u32),
        };
        let scale = [0, 1].map(|axis| f64::from(key.size[axis]) / (picture[axis] + 2.0 * wide));
        let [age, yellowing] = [age, yellowing].map(|share| share.clamp(0.0, 1.0));
        let soaks = soaks(&key);
        let each = |of: fn(Soak, f64) -> f64| {
            let [a, b, c] = soaks.map(|soak| of(soak, age) as f32);
            [a, b, c, 0.0]
        };
        let salt = Dice::new(key.seed, key.turn, 32).bits() as u32;
        let covers = covers(&key);
        // From the very edge to all of the sheet.
        let band = 6.0 + 65.0 * yellowing + 290.0 * yellowing.powi(3);
        let share = |of: &dyn Fn([f64; 3]) -> f64, last: f64| {
            let [a, b, c] = covers.map(|cover| of(cover) as f32);
            [a, b, c, last as f32]
        };
        let params = Params {
            bands: share(&|[place, ..]| place * band, band),
            suns: share(&|[_, from, to]| (age.min(to) - from).max(0.0), 0.0),
            scale: scale.map(|value| value as f32),
            pixel: (pitch * (scale[0] * scale[1]).sqrt()) as f32,
            age: age as f32,
            fronts: each(Soak::front),
            // What gathered there browns with time.
            lines: each(|soak, age| {
                soak.line * (1.0 - (-3.0 * (age - soak.begins).max(0.0)).exp())
            }),
            reach: (0.07 + 1.15 * yellowing + 1.4 * yellowing.powi(3)) as f32,
            aging: key.aging,
            salt,
            row: match key.aging {
                ALBUM => cells(key.size[0]),
                SUN => exposed(&key) as u32,
                _ => 0,
            },
        };
        Self { key, params }
    }
}

fn cells(side: u32) -> u32 {
    (f64::from(side) / CELL).ceil() as u32
}

/// A map with a value for each node. The first and last nodes lie on the sides of the sheet.
struct Grid {
    size: [usize; 2],
}

impl Grid {
    fn new(sheet: [f64; 2]) -> Self {
        Self {
            size: sheet.map(|side| (side / STEP).round() as usize + 1),
        }
    }

    fn map(&self, mut value: impl FnMut([f64; 2]) -> f64) -> Vec<f64> {
        let [width, height] = self.size;
        (0..width * height)
            .map(|i| value([(i % width) as f64 * STEP, (i / width) as f64 * STEP]))
            .collect()
    }

    /// Between the nodes.
    fn at(&self, map: &[f64], [x, y]: [f64; 2]) -> f64 {
        let [width, height] = self.size;
        let split = |value: f64, count: usize| {
            let at = (value / STEP).clamp(0.0, count as f64 - 1.001);
            (at as usize, at.fract())
        };
        let ((i, s), (j, t)) = (split(x, width), split(y, height));
        let node = |di: usize, dj: usize| map[(j + dj) * width + i + di];
        (node(0, 0) * (1.0 - s) + node(1, 0) * s) * (1.0 - t)
            + (node(0, 1) * (1.0 - s) + node(1, 1) * s) * t
    }

    /// How far something seeps in from the sides: solves ∇·(open ∇c) = c / depth², and gives -ln c,
    /// which is the way in from an even side, in depths. `enters` has c at a node on a side, or None
    /// where nothing gets through.
    fn seep(
        &self,
        open: &[f64],
        depth: f64,
        enters: impl Fn(usize, usize) -> Option<f64>,
    ) -> Vec<f64> {
        let [width, height] = self.size;
        let uses = (STEP / depth).powi(2);
        let fixed: Vec<_> = (0..width * height)
            .map(|i| {
                let (x, y) = (i % width, i / width);
                let side = x == 0 || y == 0 || x + 1 == width || y + 1 == height;
                side.then(|| enters(x, y)).flatten()
            })
            .collect();
        let mut c: Vec<_> = fixed.iter().map(|value| value.unwrap_or(0.0)).collect();
        // Over-relaxed sweeps. Both numbers suit a depth of up to about 20 nodes.
        const SWEEPS: usize = 130;
        const RELAXED: f64 = 1.9;
        for _ in 0..SWEEPS {
            for y in 0..height {
                for x in 0..width {
                    let i = y * width + x;
                    if fixed[i].is_some() {
                        continue;
                    }
                    let [mut flow, mut all] = [0.0, uses];
                    let mut from = |there: usize| {
                        let gate = 2.0 * open[i] * open[there] / (open[i] + open[there]);
                        flow += gate * c[there];
                        all += gate;
                    };
                    if x > 0 {
                        from(i - 1);
                    }
                    if x + 1 < width {
                        from(i + 1);
                    }
                    if y > 0 {
                        from(i - width);
                    }
                    if y + 1 < height {
                        from(i + width);
                    }
                    c[i] += RELAXED * (flow / all - c[i]);
                }
            }
        }
        c.iter().map(|&c| -c.max(1e-5).ln()).collect()
    }
}

/// A smooth random field with an RMS of one, made of waves about this long.
struct Waves([[f64; 4]; 7]);

impl Waves {
    fn new(dice: &mut Dice, long: f64) -> Self {
        Self(std::array::from_fn(|_| {
            let (sin, cos) = dice.between(0.0, TAU).sin_cos();
            let number = TAU / (long * dice.between(0.6, 1.7));
            [
                cos * number,
                sin * number,
                dice.between(0.0, TAU),
                (2.0_f64 / 7.0).sqrt(),
            ]
        }))
    }

    fn at(&self, [x, y]: [f64; 2]) -> f64 {
        let waves = self.0.iter();
        waves
            .map(|[a, b, phase, high]| high * (a * x + b * y + phase).sin())
            .sum()
    }
}

/// A part of a crack, and when it got to its two ends.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Crack {
    from: [f32; 2],
    to: [f32; 2],
    births: [f32; 2],
    unused: [f32; 2],
}

/// When what happens where, on one sheet.
pub struct History {
    /// Nodes of `fields`, with two numbers for each. Behind glass, these are when a place touches it,
    /// and for how long it can before it tears. In an album, how far in it is for air and for damp. In the
    /// sun, how far in it is in units of 50 mm, and for damp.
    pub size: [u32; 2],
    pub fields: Vec<[f32; 2]>,
    /// When each piece comes off.
    pub pieces_size: [u32; 2],
    pub pieces: Vec<f32>,
    pub cracks: Vec<Crack>,
    /// Where the cracks of each cell begin in the rest of the list, and one more for its end.
    pub cells: Vec<u32>,
}

impl History {
    pub fn new(key: &Key) -> Self {
        let sheet = key.size.map(f64::from);
        let grid = Grid::new(sheet);
        match key.aging {
            ALBUM => Self::album(key, sheet, &grid),
            SUN => Self::sun(key, sheet, &grid),
            _ => Self::glass(key, sheet, &grid),
        }
    }

    fn fields(grid: &Grid, [first, second]: [&[f64]; 2]) -> ([u32; 2], Vec<[f32; 2]>) {
        let both = first.iter().zip(second);
        let fields = both.map(|(&a, &b)| [a.min(NEVER) as f32, b.min(NEVER) as f32]);
        (grid.size.map(|side| side as u32), fields.collect())
    }

    fn glass(key: &Key, sheet: [f64; 2], grid: &Grid) -> Self {
        /// How long a contact takes to its usual size.
        const SPREADS: f64 = 0.55;
        /// Contacts round off where they meet, as drops do.
        const NECK: f64 = 0.014;
        struct Contact {
            at: [f64; 2],
            begins: f64,
            radius: f64,
            holds: f64,
            /// It is longer along one axis.
            axis: [f64; 2],
            long: f64,
        }
        let mut dice = Dice::new(key.seed, key.turn, 33);
        // Where the gap is wide, a contact spreads less.
        let gap = [Waves::new(&mut dice, 42.0), Waves::new(&mut dice, 15.0)];
        const LARGE: usize = 5;
        let count = 16 + (18.0 * sheet[1].min(sheet[0]) / 170.0) as usize;
        let contacts: Vec<_> = (0..count)
            .map(|i| {
                let at = sheet.map(|side| side * dice.between(0.02, 0.98));
                let (sin, cos) = dice.between(0.0, TAU).sin_cos();
                let large = i < LARGE;
                Contact {
                    at,
                    // One touches early, so that no age shows nothing.
                    begins: if i == 0 {
                        dice.between(0.02, 0.1)
                    } else if large {
                        dice.between(0.03, 0.45)
                    } else {
                        dice.between(0.03, 0.92)
                    },
                    radius: if large {
                        dice.between(20.0, 36.0)
                    } else {
                        3.0 + 10.0 * dice.unit().powf(1.6)
                    },
                    holds: if i == 0 || dice.unit() < 0.55 {
                        // A large one bends the sheet more, which pulls at it later.
                        dice.between(0.14, 0.45) + if large && i > 0 { 0.15 } else { 0.0 }
                    } else {
                        2.0
                    },
                    axis: [cos, sin],
                    long: dice.between(1.0, 1.5),
                }
            })
            .collect();
        let mut touches = Vec::new();
        let holds = grid.map(|p| {
            let stretch = (0.26 * gap[0].at(p) + 0.17 * gap[1].at(p)).exp();
            let times = contacts.iter().map(|contact| {
                let [dx, dy] = [p[0] - contact.at[0], p[1] - contact.at[1]];
                let [cos, sin] = contact.axis;
                let along = (cos * dx + sin * dy) / contact.long;
                let far = along.hypot(cos * dy - sin * dx) * stretch / contact.radius;
                contact.begins + SPREADS * far * far
            });
            let times: Vec<_> = times.collect();
            let first = times.iter().copied().fold(f64::MAX, f64::min);
            let [mut sum, mut holds] = [0.0; 2];
            for (time, contact) in times.iter().zip(&contacts) {
                let weight = ((first - time) / NECK).exp();
                sum += weight;
                holds += weight * contact.holds;
            }
            touches.push(first - NECK * sum.ln());
            holds / sum
        });
        Self::whole(grid, [&touches, &holds])
    }

    /// Without cracks.
    fn whole(grid: &Grid, fields: [&[f64]; 2]) -> Self {
        let (size, fields) = Self::fields(grid, fields);
        Self {
            size,
            fields,
            pieces_size: [1; 2],
            pieces: vec![NEVER as f32],
            cracks: vec![Crack::zeroed()],
            cells: vec![0],
        }
    }

    fn sun(key: &Key, sheet: [f64; 2], grid: &Grid) -> Self {
        /// Where the edges of a cover meet, its corner is a little round.
        const ROUND: f64 = 5.0;
        let mut dice = Dice::new(key.seed, key.turn, 37);
        let side = exposed(key);
        let beside = (side + if dice.unit() < 0.5 { 1 } else { 3 }) % 4;
        // The cover lies askew, and the cloth under it is not flat.
        let tilt = dice.between(-0.07, 0.07);
        let steep = dice.between(1.6, 4.5);
        let waves = [70.0, 24.0].map(|long| Waves::new(&mut dice, long));
        let far = grid.map(|p| {
            let off = p[1 - side % 2] - 0.5 * sheet[1 - side % 2];
            let wave = 1.1 * waves[0].at(p) + 0.4 * waves[1].at(p);
            let from = from_side(sheet, side, p);
            // At the side itself there is always sun.
            let near = (from / 12.0).min(1.0);
            let first = from + (tilt * off + wave) * near;
            let second = steep * from_side(sheet, beside, p) + 14.0;
            let sum = (-first / ROUND).exp() + (-second / ROUND).exp();
            (-ROUND * sum.max(1e-300).ln()).max(0.0) / 50.0
        });
        let yarn = [55.0, 18.0].map(|long| Waves::new(&mut dice, long));
        let open = grid.map(|p| (0.35 * yarn[0].at(p) + 0.2 * yarn[1].at(p)).exp());
        let entry = [60.0, 20.0].map(|long| Waves::new(&mut dice, long));
        let [width, height] = grid.size;
        let damp = grid.seep(&open, DAMP, |x, y| {
            let on = [x == 0, y == 0, x + 1 == width, y + 1 == height][side];
            on.then(|| {
                let p = [x as f64 * STEP, y as f64 * STEP];
                let dry = 0.3 + 0.3 * entry[0].at(p) + 0.12 * entry[1].at(p);
                (-dry.clamp(0.0, 1.3)).exp()
            })
        });
        Self::whole(grid, [&far, &damp])
    }

    fn album(key: &Key, sheet: [f64; 2], grid: &Grid) -> Self {
        let mut dice = Dice::new(key.seed, key.turn, 34);
        let [long, short] = [150.0, 60.0].map(|long| Waves::new(&mut dice, long));
        // The pages are held together at the spine, and the damp comes from another side.
        let spine = 2 * (dice.unit() * 2.0) as usize;
        let wet = (spine + 1 + (dice.unit() * 3.0) as usize) % 4;
        let gap = grid.map(|p| {
            let tight = 0.9 * (-from_side(sheet, spine, p) / 25.0).exp();
            (0.55 * long.at(p) + 0.3 * short.at(p) - tight).exp()
        });
        let [width, height] = grid.size;
        let on = |side: usize, x: usize, y: usize| {
            [x == 0, y == 0, x + 1 == width, y + 1 == height][side]
        };
        let air = grid.seep(&gap, AIR, |x, y| {
            Some(if on(spine, x, y) { 0.45 } else { 1.0 })
        });
        // Water is held where the pages are close, and gets in at some places more than at others.
        let close: Vec<_> = gap.iter().map(|gap| gap.powf(-0.6)).collect();
        let entry = [70.0, 22.0].map(|long| Waves::new(&mut dice, long));
        let damp = grid.seep(&close, DAMP, |x, y| {
            on(wet, x, y).then(|| {
                let p = [x as f64 * STEP, y as f64 * STEP];
                let dry = 0.16 + 0.24 * entry[0].at(p) + 0.1 * entry[1].at(p);
                (-dry.clamp(0.0, 1.3)).exp()
            })
        });
        let soaks = soaks(key);
        let dose = |p: [f64; 2]| {
            let far = grid.at(&damp, p);
            soaks
                .iter()
                .map(|soak| (soak.reach - far).max(0.0))
                .sum::<f64>()
                / 2.6
        };
        let mut layer = Layer::new(sheet);
        layer.crack(&mut dice, &dose, soaks[0].begins);
        let (pieces_size, pieces) = layer.pieces(&mut dice, &dose);
        let (size, fields) = Self::fields(grid, [&air, &damp]);
        let (cracks, cells) = layer.listed();
        Self {
            size,
            fields,
            pieces_size,
            pieces,
            cracks,
            cells,
        }
    }
}

/// How far a place is from a side: left, top, right or bottom.
fn from_side(sheet: [f64; 2], side: usize, p: [f64; 2]) -> f64 {
    let axis = side % 2;
    if side < 2 {
        p[axis]
    } else {
        sheet[axis] - p[axis]
    }
}

/// A crack so far: its places, and when it got to each.
type Path = Vec<([f64; 2], f64)>;

/// The gelatin of a sheet, and its cracks.
struct Layer {
    sheet: [f64; 2],
    row: usize,
    /// Parts of cracks: their ends with the times, and the crack that each belongs to.
    parts: Vec<([[f64; 2]; 2], [f64; 2], usize)>,
    /// The parts in each cell of [CELL], by their middle.
    near: Vec<Vec<usize>>,
    paths: Vec<Path>,
}

fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The closest place to `p` between `a` and `b`, as a share of the way.
fn closest(p: [f64; 2], [a, b]: [[f64; 2]; 2]) -> f64 {
    let [x, y] = [b[0] - a[0], b[1] - a[1]];
    (((p[0] - a[0]) * x + (p[1] - a[1]) * y) / (x * x + y * y).max(1e-12)).clamp(0.0, 1.0)
}

fn between(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Where the way from `a` to `b` crosses a part of a crack, as shares of both.
fn crosses([a, b]: [[f64; 2]; 2], [c, d]: [[f64; 2]; 2]) -> Option<[f64; 2]> {
    let [r, s] = [[b[0] - a[0], b[1] - a[1]], [d[0] - c[0], d[1] - c[1]]];
    let area = r[0] * s[1] - r[1] * s[0];
    if area.abs() < 1e-12 {
        return None;
    }
    let from = [c[0] - a[0], c[1] - a[1]];
    let t = (from[0] * s[1] - from[1] * s[0]) / area;
    let u = (from[0] * r[1] - from[1] * r[0]) / area;
    let on = -1e-6..=1.0 + 1e-6;
    (on.contains(&t) && on.contains(&u)).then_some([t, u])
}

impl Layer {
    fn new(sheet: [f64; 2]) -> Self {
        let [row, column] = sheet.map(|side| (side / CELL).ceil() as usize);
        Self {
            sheet,
            row,
            parts: Vec::new(),
            near: vec![Vec::new(); row * column],
            paths: Vec::new(),
        }
    }

    fn cell(&self, p: [f64; 2]) -> [usize; 2] {
        let column = self.near.len() / self.row;
        [(p[0], self.row), (p[1], column)]
            .map(|(at, count)| ((at / CELL).max(0.0) as usize).min(count - 1))
    }

    /// The parts of cracks around a place.
    fn around(&self, p: [f64; 2], far: f64) -> impl Iterator<Item = usize> + '_ {
        // A part is shorter than a cell.
        let far = far + CELL / 2.0;
        let low = self.cell([p[0] - far, p[1] - far]);
        let high = self.cell([p[0] + far, p[1] + far]);
        (low[1]..=high[1])
            .flat_map(move |y| (low[0]..=high[0]).map(move |x| y * self.row + x))
            .flat_map(|cell| self.near[cell].iter().copied())
    }

    /// How far the closest crack is, the closest place on it, and when it got there.
    fn nearest(&self, p: [f64; 2], far: f64) -> Option<(f64, [f64; 2], f64)> {
        let mut best: Option<(f64, [f64; 2], f64)> = None;
        for part in self.around(p, far) {
            let (ends, births, _) = self.parts[part];
            let t = closest(p, ends);
            let place = between(ends[0], ends[1], t);
            let away = apart(p, place);
            if away < best.map_or(far, |best| best.0) {
                best = Some((away, place, births[0] + (births[1] - births[0]) * t));
            }
        }
        best
    }

    /// The first crack on the way from `a` to `b`.
    fn hit(&self, a: [f64; 2], b: [f64; 2]) -> Option<([f64; 2], f64)> {
        let mut first: Option<(f64, f64)> = None;
        for part in self.around(between(a, b, 0.5), apart(a, b)) {
            let (ends, births, _) = self.parts[part];
            if let Some([t, u]) = crosses([a, b], ends)
                && first.is_none_or(|(found, _)| t < found)
            {
                first = Some((t, births[0] + (births[1] - births[0]) * u));
            }
        }
        first.map(|(t, birth)| (between(a, b, t), birth))
    }

    fn add(&mut self, path: Path) {
        let own = self.paths.len();
        for ends in path.windows(2) {
            let [(a, from), (b, to)] = [ends[0], ends[1]];
            let [x, y] = self.cell(between(a, b, 0.5));
            self.near[y * self.row + x].push(self.parts.len());
            self.parts.push(([a, b], [from, to], own));
        }
        self.paths.push(path);
    }

    /// `dose` is how much a place was soaked in all, up to about 1, and `wet` when that began.
    fn crack(&mut self, dice: &mut Dice, dose: &impl Fn([f64; 2]) -> f64, wet: f64) {
        const STRIDE: f64 = 1.2;
        /// Below this dose, nothing cracks.
        const TOUGH: f64 = 0.13;
        // Flaws of the cut edge. The worse one is, and the more often it was soaked, the earlier it
        // gives way.
        let mut flaws = Vec::new();
        for side in 0..4 {
            let axis = side % 2;
            let length = self.sheet[1 - axis];
            let mut along = dice.between(0.2, 1.0);
            while along < length {
                let mut p = [0.0; 2];
                p[1 - axis] = along;
                p[axis] = if side < 2 { 0.0 } else { self.sheet[axis] };
                let soaked = dose(p);
                if soaked > TOUGH + 0.08 {
                    let birth = wet + 0.1 + 0.13 * dice.unit().powf(0.7) / soaked;
                    flaws.push((birth, side, p));
                }
                along += dice.between(0.5, 1.3);
            }
        }
        flaws.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The stress is nearly the same for neighbours, so they stay parallel.
        let sway = Waves::new(dice, 38.0);
        for (birth, side, start) in flaws {
            let axis = side % 2;
            let inward = if side < 2 { 1.0 } else { -1.0 };
            if self.nearest(start, dice.between(1.3, 2.0)).is_some() {
                continue;
            }
            let resists = TOUGH + 0.22 * dice.unit().powi(2);
            let mut time = birth;
            // From a little outside, so that nothing is left at the edge.
            let mut p = start;
            p[axis] -= 0.3 * inward;
            let mut path = vec![(p, time)];
            let mut stray = dice.between(-0.05, 0.05);
            loop {
                let deep = (p[axis] - start[axis]).abs();
                let soaked = dose(p);
                if soaked < resists || path.len() > 200 {
                    break;
                }
                // A crack takes the stress off what is beside it, the further the longer it is.
                let shade = 1.1 + (0.095 * deep).min(4.0);
                let ahead = 0.3 * shade;
                let mut look = p;
                look[axis] += inward * ahead;
                if let Some((_, place, reached)) = self.nearest(look, shade) {
                    // Many turn towards the other crack and end there.
                    if dice.unit() < 0.5 && apart(p, place) > 0.1 {
                        let long = apart(p, place);
                        let steps = (long / STRIDE).ceil();
                        let on = |step: f64| between(p, place, step / steps * (1.0 + 0.05 / long));
                        let when = time.max(reached) + 0.02;
                        path.extend((1..=steps as u32).map(|step| (on(step.into()), when)));
                    }
                    break;
                }
                stray = 0.8 * stray + dice.between(-0.05, 0.05);
                let (across, along) = (0.13 * sway.at(p) + stray).sin_cos();
                let mut next = p;
                next[axis] += STRIDE * along * inward;
                next[1 - axis] += STRIDE * across;
                time += 0.0045 * STRIDE / (soaked - 0.5 * TOUGH);
                if let Some((place, reached)) = self.hit(p, next) {
                    path.push((between(p, place, 1.0 + 0.05 / STRIDE), time.max(reached)));
                    break;
                }
                p = next;
                path.push((p, time));
                if !(0..2).all(|i| (0.0..=self.sheet[i]).contains(&p[i])) {
                    break;
                }
            }
            if path.len() > 2 {
                self.add(path);
            }
        }
        self.cross(dice, dose);
    }

    /// Cracks from one crack to the next.
    fn cross(&mut self, dice: &mut Dice, dose: &impl Fn([f64; 2]) -> f64) {
        const STRIDE: f64 = 0.7;
        let mut starts = Vec::new();
        for path in &self.paths {
            let mut left = dice.between(0.8, 3.0);
            for ends in path.windows(2) {
                let [(a, from), (b, to)] = [ends[0], ends[1]];
                left -= apart(a, b);
                if left > 0.0 {
                    continue;
                }
                left = dice.between(0.9, 4.2);
                let soaked = dose(a);
                if soaked < 0.24 {
                    continue;
                }
                let t = dice.unit();
                let way = (b[1] - a[1]).atan2(b[0] - a[0]);
                let side = if dice.unit() < 0.5 { 0.25 } else { -0.25 };
                let wait = 0.03 + 0.12 * -dice.unit().max(1e-3).ln() / soaked.max(0.3);
                starts.push((
                    from + (to - from) * t + wait,
                    between(a, b, t),
                    way + side * TAU + dice.between(-0.16, 0.16),
                ));
            }
        }
        starts.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (birth, start, mut way) in starts {
            let step =
                |p: [f64; 2], way: f64, far: f64| [p[0] + far * way.cos(), p[1] + far * way.sin()];
            // It begins on the other crack, so only what is ahead counts.
            let mut p = step(start, way, 0.02);
            let mut path = vec![(step(start, way, -0.05), birth), (p, birth)];
            let mut time = birth;
            let mut met = false;
            while path.len() < 14 {
                way += dice.between(-0.12, 0.12);
                let next = step(p, way, STRIDE);
                time += 0.004;
                if let Some((place, reached)) = self.hit(p, next) {
                    path.push((step(place, way, 0.05), time.max(reached)));
                    met = true;
                    break;
                }
                p = next;
                path.push((p, time));
            }
            let middle = between(start, path[path.len() - 1].0, 0.5);
            // Not beside another one, which took the stress off already.
            if met && self.nearest(middle, 0.45).is_none() {
                self.add(path);
            }
        }
    }

    /// When each piece comes off: what has cracks or the edge all around it, and glue that the damp has
    /// weakened.
    fn pieces(&self, dice: &mut Dice, dose: &impl Fn([f64; 2]) -> f64) -> ([u32; 2], Vec<f32>) {
        let [width, height] = self.sheet.map(|side| (side / PIECE_STEP).round() as usize);
        let place = |x: usize, y: usize| [x, y].map(|i| (i as f64 + 0.5) * PIECE_STEP);
        // When the way from each node to the next one, to the right and down, was cut.
        let mut cuts = vec![[f64::MAX; 2]; width * height];
        for (ends, births, _) in &self.parts {
            let node = |value: f64, count: usize| {
                ((value / PIECE_STEP - 0.5).floor().max(0.0) as usize).min(count - 1)
            };
            let range = |axis: usize, count: usize| {
                let [a, b] = [ends[0][axis], ends[1][axis]];
                node(a.min(b) - PIECE_STEP, count)..=node(a.max(b) + PIECE_STEP, count)
            };
            for y in range(1, height) {
                for x in range(0, width) {
                    let here = place(x, y);
                    for (way, there) in [place(x + 1, y), place(x, y + 1)].into_iter().enumerate() {
                        if let Some([_, u]) = crosses([here, there], *ends) {
                            let birth = births[0] + (births[1] - births[0]) * u;
                            let cut = &mut cuts[y * width + x][way];
                            *cut = cut.min(birth);
                        }
                    }
                }
            }
        }
        /// The largest piece that the damp can loosen as a whole, in nodes.
        const LARGEST: usize = (110.0 / (PIECE_STEP * PIECE_STEP)) as usize;
        let mut pieces = vec![NEVER as f32; width * height];
        let mut known = vec![false; width * height];
        for first in 0..width * height {
            if known[first] {
                continue;
            }
            known[first] = true;
            let mut piece = vec![first];
            let mut closed = 0.0_f64;
            let mut at_edge = false;
            let mut next = 0;
            while next < piece.len() {
                let i = piece[next];
                next += 1;
                let (x, y) = (i % width, i / width);
                at_edge |= x == 0 || y == 0 || x + 1 == width || y + 1 == height;
                let mut go = |there: usize, cut: f64| {
                    if cut < NEVER {
                        closed = closed.max(cut);
                    } else if !known[there] {
                        known[there] = true;
                        piece.push(there);
                    }
                };
                if x > 0 {
                    go(i - 1, cuts[i - 1][0]);
                }
                if x + 1 < width {
                    go(i + 1, cuts[i][0]);
                }
                if y > 0 {
                    go(i - width, cuts[i - width][1]);
                }
                if y + 1 < height {
                    go(i + width, cuts[i][1]);
                }
            }
            if piece.len() > LARGEST {
                continue;
            }
            let soaked = piece
                .iter()
                .map(|&i| dose(place(i % width, i / width)))
                .sum::<f64>()
                / piece.len() as f64;
            // Its glue gives way at random, sooner where damp also gets in from the edge.
            let luck = -dice.unit().max(1e-4).ln();
            let holds = (0.03 + 0.27 * luck) / (0.25 + 1.7 * soaked * soaked);
            let off = closed + holds * if at_edge { 0.6 } else { 1.0 };
            for i in piece {
                pieces[i] = off.min(NEVER) as f32;
            }
        }
        ([width as u32, height as u32], pieces)
    }

    /// The cracks, and those close to each cell.
    fn listed(&self) -> (Vec<Crack>, Vec<u32>) {
        let column = self.near.len() / self.row;
        let mut lists = vec![Vec::new(); self.near.len()];
        for (part, (ends, ..)) in self.parts.iter().enumerate() {
            let low = [0, 1].map(|i| ends[0][i].min(ends[1][i]) - NEAR);
            let high = [0, 1].map(|i| ends[0][i].max(ends[1][i]) + NEAR);
            let [low, high] = [self.cell(low), self.cell(high)];
            for y in low[1]..=high[1] {
                for x in low[0]..=high[0] {
                    lists[y * self.row + x].push(part as u32);
                }
            }
        }
        debug_assert_eq!(lists.len(), self.row * column);
        let mut cells = Vec::with_capacity(lists.len() + 1);
        let mut end = lists.len() as u32 + 1;
        for list in &lists {
            cells.push(end);
            end += list.len() as u32;
        }
        cells.push(end);
        cells.extend(lists.into_iter().flatten());
        let point = |p: [f64; 2]| p.map(|value| value as f32);
        let mut cracks: Vec<_> = self
            .parts
            .iter()
            .map(|(ends, births, _)| Crack {
                from: point(ends[0]),
                to: point(ends[1]),
                births: point(*births),
                unused: [0.0; 2],
            })
            .collect();
        if cracks.is_empty() {
            // A buffer can't be empty.
            cracks.push(Crack::zeroed());
        }
        (cracks, cells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(aging: u32, seed: u64) -> Key {
        Key {
            aging,
            seed,
            turn: 0,
            size: [254, 169],
        }
    }

    #[test]
    fn air_gets_in_as_far_as_its_law_says() {
        let grid = Grid::new([200.0, 200.0]);
        let one_side = |open: f64| {
            let gap = grid.map(|_| open);
            grid.seep(&gap, AIR, |x, _| (x == 0).then_some(1.0))
        };
        // In depths, the way in is the distance over the depth.
        let even = one_side(1.0);
        for x in [6.0, 12.0, 30.0, 60.0] {
            let found = grid.at(&even, [x, 100.0]);
            assert!((found - x / AIR).abs() < 0.02 * x / AIR, "{x}: {found}");
        }
        // The depth goes with the root of the gap.
        let wide = grid.at(&one_side(4.0), [48.0, 100.0]);
        assert!((wide - 48.0 / (2.0 * AIR)).abs() < 0.05, "{wide}");
    }

    #[test]
    fn a_soaking_slows_down_and_stops() {
        for soak in soaks(&key(ALBUM, 1)) {
            let front = |share: f64| soak.front(soak.begins + share * SOAKING);
            assert_eq!(front(-1.0), 0.0);
            assert!((front(0.25) - 0.5 * soak.reach).abs() < 1e-9);
            assert_eq!(front(5.0), soak.reach);
        }
    }

    #[test]
    fn cracks_run_in_from_the_edge_and_thin_out() {
        for seed in 0..12 {
            let History { cracks, .. } = History::new(&key(ALBUM, seed));
            assert!(cracks.len() > 150, "{seed}: {}", cracks.len());
            let mut deep = [0; 2];
            for crack in &cracks {
                let [x, y] = crack.from;
                let edge = x.min(254.0 - x).min(y).min(169.0 - y);
                assert!(edge < 75.0, "{seed}: one is {edge} mm inside");
                if (0.0..10.0).contains(&edge) {
                    deep[0] += 1;
                } else if (25.0..35.0).contains(&edge) {
                    deep[1] += 1;
                }
                // The cells find every crack at a place.
                let long = (crack.to[0] - x).hypot(crack.to[1] - y);
                assert!(f64::from(long) < CELL, "{long}");
                assert!(crack.births[1] >= crack.births[0] && crack.births[0] > 0.1);
            }
            assert!(deep[0] > 2 * deep[1], "{seed}: {deep:?}");
        }
    }

    #[test]
    fn pieces_come_off_one_by_one_and_only_after_they_cracked() {
        for seed in 0..12 {
            let history = History::new(&key(ALBUM, seed));
            let first = history.cracks.iter().map(|crack| crack.births[0]);
            let first = first.fold(f32::MAX, f32::min);
            let gone = |age: f32| history.pieces.iter().filter(|&&off| off < age).count();
            assert_eq!(gone(first), 0);
            let ages = [0.5, 0.7, 0.85, 1.0].map(gone);
            assert!(ages.is_sorted() && ages[3] > ages[1], "{seed}: {ages:?}");
            // Most of the sheet stays.
            let share = ages[3] as f64 / history.pieces.len() as f64;
            assert!((0.002..0.2).contains(&share), "{seed}: {share}");
        }
    }

    #[test]
    fn contacts_grow_in_number_and_size() {
        for seed in 0..40 {
            let history = History::new(&key(1, seed));
            let share = |of: &dyn Fn(&[f32; 2]) -> bool| {
                let count = history.fields.iter().filter(|&place| of(place)).count();
                count as f64 / history.fields.len() as f64
            };
            let stuck = |age: f32| share(&|[touches, _]| *touches < age);
            let torn = |age: f32| share(&|[touches, holds]| touches + holds < age);
            let ages = [0.1, 0.3, 0.6, 1.0].map(stuck);
            assert!(ages.is_sorted_by(|a, b| a < b), "{seed}: {ages:?}");
            assert!(ages[3] < 0.8, "{seed}: {ages:?}");
            assert!(torn(0.6) > 0.0005, "{seed}: nothing tore by the middle");
            assert!(torn(1.0) < 0.35, "{seed}: {}", torn(1.0));
        }
    }

    #[test]
    fn the_sun_comes_from_one_side_and_its_dose_adds_up() {
        let mut sides = [0; 4];
        for seed in 0..40 {
            let key = key(SUN, seed);
            let side = exposed(&key);
            sides[side] += 1;
            let history = History::new(&key);
            let [width, height] = history.size.map(|side| side as usize);
            let at = |x: usize, y: usize| history.fields[y * width + x];
            let middle = [width / 2, height / 2];
            let mut place = middle;
            place[side % 2] = if side < 2 {
                0
            } else {
                [width, height][side % 2] - 1
            };
            let [sun, damp] = at(place[0], place[1]);
            assert!(sun < 0.01 && damp < 1.4, "{seed}: {sun} {damp}");
            let [far, dry] = at(middle[0], middle[1]);
            assert!(far > 0.8 && dry > damp, "{seed}: {far} {dry}");
            let days = |age: f64| {
                let of = Age::new([SUN, 0], seed, [250.0, 167.0], 10.0, 0.1, [age, 0.2]);
                of.params.suns.iter().sum::<f32>()
            };
            assert!((days(0.37) - 0.37).abs() < 1e-5 && (days(1.0) - 1.0).abs() < 1e-5);
        }
        assert!(sides.iter().all(|&count| count > 3), "{sides:?}");
    }

    #[test]
    fn neither_slider_nor_a_border_makes_another_history() {
        let of = |wide: f64, age: f64, yellowing: f64| {
            Age::new([ALBUM, 0], 3, [250.0, 167.0], wide, 0.1, [age, yellowing])
        };
        let usual = of(10.0, 0.5, 0.2);
        for other in [of(0.0, 0.5, 0.2), of(20.0, 0.1, 0.2), of(10.0, 1.0, 1.0)] {
            assert_eq!(other.key, usual.key);
            assert_ne!(other.params, usual.params);
        }
    }
}
