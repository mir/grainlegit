//! How the paper of a print was made, as numbers for `mill.wgsl`. Since film model 6.
//!
//! Fibres settle on a wire, felt leaves its pattern in the wet sheet, and a press flattens what
//! stands out. A photographic paper is then coated: baryta or plastic fills the gaps between the
//! fibres, and the surface gets the pattern of a roller, or ripples while its gelatin dries. For a
//! print made with iron, a brush spreads the solution on the bare sheet instead.
//!
//! What is random there is random here. Each step adds fibres or bumps at random places, whose
//! shapes are simple enough that a pixel can have their mean and not a sample. What it can't show
//! of their slopes is known too, and counts as roughness.
//!
//! Fibres are as wide as those of cotton in *The Formation and Structure of Paper* (Fundamental
//! Research Symposium, 1961). RMS heights are within those that the Lens Media Lab
//! measured on 213 photographic papers (2026): 1.3 µm for the median smooth one, 3.2 µm for all,
//! and 8.5 µm for rough ones. Which paper gets which height, the spacings and the unevenness of a
//! brush are estimates.

use crate::cloth::{self, Cloth};
use crate::hide::{self, Hide};
use crate::iron::UNEVENNESS;
use crate::settings::Settings;
use bytemuck::{Pod, Zeroable};
use std::f64::consts::{LN_10, PI};

/// A pattern in the surface.
#[derive(Clone, Copy)]
pub struct Pattern {
    /// Millimetres from one bump to the next.
    pub spacing: f64,
    /// RMS height in micrometres.
    pub height: f64,
}

impl Pattern {
    /// As steep as before, but with larger or smaller bumps.
    fn sized(self, size: f64) -> Self {
        let size = size.clamp(0.25, 4.0);
        Self {
            spacing: size * self.spacing,
            height: size * self.height,
        }
    }

    fn raised(self, height: f64) -> Self {
        Self {
            height: height.max(0.0) * self.height,
            ..self
        }
    }
}

#[derive(Clone, Copy)]
pub enum Make {
    /// Paper between two sheets of plastic, one of which a roller patterns as it cools.
    Plastic(Pattern),
    /// Fibres under baryta, and gelatin that ripples as it dries in the air, over a finer grain.
    Baryta {
        ripple: Pattern,
        grain: Pattern,
    },
    /// Bare cotton paper, with the pattern of the felt. `press` is how far it was flattened.
    Rag {
        felt: Pattern,
        press: f64,
    },
    Cloth(Cloth),
    Hide(Hide),
}

/// RMS height of the fibres on top of a rag paper before the press, in micrometres.
const FIBRE_HEIGHT: f64 = 0.8;
/// Half the length of what shows of a fibre before it dips below others, in millimetres.
const FIBRE_REACH: f64 = 0.35;
/// A fibre of cotton is 20 µm wide. This is the deviation of a bell curve with that width.
const FIBRE_WIDTH: f64 = 0.0085;
/// Fibres in a square with that reach as its side.
const FIBRES: u32 = 9;
/// Mean square of their relative heights, which are spread evenly from 0.6 to 1.4.
const FIBRE_SPREAD: f64 = 1.0 + 0.64 / 12.0;

/// Shares of the unevenness of a coating by hand: along the fibres, in patches where the paper is
/// thirstier, and in strokes of the brush. The rest is too fine for any print to show. Estimates.
const ALONG_FIBRES: f64 = 0.06;
const IN_PATCHES: f64 = 0.006;
const IN_STROKES: f64 = 0.004;
/// Millimetres between patches, which are also clumps of fibres, and along and across the strokes.
const PATCH: f64 = 2.5;
const STROKE: [f64; 2] = [45.0, 1.6];
/// RMS of the light from thicker and thinner parts of a rag paper. An estimate.
const CLOUDS: f64 = 0.004;

/// Mean square of the bumps of the shader, and of their slope along each axis, with one bump per
/// cell: integrals of (1 - r²)³.
const BUMP_SQUARE: f64 = PI / 7.0;
const BUMP_SLOPE: f64 = 6.0 * PI / 10.0;
/// The same for the bumps of a roller, which are alike and partly level each other out. Measured
/// on the shader.
const ROLLER_SQUARE: f64 = 0.2241;
const ROLLER_SLOPE: f64 = 1.3828;
/// Deviation of a bell curve that is like a bump, in cells.
const BUMP_WIDTH: f64 = 0.408;
/// Deviation of a square pixel, in pixels.
const PIXEL: f64 = 0.288_675;

// The order is shared with mill.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Bumps {
    cells: [f32; 2],
    slope: f32,
    unused: f32,
    shade: f32,
    coat: f32,
    cloud: f32,
    regular: f32,
    height: f32,
    padding: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Params {
    bumps: [Bumps; 4],
    cells: f32,
    width: f32,
    slope: f32,
    shade: f32,
    coat: f32,
    height: f32,
    level: f32,
    press: f32,
    coat_mean: f32,
    fibres: u32,
    origin: [u32; 2],
    seed: [u32; 2],
    unused: [u32; 2],
}

