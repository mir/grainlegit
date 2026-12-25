//! What a finished picture is printed on: how paper turns the scan's tones into its own.
//!
//! `darkroom` simulates the papers. The tone curves here are how film model 2 and earlier printed,
//! and how the controls of the print still change a scan without paper: a curve for each channel
//! from the black of the paper to its white.

use crate::iron::Process;
use crate::mill::{Make, Pattern};
use crate::settings::Settings;

/// Nodes of the table that turns an sRGB code value of the scan into one of the print.
pub const NODES: usize = 256;

/// What the picture on a paper is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Image {
    Dyes,
    /// Silver, or platinum. Warmer the more its density rises towards blue light.
    Silver {
        warmth: f64,
    },
    PrussianBlue,
}

#[derive(Clone, Copy)]
pub struct Paper {
    pub id: &'static str,
    pub name: &'static str,
    /// The deepest black and the bare paper, as sRGB code values.
    black_code: [f64; 3],
    pub(crate) white: [f64; 3],
    /// Steepness of the S-curve between them. Zero is a straight line.
    contrast: f64,
    /// Zero for black-and-white papers.
    saturation: f64,

    // From here on for `darkroom`.
    pub(crate) image: Image,
    /// The chemistry of a paper that is coated with iron, since film model 4.
    pub(crate) process: Option<Process>,
    /// Whether gelatin holds the image above the paper, or it lies in the fibres.
    pub(crate) coated: bool,
    /// Density of the deepest black above the base, without the light from the surface.
    pub(crate) black: f64,
    /// Contrast of the film and the paper's grade together, relative to the paper's own curve.
    pub(crate) grade: f64,
    /// Light from a middle grey.
    pub(crate) grey: f64,
    /// Distance of the layers from their mean. Couplers raise it, silver left in the paper lowers it.
    pub(crate) purity: f64,
    /// RMS slope of the surface with its texture.
    pub(crate) roughness: f64,
    /// Bumps of the texture per millimetre, and their RMS slope.
    pub(crate) cells: f64,
    pub(crate) slope: f64,
    /// How far light spreads in the base, in micrometres.
    pub(crate) scatter: f64,
    /// RMS density of a black of density 1 through a 48 µm hole.
    pub(crate) granularity: f64,
    /// Since film model 6, in place of `cells` and `slope`.
    pub(crate) make: Make,
}

const fn pattern(spacing: f64, height: f64) -> Pattern {
    Pattern { spacing, height }
}

