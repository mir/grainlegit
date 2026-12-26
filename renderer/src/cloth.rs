//! How cloth is made, as numbers for `cloth.wgsl`. Since film model 6.
//!
//! Fibres are spun into yarn, which is never even: every thread has its own thickness and takes its
//! own amount of dye, and flax and cotton leave slubs and neps in it. A loom crosses warp and weft.
//! Wool is then felted and brushed, which covers the weave with a nap. The picture is printed into
//! the threads, so those on top get most of the dye.
//!
//! Spacings of cotton, and of linen until film model 8, were measured on scans of real cloth (Poly
//! Haven). Newer linen is finer by eye, and newer wool is felted instead of brushed. Heights began at
//! the slopes of these scans, and those of linen and cotton were lowered by 30% by eye.
//! The unevenness of yarn is half of the variation of mass that spinners measure: 30% for flax and
//! 13% for cotton. The dye, the light between the threads and the nap are estimates.

use crate::mill::{Recipe, Sheet, shading};
use crate::settings::{Making, Settings};
use bytemuck::{Pod, Zeroable};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

/// The threads of the warp or the weft.
#[derive(Clone, Copy)]
pub struct Threads {
    /// Millimetres from one to the next.
    pub spacing: f64,
    /// Deviation of a bell curve that is like the ridge of a thread, in threads.
    pub width: f64,
    /// How far they rise, in micrometres.
    pub height: f64,
    /// Deviation of their thickness, and of the logarithm of their dye.
    pub vary: f64,
    pub tone: f64,
    /// Slubs in a metre of thread, and how much thicker they are.
    pub slubs: f64,
    pub slub: f64,
}

/// The warp is on top of `over` threads out of `repeat`, and the next one `step` threads later.
#[derive(Clone, Copy)]
pub struct Weave {
    pub repeat: i32,
    pub step: i32,
    pub over: i32,
}

pub const PLAIN: Weave = Weave {
    repeat: 2,
    step: 1,
    over: 1,
};
/// With as much weft as warp on top, its steps would look like zigzags. This one has clear ribs.
pub const TWILL: Weave = Weave {
    repeat: 3,
    step: 1,
    over: 2,
};

/// Tangled fibres: neps and pills.
#[derive(Clone, Copy)]
pub struct Knots {
    /// How many there are on a square centimetre.
    pub density: f64,
    /// Deviation in millimetres, and height in micrometres.
    pub width: f64,
    pub height: f64,
    /// How much more dye they take, as a logarithm.
    pub coat: f64,
}

/// Fibres that a brush pulled out of the cloth.
#[derive(Clone, Copy)]
pub struct Nap {
    /// RMS height in micrometres.
    pub height: f64,
    /// How much of the weave they hide.
    pub cover: f64,
    /// Half the length of what shows of the longest fibres, in millimetres.
    pub length: f64,
    /// How wavy they are, 1 for an ordinary fleece.
    pub curl: f64,
    /// How far they crimp more tightly and gather in ringlets, from not at all (0) to all of them (1).
    pub ringlets: f64,
    /// How far they stray from the way they were brushed, in radians.
    pub tangle: f64,
    /// How many there are, 1 for an ordinary fleece.
    pub dense: f64,
    /// How cloudy the wool is, since it was mixed from fibres of many colours: not at all (0) to
    /// clearly (1).
    pub clouds: f64,
}

/// What shows of the threads from close by. All of it is an estimate.
#[derive(Clone, Copy)]
pub struct Detail {
    /// Deviation of how far ink runs along a thread, in millimetres.
    pub wick: f64,
    /// Share of the height of a thread by which its fibres roughen it, and RMS of their light.
    pub fibre: f64,
    pub fibre_light: f64,
    /// Deviation of the density of the colour of single fibres, in the nap if there is one.
    pub fibre_stain: f64,
    /// Deviation of the density of the natural colour, and flecks of straw on a square centimetre.
    pub stain: f64,
    pub flecks: f64,
    /// Light lost in the holes between threads, and in the shadow of a thread.
    pub deep: f64,
    pub cast: f64,
}