/// The numbers for the shader that makes a sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Recipe {
    Paper(Params),
    Cloth(cloth::Params),
    Hide(hide::Params),
}

impl Recipe {
    /// The part of the sheet at `origin`. Each seed has a sheet of its own.
    pub fn at(mut self, origin: [u32; 2], seed: [u32; 2]) -> Self {
        let (place, number) = match &mut self {
            Self::Paper(params) => (&mut params.origin, &mut params.seed),
            Self::Cloth(params) => (&mut params.origin, &mut params.seed),
            Self::Hide(params) => (&mut params.origin, &mut params.seed),
        };
        [*place, *number] = [origin, seed];
        self
    }
}

/// A sheet as a print shows it.
pub struct Sheet {
    pub recipe: Recipe,
    /// Mean square of its slope along each axis, and how much of that the pixels show.
    pub slope: f64,
    pub shown: f64,
    /// RMS of the unevenness of the coating that they show, as a logarithm to the base of ten.
    pub uneven: f64,
}

/// How far a sheet that is seen by light from its depth is shaded by a slope of its surface, if
/// that light spreads as far as `scatter` and the shape is as wide as `width`, in millimetres.
pub fn shading(coated: bool, scatter: f64, width: f64) -> f64 {
    // A matte surface under a lamp at 45° gets lighter by just its slope. In gelatin, the light falls
    // at 27.5° instead, whose tangent is 0.52, and less than half of what comes back has not
    // bounced inside, where it loses its direction.
    let surface = if coated { 0.25 } else { 1.0 };
    surface * (0.1 + 0.9 * (-0.5 * (scatter / width).powi(2)).exp())
}

/// Mean square of what the press leaves of a slope, over normally distributed heights.
fn left(press: f64) -> f64 {
    let [mut sum, mut weights] = [0.0; 2];
    for step in -30..=30 {
        let height = f64::from(step) / 10.0;
        let weight = (-0.5 * height * height).exp();
        let t = ((height + 1.5) / 3.0).clamp(0.0, 1.0);
        sum += weight * (1.0 - press * t * t * (3.0 - 2.0 * t)).powi(2);
        weights += weight;
    }
    sum / weights
}