/// The papers to choose from. Settings hold the place in this list plus one, so only append.
/// The tones, tints and surfaces were chosen by eye and are not measurements of real papers.
pub static PAPERS: [Paper; 10] = [
    Paper {
        id: "soft",
        name: "Soft",
        black_code: [26.0, 26.0, 27.0],
        white: [239.0, 238.0, 235.0],
        contrast: 2.0,
        saturation: 0.96,
        image: Image::Dyes,
        process: None,
        coated: true,
        black: 2.31,
        grade: 0.6,
        grey: 0.235,
        purity: 0.93,
        roughness: 0.19,
        cells: 2.5,
        slope: 0.03,
        scatter: 14.0,
        granularity: 0.008,
        make: Make::Plastic(pattern(0.28, 4.0)),
    },
    Paper {
        id: "warm",
        name: "Warm",
        black_code: [33.0, 27.0, 23.0],
        white: [246.0, 236.0, 217.0],
        contrast: 2.0,
        saturation: 0.94,
        image: Image::Dyes,
        process: None,
        coated: true,
        black: 2.26,
        grade: 0.6,
        grey: 0.24,
        purity: 0.93,
        roughness: 0.2,
        cells: 2.0,
        slope: 0.035,
        scatter: 14.0,
        granularity: 0.008,
        make: Make::Plastic(pattern(0.36, 5.0)),
    },
    Paper {
        id: "gloss",
        name: "Gloss",
        black_code: [12.0, 12.0, 14.0],
        white: [250.0, 250.0, 249.0],
        contrast: 3.6,
        saturation: 1.06,
        image: Image::Dyes,
        process: None,
        coated: true,
        black: 2.7,
        grade: 0.77,
        grey: 0.245,
        purity: 0.98,
        roughness: 0.05,
        cells: 0.3,
        slope: 0.006,
        scatter: 14.0,
        granularity: 0.008,
        make: Make::Plastic(pattern(1.2, 0.5)),
    },
    Paper {
        id: "matte",
        name: "Matte",
        black_code: [48.0, 46.0, 47.0],
        white: [228.0, 225.0, 219.0],
        contrast: 1.2,
        saturation: 0.84,
        image: Image::Dyes,
        process: None,
        coated: true,
        black: 1.83,
        grade: 0.56,
        grey: 0.25,
        purity: 0.86,
        roughness: 0.24,
        cells: 6.0,
        slope: 0.06,
        scatter: 25.0,
        granularity: 0.01,
        make: Make::Plastic(pattern(0.13, 2.5)),
    },
    Paper {
        id: "cinema",
        name: "Cinema",
        black_code: [17.0, 24.0, 28.0],
        white: [246.0, 237.0, 220.0],
        contrast: 3.2,
        saturation: 0.92,
        image: Image::Dyes,
        process: None,
        coated: true,
        black: 2.4,
        grade: 0.73,
        grey: 0.225,
        purity: 0.88,
        roughness: 0.185,
        cells: 2.5,
        slope: 0.025,
        scatter: 14.0,
        granularity: 0.008,
        make: Make::Plastic(pattern(0.28, 3.4)),
    },
    Paper {
        id: "silver",
        name: "Silver",
        black_code: [17.0, 18.0, 20.0],
        white: [240.0, 240.0, 236.0],
        contrast: 4.6,
        saturation: 0.42,
        image: Image::Dyes,
        process: None,
        coated: true,
        black: 2.5,
        grade: 0.88,
        grey: 0.25,
        purity: 0.43,
        roughness: 0.17,
        cells: 2.5,
        slope: 0.025,
        scatter: 14.0,
        granularity: 0.012,
        make: Make::Plastic(pattern(0.24, 3.0)),
    },
    Paper {
        id: "fibre",
        name: "Fibre",
        black_code: [22.0, 22.0, 23.0],
        white: [242.0, 241.0, 237.0],
        contrast: 2.6,
        saturation: 0.0,
        image: Image::Silver { warmth: 0.05 },
        process: None,
        coated: true,
        black: 2.44,
        grade: 0.65,
        grey: 0.24,
        purity: 1.0,
        roughness: 0.185,
        cells: 0.9,
        slope: 0.025,
        scatter: 18.0,
        granularity: 0.015,
        make: Make::Baryta {
            ripple: pattern(0.9, 5.0),
            grain: pattern(0.14, 1.2),
        },
    },
    Paper {
        id: "warm-fibre",
        name: "Warm fibre",
        black_code: [32.0, 27.0, 22.0],
        white: [243.0, 234.0, 217.0],
        contrast: 2.4,
        saturation: 0.0,
        image: Image::Silver { warmth: 0.25 },
        process: None,
        coated: true,
        black: 2.26,
        grade: 0.58,
        grey: 0.23,
        purity: 1.0,
        roughness: 0.2,
        cells: 0.9,
        slope: 0.03,
        scatter: 18.0,
        granularity: 0.015,
        make: Make::Baryta {
            ripple: pattern(1.1, 7.0),
            grain: pattern(0.16, 1.7),
        },
    },
    Paper {
        id: "platinum",
        name: "Platinum",
        black_code: [55.0, 48.0, 43.0],
        white: [231.0, 223.0, 208.0],
        contrast: 1.6,
        saturation: 0.0,
        image: Image::Silver { warmth: 0.3 },
        process: Some(Process::Metal),
        coated: false,
        black: 1.78,
        grade: 0.56,
        grey: 0.235,
        purity: 1.0,
        roughness: 0.24,
        cells: 1.3,
        slope: 0.035,
        scatter: 60.0,
        granularity: 0.03,
        make: Make::Rag {
            felt: pattern(0.8, 8.0),
            press: 0.6,
        },
    },
    Paper {
        id: "cyanotype",
        name: "Cyanotype",
        black_code: [13.0, 42.0, 80.0],
        white: [237.0, 238.0, 228.0],
        contrast: 2.6,
        saturation: 0.0,
        image: Image::PrussianBlue,
        process: Some(Process::Cyanotype),
        coated: false,
        black: 1.8,
        grade: 0.65,
        grey: 0.25,
        purity: 1.0,
        roughness: 0.24,
        cells: 1.1,
        slope: 0.035,
        scatter: 60.0,
        granularity: 0.03,
        make: Make::Rag {
            felt: pattern(1.0, 12.0),
            press: 0.45,
        },
    },
];

impl Paper {
    /// The paper as film model 5 prints on it.
    pub(crate) fn measured(self) -> Self {
        match (self.image, self.process) {
            // Its silver comes on top of the dyes of an ordinary paper, with `paper_silver`.
            (Image::Dyes, _) if self.id == "silver" => Self {
                black: 2.31,
                grade: 0.61,
                purity: 0.93,
                ..self
            },
            // Ilford's data sheet for Multigrade FB Classic has this black. The grade is that of a
            // normal negative, which has just the range of light that paper of grade 2 is made
            // for: 0.94, over 1.41 from the black of the scene to its white. The rest of the
            // contrast is that of the paper.
            (Image::Silver { .. }, None) => Self {
                black: 2.1,
                grade: 0.67,
                ..self
            },
            _ => self,
        }
    }
}

/// Where the S-curve is steepest: a little below middle grey, which is 0.46.
const PIVOT: f64 = 0.44;

/// How the scan becomes a print.
pub struct Print {
    /// Applied before the curves, to the distance of the code values from their luma.
    pub saturation: f32,
    pub curves: Vec<[f32; 4]>,
}