#[derive(Clone, Copy)]
pub struct Cloth {
    /// What it was until film model 8, if that was another one.
    pub before: Option<&'static Cloth>,
    pub weave: Weave,
    /// How gradually a thread dives under another, in threads. Felted yarn has no clear edges.
    pub edge: f64,
    pub warp: Threads,
    pub weft: Threads,
    /// Deviation of the length of a slub, as a share of [STRETCH].
    pub slub_length: f64,
    /// Millimetres by which threads wander.
    pub wander: f64,
    /// How much closer or further apart they are in some parts, as a share, and how far each one
    /// strays by itself, in threads.
    pub strain: f64,
    pub roam: f64,
    /// Deviation of the thickness of a thread from one crossing to the next.
    pub tight: f64,
    /// Slope of shallow waves in the cloth.
    pub pucker: f64,
    /// How steep its soft wrinkles are, 1 for cloth that was crumpled.
    pub wrinkles: f64,
    /// How much more dye and light the tops of the threads get than the gaps.
    pub coat: f64,
    pub gap: f64,
    /// How much of a hole between threads is open, if loose fibres close the small ones.
    pub open: Option<f64>,
    /// Bands along the warp and the weft.
    pub bands: [f64; 2],
    pub knots: Option<Knots>,
    pub nap: Option<Nap>,
    pub detail: Option<Detail>,
}

/// Millimetres in which a thread has at most one slub.
const STRETCH: f64 = 30.0;
/// Millimetres between places where there may be a knot.
const KNOTS: f64 = 3.0;
/// Deviation of the width of a fibre in the nap, in millimetres. Fibres of wool are 14 to 25 µm wide,
/// and lie in locks.
const NAP_WIDTH: f64 = 0.022;
/// Fibres in a square as wide as half of the longest one, for each millimetre of that.
const NAP_FIBRES: f64 = 15.0;
/// Mean length of a fibre, as a share of the longest. As in cloth.wgsl.
const NAP_SHARE: f64 = 0.675;
/// RMS of the light that fibres on top catch, and take from those below. An estimate.
const NAP_LIGHT: f64 = 0.08;
/// The same for the locks they lie in.
const LOCKS: f64 = 0.03;
/// Sizes of the clouds in felted wool and of its flecks, in millimetres, and the mean squares of the
/// dye that both take. As in cloth.wgsl.
const CLOUDS: [f64; 4] = [4.3, 1.7, 0.75, 0.4];
const CLOUD_SQUARES: [f64; 4] = [0.000_914, 0.001_481, 0.001_088, 0.002_873];
/// Fibres that bend more than this would leave the reach of the shader.
const MOST_CURL: f64 = 3.0;
/// Mean square of the slope of soft wrinkles along each axis, for thin cloth and for wool, and how
/// much of that slope reaches the sheen. Measured on a copy of the code in cloth.wgsl.
const WRINKLE_SLOPES: [f64; 2] = [0.003_907, 0.002_051];
const WRINKLE_SHEEN: f64 = 0.35;
/// Steepness that the tightest crimp adds.
const TIGHTEST: f64 = 1.3;
/// How far a thread casts its shadow, in spacings of the finer threads.
const REACH: f64 = 0.22;
/// The most light that is lost in a hole, since threads shine through. As in cloth.wgsl.
const DARKEST: f64 = 0.45;
/// As in cloth.wgsl: between fibres, how far twist takes them sideways, and between flecks.
const FIBRE: f64 = 0.07;
const TWIST: f64 = 0.22;
const FLECKS: f64 = 3.0;
/// Mean square of the slope of a field from cloth.wgsl, with one feature per unit.
const STREAKS: f64 = 3.23;
/// Mean square of their relative heights, which are spread evenly from 0.4 to 1.6.
const NAP_HEIGHTS: f64 = 1.0 + 1.44 / 12.0;