/// A sheet with `pitch` millimetres to a pixel, whose base spreads light by `scatter` micrometres.
/// `coat` says whether a print is made by hand on it.
pub fn sheet(make: Make, pitch: f64, scatter: f64, coat: bool, settings: &Settings) -> Sheet {
    let scatter = scatter / 1000.0;
    match make {
        Make::Cloth(cloth) => return cloth.made(&settings.making).sheet(pitch, scatter),
        Make::Hide(hide) => return hide.made(&settings.making).sheet(pitch, scatter),
        _ => {}
    }
    let coated = !matches!(make, Make::Rag { .. });
    let mut params = Params::zeroed();
    let [mut slope, mut shown, mut uneven] = [0.0; 3];
    let making = &settings.making;
    let mut pattern = |pattern: Pattern, regular: bool, left: f64| {
        let [square, steep] = if regular {
            [ROLLER_SQUARE, ROLLER_SLOPE]
        } else {
            [BUMP_SQUARE, BUMP_SLOPE]
        };
        let kept = if regular {
            // Bumps that are alike level out sooner. Fitted to averages of the finest sheet.
            (-0.74 * (pitch / pattern.spacing).powi(2)).exp()
        } else {
            kept(pattern.spacing, pitch)
        };
        let lean = pattern.height / square.sqrt() / 1000.0 / pattern.spacing;
        slope += left * lean * lean * steep;
        shown += left * lean * lean * steep * kept * kept;
        Bumps {
            cells: [(pitch / pattern.spacing) as f32; 2],
            slope: (lean * kept * pattern.spacing / pitch) as f32,
            shade: shading(coated, scatter, BUMP_WIDTH * pattern.spacing) as f32,
            regular: f32::from(u8::from(regular)),
            ..Bumps::zeroed()
        }
    };

    match make {
        // Made above.
        Make::Cloth(_) | Make::Hide(_) => {}
        Make::Plastic(roller) => {
            params.bumps[1] = pattern(roller.sized(making.pattern), true, 1.0);
        }
        Make::Baryta { ripple, grain } => {
            let ripple = ripple.sized(making.ripple).raised(making.ripples);
            params.bumps[1] = pattern(ripple, false, 1.0);
            params.bumps[2] = pattern(grain.raised(making.tooth), false, 1.0);
        }
        Make::Rag { felt, press } => {
            let change = settings.paper_press.clamp(-1.0, 1.0);
            let press = if change > 0.0 {
                press * (1.0 - change)
            } else {
                press + (0.95 - press) * -change
            };
            // Hot plates also pack the whole sheet closer. Under a light press, the felt sinks in.
            let packed = 1.0 + 0.6 * change.min(0.0);
            // Together with a light press, deeper marks would be holes without any light.
            let rough = (making.marks.max(0.0) * (1.0 + change.max(0.0))).min(3.0);
            let felt = felt.sized(making.felt).raised(packed * rough);
            let fibre_height = FIBRE_HEIGHT * packed * making.fibres.max(0.0);
            let left = left(press);
            // Heights in units of all that goes into the press.
            let all = felt.height.hypot(fibre_height).max(1e-3);
            params.press = press as f32;
            params.bumps[0] = Bumps {
                height: (felt.height / all / BUMP_SQUARE.sqrt()) as f32,
                ..pattern(felt, false, left)
            };

            let width = FIBRE_WIDTH / FIBRE_REACH;
            let seen = width.hypot(PIXEL * pitch / FIBRE_REACH);
            // Where a pixel is far wider than a fibre, there is nothing left to see.
            let fade = ((width / seen - 0.16) / 0.12).clamp(0.0, 1.0);
            let high = width / seen * fade;
            // Integrals along and across the profile of a fibre.
            let along = 0.8127 * f64::from(FIBRES) * FIBRE_SPREAD;
            let square = along * width * PI.sqrt();
            let lean = fibre_height / square.sqrt() / 1000.0 / FIBRE_REACH;
            let steep = left * lean * lean * along * PI.sqrt() / 4.0;
            slope += steep / width;
            shown += steep / seen * high * high;
            if high > 0.0 {
                params.fibres = FIBRES;
                params.cells = (pitch / FIBRE_REACH) as f32;
                params.width = seen as f32;
                params.slope = (lean * high) as f32;
                params.shade = shading(false, scatter, FIBRE_WIDTH) as f32;
                params.level = (f64::from(FIBRES) * 16.0 / 15.0 * seen * (2.0 * PI).sqrt()) as f32;
                params.height = (fibre_height / all / square.sqrt() * high) as f32;
            }

            // Patches and strokes, after the press.
            let bumps = |spacing: [f64; 2]| Bumps {
                cells: spacing.map(|spacing| (pitch / spacing) as f32),
                ..Bumps::zeroed()
            };
            params.bumps[2] = Bumps {
                cloud: (CLOUDS / BUMP_SQUARE.sqrt() * kept(PATCH, pitch)) as f32,
                ..bumps([PATCH; 2])
            };
            if coat {
                let care = settings.paper_coating.clamp(0.0, 3.0);
                let amount = |share: f64| UNEVENNESS * share.sqrt();
                let along_fibres =
                    making.fibres.max(0.0) * amount(ALONG_FIBRES) * high / square.sqrt();
                let patches = care * amount(IN_PATCHES) * kept(PATCH, pitch);
                let strokes = care * amount(IN_STROKES) * kept(STROKE[1], pitch);
                params.coat = (LN_10 * along_fibres) as f32;
                params.bumps[2].coat = (LN_10 * patches / BUMP_SQUARE.sqrt()) as f32;
                params.bumps[3] = Bumps {
                    coat: (LN_10 * strokes / BUMP_SQUARE.sqrt()) as f32,
                    ..bumps(STROKE)
                };
                let fibres = along_fibres.powi(2) * along * seen * PI.sqrt();
                let square = fibres + patches * patches + strokes * strokes;
                params.coat_mean = (0.5 * square * LN_10 * LN_10) as f32;
                uneven = square.sqrt();
            }
        }
    }
    Sheet {
        recipe: Recipe::Paper(params),
        slope,
        shown,
        uneven,
    }
}

/// How much of the height of a pattern is left in the mean over a pixel.
fn kept(spacing: f64, pitch: f64) -> f64 {
    let width = BUMP_WIDTH * spacing;
    width * width / (width * width + (PIXEL * pitch).powi(2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paper::PAPERS;

    fn rag(change: impl Fn(&mut Settings)) -> Sheet {
        let mut settings = Settings::default();
        change(&mut settings);
        let paper = PAPERS.iter().find(|paper| paper.id == "platinum").unwrap();
        sheet(paper.make, 0.06, paper.scatter, true, &settings)
    }

    #[test]
    fn a_press_smooths_a_sheet() {
        let slope = |press: f64| rag(|settings| settings.paper_press = press).slope;
        assert!(slope(-1.0) < 0.5 * slope(0.0) && slope(1.0) > 1.5 * slope(0.0));
    }

    #[test]
    fn careless_brushing_shows_but_fibres_always_do() {
        let uneven = |coating: f64| rag(|settings| settings.paper_coating = coating).uneven;
        assert!(0.0 < uneven(0.0) && uneven(0.0) < uneven(1.0) && uneven(1.0) < uneven(3.0));
        // The colours have to hide the rest.
        assert!(uneven(3.0) < UNEVENNESS);
    }

    #[test]
    fn what_a_pixel_cannot_show_is_never_more_than_there_is() {
        for paper in &PAPERS {
            let mut last = f64::MAX;
            for pitch in [0.005, 0.02, 0.08, 0.3, 1.0] {
                let settings = Settings::default();
                let sheet = sheet(paper.make, pitch, paper.scatter, !paper.coated, &settings);
                assert!(
                    sheet.shown <= sheet.slope && sheet.shown <= last,
                    "{}",
                    paper.id
                );
                last = sheet.shown;
            }
        }
    }
}
