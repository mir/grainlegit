//! The papers that a picture can be printed on, which `darkroom` simulates.
//!
//! A scan without paper has the controls of a print too. There they are tone curves, which are here.

use crate::cloth::{Cloth, Detail, Knots, Nap, PLAIN, TWILL, Threads};
use crate::lamp::{self, Material};
use crate::mill::{Make, Pattern};
use crate::settings::Printing;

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
}

#[derive(Clone, Copy)]
pub struct Paper {
    pub id: &'static str,
    pub name: &'static str,
    /// The bare paper, as sRGB code values.
    pub(crate) white: [f64; 3],
    pub(crate) image: Image,
    /// Whether the image is made with iron, whose chemistry is simulated.
    pub(crate) iron: bool,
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
    /// How far light spreads in the base, in micrometres.
    pub(crate) scatter: f64,
    /// RMS density of a black of density 1 through a 48 µm hole.
    pub(crate) granularity: f64,
    pub(crate) make: Make,
    /// How it looks beside a lamp.
    pub(crate) material: Material,
    /// How much of the lamp it mirrors, next to an even surface. Loose fibres shade each other.
    pub(crate) shine: f64,
}

const fn pattern(spacing: f64, height: f64) -> Pattern {
    Pattern { spacing, height }
}

/// The papers to choose from. Printing hold the place in this list plus one, and saved edits
/// the id.
/// The tones, tints and surfaces were chosen by eye and are not measurements of real papers.
pub static PAPERS: [Paper; 8] = [
    Paper {
        id: "gloss",
        material: lamp::GLOSS,
        name: "Gloss",
        white: [250.0, 250.0, 249.0],
        image: Image::Dyes,
        iron: false,
        coated: true,
        black: 2.7,
        grade: 0.77,
        grey: 0.245,
        purity: 0.98,
        roughness: 0.05,
        scatter: 14.0,
        granularity: 0.008,
        make: Make::Plastic(pattern(1.2, 0.5)),
        shine: 1.0,
    },
    Paper {
        id: "matte",
        material: lamp::MATTE,
        name: "Matte",
        white: [228.0, 225.0, 219.0],
        image: Image::Dyes,
        iron: false,
        coated: true,
        black: 1.83,
        grade: 0.56,
        grey: 0.25,
        purity: 0.86,
        roughness: 0.24,
        scatter: 25.0,
        granularity: 0.01,
        make: Make::Plastic(pattern(0.13, 2.5)),
        shine: 1.0,
    },
    Paper {
        id: "cinema",
        material: lamp::CINEMA,
        name: "Cinema",
        white: [246.0, 237.0, 220.0],
        image: Image::Dyes,
        iron: false,
        coated: true,
        black: 2.4,
        grade: 0.73,
        grey: 0.225,
        purity: 0.88,
        roughness: 0.185,
        scatter: 14.0,
        granularity: 0.008,
        make: Make::Plastic(pattern(0.28, 3.4)),
        shine: 1.0,
    },
    Paper {
        id: "fibre",
        material: lamp::FIBRE,
        name: "Fibre",
        white: [242.0, 241.0, 237.0],
        image: Image::Silver { warmth: 0.05 },
        iron: false,
        coated: true,
        // Ilford's data sheet for Multigrade FB Classic has this black. The grade is that of a normal
        // negative, which has just the range of light that paper of grade 2 is made for: 0.94, over
        // 1.41 from the black of the scene to its white. The rest of the contrast is the paper's.
        black: 2.1,
        grade: 0.67,
        grey: 0.24,
        purity: 1.0,
        roughness: 0.185,
        scatter: 18.0,
        granularity: 0.015,
        make: Make::Baryta {
            ripple: pattern(0.9, 5.0),
            grain: pattern(0.14, 1.2),
        },
        shine: 1.0,
    },
    Paper {
        id: "platinum",
        material: lamp::PLATINUM,
        name: "Platinum",
        white: [231.0, 223.0, 208.0],
        image: Image::Silver { warmth: 0.3 },
        iron: true,
        coated: false,
        black: 1.78,
        grade: 0.56,
        grey: 0.235,
        purity: 1.0,
        roughness: 0.24,
        scatter: 60.0,
        granularity: 0.03,
        make: Make::Rag {
            felt: pattern(0.8, 8.0),
            press: 0.6,
        },
        shine: 1.0,
    },
    Paper {
        id: "cotton",
        material: lamp::COTTON,
        name: "Cotton",
        white: [241.0, 240.0, 236.0],
        image: Image::Dyes,
        iron: false,
        coated: false,
        black: 1.85,
        grade: 0.57,
        grey: 0.245,
        purity: 0.9,
        roughness: 0.32,
        scatter: 60.0,
        granularity: 0.0,
        make: Make::Cloth(Cloth {
            weave: PLAIN,
            edge: 0.28,
            warp: Threads {
                spacing: 0.21,
                width: 0.31,
                height: 20.0,
                vary: 0.065,
                tone: 0.05,
                slubs: 0.0,
                slub: 0.0,
            },
            weft: Threads {
                spacing: 0.4,
                width: 0.31,
                height: 34.0,
                vary: 0.065,
                tone: 0.05,
                slubs: 0.0,
                slub: 0.0,
            },
            slub_length: 0.12,
            wander: 0.16,
            strain: 0.035,
            roam: 0.03,
            tight: 0.07,
            pucker: 0.0105,
            wrinkles: 1.1,
            counted: 0.004061974443231176,
            coat: 0.1,
            gap: 0.05,
            open: None,
            bands: [0.006, 0.009],
            knots: Some(Knots {
                density: 0.6,
                width: 0.11,
                height: 25.0,
                coat: -0.25,
            }),
            nap: None,
            detail: Some(Detail {
                wick: 0.07,
                fibre: 0.015,
                fibre_light: 0.04,
                fibre_stain: 0.02,
                stain: 0.008,
                flecks: 0.0,
                deep: 1.1,
                cast: 0.08,
            }),
        }),
        shine: 0.4,
    },
    Paper {
        id: "linen",
        material: lamp::LINEN,
        name: "Linen",
        white: [231.0, 225.0, 211.0],
        image: Image::Dyes,
        iron: false,
        coated: false,
        black: 1.8,
        grade: 0.56,
        grey: 0.24,
        purity: 0.88,
        roughness: 0.36,
        scatter: 60.0,
        granularity: 0.0,
        make: Make::Cloth(Cloth {
            weave: PLAIN,
            edge: 0.34,
            warp: Threads {
                spacing: 0.4,
                width: 0.322,
                height: 30.0,
                vary: 0.075,
                tone: 0.1,
                slubs: 4.0,
                slub: 0.6,
            },
            weft: Threads {
                spacing: 0.44,
                width: 0.322,
                height: 34.0,
                vary: 0.075,
                tone: 0.1,
                slubs: 4.0,
                slub: 0.6,
            },
            slub_length: 0.05,
            wander: 0.18,
            strain: 0.03,
            roam: 0.045,
            tight: 0.08,
            pucker: 0.012,
            wrinkles: 1.1,
            counted: 0.00383441562630277,
            coat: 0.12,
            gap: 0.12,
            open: Some(0.42),
            bands: [0.008, 0.012],
            knots: None,
            nap: None,
            detail: Some(Detail {
                wick: 0.12,
                fibre: 0.022,
                fibre_light: 0.05,
                fibre_stain: 0.045,
                stain: 0.026,
                flecks: 2.0,
                deep: 3.6,
                cast: 0.15,
            }),
        }),
        shine: 0.4,
    },
    Paper {
        id: "wool",
        material: lamp::WOOL,
        name: "Wool",
        white: [232.0, 225.0, 211.0],
        image: Image::Dyes,
        iron: false,
        coated: false,
        black: 1.75,
        grade: 0.55,
        grey: 0.24,
        purity: 0.88,
        roughness: 0.36,
        scatter: 110.0,
        granularity: 0.0,
        make: Make::Cloth(Cloth {
            weave: TWILL,
            edge: 0.55,
            warp: Threads {
                spacing: 0.44,
                width: 0.42,
                height: 80.0,
                vary: 0.1,
                tone: 0.08,
                slubs: 0.0,
                slub: 0.0,
            },
            weft: Threads {
                spacing: 0.6,
                width: 0.42,
                height: 80.0,
                vary: 0.1,
                tone: 0.08,
                slubs: 0.0,
                slub: 0.0,
            },
            slub_length: 0.12,
            wander: 0.18,
            strain: 0.0375,
            roam: 0.075,
            tight: 0.1,
            pucker: 0.012,
            wrinkles: 1.4,
            counted: 0.004810802187358732,
            coat: 0.1,
            gap: 0.2,
            open: None,
            bands: [0.008, 0.01],
            knots: Some(Knots {
                density: 0.04,
                width: 0.4,
                height: 170.0,
                coat: 0.05,
            }),
            nap: Some(Nap {
                height: 4.0,
                cover: 0.95,
                length: 0.55,
                curl: 2.4,
                ringlets: 0.0,
                tangle: 2.4,
                dense: 2.6,
                clouds: 1.0,
            }),
            detail: Some(Detail {
                wick: 0.15,
                fibre: 0.0,
                fibre_light: 0.0,
                fibre_stain: 0.04,
                stain: 0.02,
                flecks: 0.0,
                deep: 0.0,
                cast: 0.0,
            }),
        }),
        shine: 0.3,
    },
];