// The order is shared with cloth.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Thread {
    spacing: f32,
    width: f32,
    seen: f32,
    edge: f32,
    height: f32,
    mean: f32,
    fade: f32,
    vary: f32,
    tone: f32,
    slubs: f32,
    slub: f32,
    slub_length: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Params {
    threads: [Thread; 2],
    repeat: i32,
    step: i32,
    over: i32,
    pitch: f32,
    stretch: f32,
    wander: f32,
    shade: f32,
    coat: f32,
    coat_mean: f32,
    gap: f32,
    knots: f32,
    knot_chance: f32,
    knot: f32,
    knot_height: f32,
    knot_coat: f32,
    nap: f32,
    nap_width: f32,
    nap_height: f32,
    nap_shade: f32,
    nap_light: f32,
    nap_level: f32,
    locks: f32,
    nap_cover: f32,
    nap_spread: f32,
    fibres: u32,
    curl: f32,
    crimp: f32,
    ringlets: f32,
    strain: f32,
    roam: f32,
    pucker: f32,
    deep: f32,
    cast: f32,
    level: f32,
    reach: f32,
    fibre: f32,
    fibre_light: f32,
    stain: f32,
    fleck_chance: f32,
    fibre_stain: f32,
    nap_stain: f32,
    tight: f32,
    bands: [f32; 2],
    pub origin: [u32; 2],
    pub seed: [u32; 2],
    clouds: [f32; 4],
    open: f32,
    wrinkles: f32,
    padding: [f32; 2],
}

impl Params {
    /// Whether the shader needs the code of limp cloth.
    pub fn limp(&self) -> bool {
        self.open > 0.0 || self.clouds[0] > 0.0 || self.wrinkles > 0.0
    }
}

/// Deviation of what a pixel shows, for a pixel of this many threads. A square pixel lets some
/// waves through that are finer than itself, so near that size this blurs more than a pixel does.
fn blur(pixel: f64) -> f64 {
    let t = ((pixel - 0.3) / 0.5).clamp(0.0, 1.0);
    pixel * (0.2887 + 0.12 * t * t * (3.0 - 2.0 * t))
}

/// An even weave, as its slope across and down, its height, and how much of a hole there is.
/// `shift` is in millimetres.
fn relief(weave: Weave, threads: &[Thread; 2], shift: f64) -> Vec<[f64; 4]> {
    const STEPS: usize = 8;
    let n = weave.repeat as usize;
    let side = n * STEPS;
    let place = |step: usize| (step as f64 + 0.5) / STEPS as f64;
    // Of each kind: the ridge of thread 0 with its repeats, and a stretch that shows, as height and
    // slope.
    let shapes: [Vec<[f64; 4]>; 2] = [0, 1].map(|kind| {
        let thread = threads[kind];
        let [own, other] = [kind, 1 - kind].map(|kind| shift / f64::from(threads[kind].spacing));
        let [seen, edge] = [thread.seen, thread.edge].map(f64::from);
        (0..side)
            .map(|step| {
                let mut sum = [0.0; 4];
                for turn in -3..=3 {
                    let middle = place(step) - 0.5 + f64::from(turn * weave.repeat);
                    let at = middle + own;
                    let ridge = f64::from(thread.width) / seen
                        * (-0.5 * (at / seen).powi(2)).exp()
                        * f64::from(thread.fade);
                    let steep = 0.907 / edge;
                    let [a, b] = [0.5, -0.5].map(|side| (steep * (middle + other + side)).tanh());
                    let part = [
                        ridge,
                        -at / (seen * seen) * ridge,
                        0.5 * (a - b),
                        0.5 * steep * (b * b - a * a),
                    ];
                    sum = std::array::from_fn(|i| sum[i] + part[i]);
                }
                sum
            })
            .collect()
    });
    // What shows of thread `index` of one kind along the others.
    let shows: [Vec<[f64; 2]>; 2] = [0, 1].map(|kind| {
        (0..n * side)
            .map(|at| {
                let [index, step] = [at / side, at % side];
                (0..n).fold([0.0; 2], |sum, other| {
                    let [warp, weft] = if kind == 0 {
                        [index, other]
                    } else {
                        [other, index]
                    };
                    let turn = weft as i32 - weave.step * warp as i32;
                    if (turn.rem_euclid(weave.repeat) < weave.over) != (kind == 0) {
                        return sum;
                    }
                    let shape = shapes[kind][(step + side - other * STEPS) % side];
                    [sum[0] + shape[2], sum[1] + shape[3]]
                })
            })
            .collect()
    });
    let mut places = Vec::with_capacity(side * side);
    let mean: f64 = threads
        .iter()
        .map(|thread| f64::from(thread.mean * thread.fade))
        .sum();
    for y in 0..side {
        for x in 0..side {
            let covers = [(0, x), (1, y)].map(|(kind, across): (usize, usize)| {
                let ridges = (0..n).map(|i| shapes[kind][(across + side - i * STEPS) % side][0]);
                (1.0 - ridges.sum::<f64>()).max(0.0)
            });
            let mut all = [0.0, 0.0, -mean, covers[0] * covers[1]];
            for index in 0..n {
                for kind in 0..2 {
                    let [across, along] = if kind == 0 { [x, y] } else { [y, x] };
                    let ridge = shapes[kind][(across + side - index * STEPS) % side];
                    let shown = shows[kind][index * side + along];
                    let height = f64::from(threads[kind].height);
                    all[kind] += height * ridge[1] * shown[0] / f64::from(threads[kind].spacing);
                    all[1 - kind] +=
                        height * ridge[0] * shown[1] / f64::from(threads[1 - kind].spacing);
                    all[2] += ridge[0] * shown[0];
                }
            }
            places.push(all);
        }
    }
    places
}