/// Returns None if the scan stays as it is.
pub fn print(settings: &Settings) -> Option<Print> {
    if !settings.prints() {
        return None;
    }
    let paper = settings
        .paper
        .checked_sub(1)
        .and_then(|index| PAPERS.get(index as usize));
    let strength = if paper.is_some() {
        settings.paper_strength.max(0.0)
    } else {
        0.0
    };
    let toward = |neutral: f64, target: f64| neutral + (target - neutral) * strength;
    let part =
        |value: fn(&Paper) -> f64, neutral: f64| toward(neutral, paper.map_or(neutral, value));
    let contrast = part(|paper| paper.contrast, 0.0);
    let saturation = part(|paper| paper.saturation, 1.0).max(0.0);
    let tone = settings.paper_tone.clamp(-1.0, 1.0);
    let ends: [[f64; 2]; 3] = std::array::from_fn(|channel| {
        let black = paper.map_or(0.0, |paper| toward(0.0, paper.black_code[channel] / 255.0));
        let white = paper.map_or(1.0, |paper| toward(1.0, paper.white[channel] / 255.0));
        let fade = settings.paper_black.clamp(-1.0, 1.0);
        let black = if fade < 0.0 {
            black * (1.0 + fade)
        } else {
            black + 0.14 * fade
        };
        // A warm paper reflects less blue, and a cold one less red.
        let tint = match channel {
            0 => 0.07 * (-tone).max(0.0),
            1 => 0.02 * tone.abs(),
            _ => 0.10 * tone.max(0.0),
        };
        [black, white * (1.0 - tint)]
    });
    let curves = (0..NODES)
        .map(|node| {
            let code = node as f64 / (NODES - 1) as f64;
            let level = adjust(sigmoid(code, contrast), settings);
            let mut result = [0.0; 4];
            for (channel, [black, white]) in ends.into_iter().enumerate() {
                let lean = [-0.22, 0.0, 0.22][channel] * tone;
                let value = black + (white - black) * level.powf(lean.exp2());
                result[channel] = value.clamp(0.0, 1.0) as f32;
            }
            result
        })
        .collect();
    Some(Print {
        saturation: saturation as f32,
        curves,
    })
}

/// An S-curve from 0 to 1 that is steepest at the pivot.
fn sigmoid(at: f64, contrast: f64) -> f64 {
    if contrast < 1e-3 {
        return at;
    }
    let curve = |at: f64| (contrast * (at - PIVOT)).tanh();
    let [low, high] = [curve(0.0), curve(1.0)];
    (curve(at) - low) / (high - low)
}

/// The Contrast and Brightness controls, which keep the black and the white of the paper.
fn adjust(level: f64, settings: &Settings) -> f64 {
    let contrast = settings.paper_contrast.clamp(-1.0, 1.0);
    let level = if contrast > 0.0 {
        level + (sigmoid(level, 3.2) - level) * contrast
    } else {
        level + (PIVOT - level) * 0.5 * -contrast
    };
    let brightness = settings.paper_brightness.clamp(-1.0, 1.0);
    level.clamp(0.0, 1.0).powf((-brightness).exp2())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_print_keeps_the_order_of_tones() {
        for paper in 0..=PAPERS.len() as u32 {
            for strength in [0.5, 1.0, 1.5] {
                for turn in 0..81 {
                    let [a, b, c, d] = [1, 3, 9, 27].map(|place| f64::from(turn / place % 3 - 1));
                    let settings = Settings {
                        paper,
                        paper_strength: strength,
                        paper_contrast: a,
                        paper_brightness: b,
                        paper_black: c,
                        paper_tone: d,
                        ..Settings::default()
                    };
                    let Some(print) = print(&settings) else {
                        continue;
                    };
                    for pair in print.curves.windows(2) {
                        assert!((0..3).all(|c| pair[1][c] >= pair[0][c]), "{settings:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_print_runs_from_the_black_to_the_white_of_its_paper() {
        for (index, paper) in PAPERS.iter().enumerate() {
            let settings = Settings {
                paper: index as u32 + 1,
                ..Settings::default()
            };
            let curves = print(&settings).unwrap().curves;
            for channel in 0..3 {
                let ends = [curves[0], curves[NODES - 1]].map(|c| 255.0 * f64::from(c[channel]));
                assert!(
                    (ends[0] - paper.black_code[channel]).abs() < 0.01,
                    "{}",
                    paper.id
                );
                assert!(
                    (ends[1] - paper.white[channel]).abs() < 0.01,
                    "{}",
                    paper.id
                );
            }
        }
    }

    #[test]
    fn without_paper_or_changes_there_is_no_print() {
        assert!(print(&Settings::default()).is_none());
        let unused = Settings {
            paper: 1,
            paper_strength: 0.0,
            ..Settings::default()
        };
        assert!(print(&unused).is_none());
    }
}