/// Where the S-curve is steepest: a little below middle grey, which is 0.46.
const PIVOT: f64 = 0.44;

/// How the controls of a print change a scan without paper: a curve for each channel. None if it
/// stays as it is.
pub fn curves(settings: &Printing) -> Option<Vec<[f32; 4]>> {
    if settings.darkroom() || !settings.prints() {
        return None;
    }
    let tone = settings.paper_tone.clamp(-1.0, 1.0);
    let black = 0.14 * settings.paper_black.clamp(0.0, 1.0);
    let whites: [f64; 3] = std::array::from_fn(|channel| {
        // A warm paper reflects less blue, and a cold one less red.
        1.0 - match channel {
            0 => 0.07 * (-tone).max(0.0),
            1 => 0.02 * tone.abs(),
            _ => 0.10 * tone.max(0.0),
        }
    });
    let curves = (0..NODES).map(|node| {
        let level = adjust(node as f64 / (NODES - 1) as f64, settings);
        let mut result = [0.0; 4];
        for (channel, white) in whites.into_iter().enumerate() {
            let lean = [-0.22, 0.0, 0.22][channel] * tone;
            let value = black + (white - black) * level.powf(lean.exp2());
            result[channel] = value.clamp(0.0, 1.0) as f32;
        }
        result
    });
    Some(curves.collect())
}