/// Mean squares of an even weave: of its slope across and down, and of its height.
fn squares(weave: Weave, threads: &[Thread; 2]) -> [f64; 3] {
    let places = relief(weave, threads, 0.0);
    [0, 1, 2].map(|i| places.iter().map(|all| all[i] * all[i]).sum::<f64>() / places.len() as f64)
}

impl Cloth {
    /// The cloth of an edit, as its film model and its controls make it.
    pub fn chosen(self, film: &Settings) -> Self {
        let own = match self.before {
            Some(before) if !film.limp() => *before,
            _ => self,
        };
        let mut made = own.made(&film.making);
        if !film.limp() {
            made.wrinkles = 0.0;
        }
        if film.ringlets() {
            made.ringed(&film.making)
        } else {
            made
        }
    }

    /// How open a hole is that no thread covers this much of.
    fn hole(&self, bare: f64) -> f64 {
        self.open.map_or(bare, |open| {
            let t = ((bare - 0.02) / 0.1).clamp(0.0, 1.0);
            open * bare * t * t * (3.0 - 2.0 * t)
        })
    }

    /// This cloth, made as someone asked.
    fn made(mut self, making: &Making) -> Self {
        let size = making.threads.clamp(0.25, 4.0);
        let uneven = making.uneven.clamp(0.0, 3.0);
        self.tight *= uneven;
        // They are rare, so that more of them only show if there are many more.
        let slubs = making.slubs.max(0.0).powi(2);
        for threads in [&mut self.warp, &mut self.weft] {
            threads.spacing *= size;
            threads.height *= size;
            threads.vary *= uneven;
            threads.tone *= uneven;
            threads.slubs = (threads.slubs * slubs).min(0.8 * 1000.0 / STRETCH);
        }
        let stretch = making.stretch.max(0.0);
        self.strain *= stretch;
        self.wander *= stretch;
        self.pucker *= stretch;
        self.wrinkles *= making.wrinkles.max(0.0);
        // Threads don't cross their neighbours.
        self.roam = (self.roam * stretch).min(self.roam.max(0.25));
        self.gap *= 0.5 + 0.5 * making.gaps.max(0.0);
        // Knots are neps in cotton, and pills on wool. They are rare too.
        let knots = if self.nap.is_some() {
            making.pills
        } else {
            making.neps
        };
        self.knots = self.knots.map(|own| Knots {
            density: own.density * knots.max(0.0).powi(2),
            ..own
        });
        self.detail = self.detail.map(|own| Detail {
            wick: own.wick * making.bleed.max(0.0),
            deep: own.deep * making.gaps.max(0.0),
            cast: own.cast * making.gaps.max(0.0),
            flecks: own.flecks * making.straw.max(0.0),
            fibre_stain: own.fibre_stain * making.colours.max(0.0),
            ..own
        });
        let fluff = making.fluff.max(0.0);
        self.nap = self.nap.filter(|_| fluff > 0.0).map(|own| {
            let cover = 1.0 - (1.0 - own.cover).powf(fluff);
            Nap {
                height: own.height * cover / own.cover,
                cover,
                length: own.length * making.length.clamp(0.25, 2.5),
                curl: (own.curl * making.curl.clamp(0.0, 3.0)).min(MOST_CURL),
                ringlets: 0.0,
                tangle: own.tangle * making.tangle.max(0.0),
                dense: own.dense,
                clouds: own.clouds * making.colours.clamp(0.0, 2.0),
            }
        });
        self
    }