/// An S-curve from 0 to 1 that is steepest at the pivot.
fn sigmoid(at: f64, contrast: f64) -> f64 {
    let curve = |at: f64| (contrast * (at - PIVOT)).tanh();
    let [low, high] = [curve(0.0), curve(1.0)];
    (curve(at) - low) / (high - low)
}

/// The Contrast and Brightness controls, which keep the black and the white.
fn adjust(level: f64, settings: &Printing) -> f64 {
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
        for turn in 0..81 {
            let [a, b, c, d] = [1, 3, 9, 27].map(|place| f64::from(turn / place % 3 - 1));
            let settings = Printing {
                paper_contrast: a,
                paper_brightness: b,
                paper_black: c,
                paper_tone: d,
                ..Printing::default()
            };
            let Some(curves) = curves(&settings) else {
                continue;
            };
            for pair in curves.windows(2) {
                assert!((0..3).all(|c| pair[1][c] >= pair[0][c]), "{settings:?}");
            }
        }
    }

    #[test]
    fn only_a_changed_scan_has_curves() {
        let toned = Printing {
            paper_tone: 0.5,
            ..Printing::default()
        };
        assert!(curves(&toned).is_some());
        assert!(curves(&Printing::default()).is_none());
        // The darkroom prints this one.
        assert!(curves(&Printing { paper: 1, ..toned }).is_none());
        let unused = Printing {
            paper: 1,
            paper_strength: 0.0,
            ..Printing::default()
        };
        assert!(curves(&unused).is_none());
    }
}