    /// Turns curl beyond that of an ordinary fleece into ringlets, since film model 8. Single fibres
    /// are too fine to change a whole picture.
    fn ringed(mut self, making: &Making) -> Self {
        if let Some(nap) = &mut self.nap {
            nap.ringlets = (making.curl - 1.0).clamp(0.0, 1.0);
        }
        self
    }

    fn threads(&self, pitch: f64) -> [Thread; 2] {
        let share = f64::from(self.weave.over) / f64::from(self.weave.repeat);
        [
            (self.warp, self.weft, share),
            (self.weft, self.warp, 1.0 - share),
        ]
        .map(|(own, other, share)| {
            let pixel = pitch / own.spacing;
            let fade = 1.0 - ((pixel - 2.0) / 1.0).clamp(0.0, 1.0);
            // The ridge of a thick thread is higher and wider.
            let uneven = 1.0 + own.vary * own.vary + self.tight * self.tight;
            Thread {
                spacing: own.spacing as f32,
                width: own.width as f32,
                seen: own.width.hypot(blur(pixel)) as f32,
                edge: self.edge.hypot(blur(pitch / other.spacing)) as f32,
                height: (own.height / 1000.0) as f32,
                mean: (own.width * (2.0 * PI).sqrt() * share * uneven) as f32,
                fade: fade as f32,
                vary: own.vary as f32,
                tone: own.tone as f32,
                slubs: (own.slubs * STRETCH / 1000.0) as f32,
                slub: own.slub as f32,
                slub_length: self.slub_length as f32,
            }
        })
    }

    /// The cloth with `pitch` millimetres to a pixel, whose threads spread light by `scatter`.
    pub fn sheet(&self, pitch: f64, scatter: f64) -> Sheet {
        let threads = self.threads(pitch);
        let [across, down, height] = squares(self.weave, &threads);
        let fine = squares(self.weave, &self.threads(0.0));
        // Uneven threads are steeper on average: what rises with the square of a thickness.
        let uneven = 1.0
            + 3.0 * (self.warp.vary.powi(2) + self.weft.vary.powi(2) + 2.0 * self.tight.powi(2));
        let bare = 1.0 - self.nap.map_or(0.0, |nap| nap.cover);
        let mut slope = 0.5 * (fine[0] + fine[1]) * uneven * bare * bare;
        let mut shown = 0.5 * (across + down) * uneven * bare * bare;
        for square in [&mut slope, &mut shown] {
            *square += self.pucker * self.pucker;
            // Every pixel is finer than a wrinkle.
            let wrinkles = WRINKLE_SHEEN * self.wrinkles;
            *square += wrinkles * wrinkles * WRINKLE_SLOPES[usize::from(self.nap.is_some())];
        }
        let mut coats = self.coat.powi(2) * height * bare * bare
            + self.bands.iter().map(|band| band * band).sum::<f64>();
        for (own, thread) in [self.warp, self.weft].iter().zip(&threads) {
            coats += (own.tone * bare * f64::from(thread.mean * thread.fade)).powi(2);
        }
        let mut params = Params {
            threads,
            repeat: self.weave.repeat,
            step: self.weave.step,
            over: self.weave.over,
            pitch: pitch as f32,
            stretch: STRETCH as f32,
            wander: self.wander as f32,
            strain: self.strain as f32,
            roam: self.roam as f32,
            pucker: self.pucker as f32,
            tight: self.tight as f32,
            shade: shading(
                false,
                scatter,
                0.3 * self.warp.spacing.max(self.weft.spacing),
            ) as f32,
            coat: self.coat as f32,
            gap: self.gap as f32,
            bands: self.bands.map(|band| band as f32),
            open: self.open.unwrap_or(0.0) as f32,
            wrinkles: self.wrinkles as f32,
            ..Params::zeroed()
        };
        if let Some(knots) = self.knots {
            params.knots = KNOTS as f32;
            params.knot_chance = (knots.density * KNOTS * KNOTS / 100.0) as f32;
            params.knot = knots.width as f32;
            params.knot_height = (knots.height / 1000.0) as f32;
            params.knot_coat = knots.coat as f32;
        }
        if let Some(nap) = self.nap {
            let width = NAP_WIDTH / nap.length;
            let seen = width.hypot(0.2887 * pitch / nap.length);
            // Longer ones also reach further, so this many cover as much.
            // Where they can't be told apart, half of them look the same if they are stronger.
            let few = (0.12 / pitch).clamp(0.5, 1.0);
            let fibres = (few * nap.dense * NAP_FIBRES * nap.length).round().max(1.0);
            // Where a pixel is far wider than a fibre, there is nothing left to see.
            let fade = ((width / seen - 0.07) / 0.1).clamp(0.0, 1.0);
            let high = width / seen * fade;
            // Integrals along and across the profile of a fibre, as in mill.rs.
            let along = 0.8127 * fibres * NAP_SHARE * NAP_HEIGHTS;
            let square = along * width * PI.sqrt();
            let lean = nap.height / square.sqrt() / 1000.0 / nap.length;
            let steep = lean * lean * along * PI.sqrt() / 4.0;
            slope += steep / width;
            shown += steep / seen * high * high;
            if high > 0.0 {
                params.fibres = fibres as u32;
                params.nap = nap.length as f32;
                params.curl = nap.curl as f32;
                params.crimp = (TIGHTEST * nap.ringlets) as f32;
                params.ringlets = nap.ringlets as f32;
                params.nap_width = seen as f32;
                params.nap_height = (lean * high) as f32;
                params.nap_shade = shading(false, 0.3 * scatter, NAP_WIDTH) as f32;
                params.nap_light = (NAP_LIGHT * nap.cover * high / square.sqrt()) as f32;
                let stain = self.detail.map_or(0.0, |detail| detail.fibre_stain);
                params.nap_stain = (stain * high / square.sqrt()) as f32;
                params.nap_level =
                    (fibres * NAP_SHARE * 16.0 / 15.0 * seen * (2.0 * PI).sqrt()) as f32;
            }
            for (i, (size, square)) in CLOUDS.iter().zip(CLOUD_SQUARES).enumerate() {
                // What a pixel shows of them.
                let kept = nap.clouds * (-2.5 * (pitch / size).powi(2)).exp();
                params.clouds[i] = kept as f32;
                coats += kept * kept * square;
            }
            params.locks = (LOCKS * nap.cover) as f32;
            params.nap_cover = nap.cover as f32;
            params.nap_spread = nap.tangle as f32;
        }
        if let Some(detail) = self.detail {
            let reach = REACH * self.warp.spacing.min(self.weft.spacing);
            let level = relief(self.weave, &threads, 0.0)
                .iter()
                .zip(relief(self.weave, &threads, -reach * FRAC_1_SQRT_2))
                .map(|(here, before)| {
                    let lost = detail.deep * self.hole(here[3])
                        + detail.cast * (before[2] - here[2]).max(0.0);
                    lost / (1.0 + lost / DARKEST)
                })
                .sum::<f64>()
                / (relief(self.weave, &threads, 0.0).len() as f64);
            // What a pixel shows of fibres that are about as wide.
            let kept = (-1.2 * (pitch / FIBRE).powi(2)).exp();
            params.deep = detail.deep as f32;
            params.cast = detail.cast as f32;
            params.level = level as f32;
            params.reach = reach as f32;
            params.fibre = (detail.fibre * kept) as f32;
            params.fibre_light = (detail.fibre_light * kept) as f32;
            params.stain = detail.stain as f32;
            if self.nap.is_none() {
                params.fibre_stain = (detail.fibre_stain * kept) as f32;
            }
            params.fleck_chance = (detail.flecks * FLECKS * FLECKS / 100.0) as f32;
            for own in [self.warp, self.weft] {
                // Half of each thread shows, and the ridge has this mean square.
                let ridge = 0.5 * own.width * PI.sqrt();
                let lean = detail.fibre * own.height / 1000.0 / FIBRE;
                let steep = 0.5 * lean * lean * ridge * STREAKS * (1.0 + TWIST * TWIST);
                slope += steep;
                shown += steep * kept * kept;
            }
        }
        params.coat_mean = (0.5 * coats) as f32;
        Sheet {
            recipe: Recipe::Cloth(params),
            slope,
            shown,
            uneven: 0.0,
        }
    }
}
