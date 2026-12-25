//! What a finished picture is printed on: how paper turns the scan's tones into its own.
//!
//! A scan runs from pure black to pure white. Paper does not: its deepest black still reflects some
//! light, its white is not a lamp, and both have a tint. This is a tone curve for each channel, so it
//! costs next to nothing and follows a slider. The simulated print of `print_medium` instead
//! grows the grain of a second emulsion.

use crate::settings::Settings;

/// Nodes of the table that turns an sRGB code value of the scan into one of the print.
pub const NODES: usize = 256;

pub struct Paper {
    pub id: &'static str,
    pub name: &'static str,
    /// The deepest black and the bare paper, as sRGB code values.
    black: [f64; 3],
    white: [f64; 3],
    /// Steepness of the S-curve between them. Zero is a straight line.
    contrast: f64,
    /// Zero for black-and-white papers.
    saturation: f64,
}

const fn paper(
    id: &'static str,
    name: &'static str,
    black: [f64; 3],
    white: [f64; 3],
    contrast: f64,
    saturation: f64,
) -> Paper {
    Paper {
        id,
        name,
        black,
        white,
        contrast,
        saturation,
    }
}

/// The papers to choose from. Settings hold the place in this list plus one, so only append.
/// The numbers were chosen by eye and are not measurements of real papers.
pub static PAPERS: [Paper; 10] = [
    paper(
        "soft",
        "Soft",
        [26., 26., 27.],
        [239., 238., 235.],
        2.0,
        0.96,
    ),
    paper(
        "warm",
        "Warm",
        [33., 27., 23.],
        [246., 236., 217.],
        2.0,
        0.94,
    ),
    paper(
        "gloss",
        "Gloss",
        [12., 12., 14.],
        [250., 250., 249.],
        3.6,
        1.06,
    ),
    paper(
        "matte",
        "Matte",
        [48., 46., 47.],
        [228., 225., 219.],
        1.2,
        0.84,
    ),
    paper(
        "cinema",
        "Cinema",
        [17., 24., 28.],
        [246., 237., 220.],
        3.2,
        0.92,
    ),
    paper(
        "silver",
        "Silver",
        [17., 18., 20.],
        [240., 240., 236.],
        4.6,
        0.42,
    ),
    paper(
        "fibre",
        "Fibre",
        [22., 22., 23.],
        [242., 241., 237.],
        2.6,
        0.0,
    ),
    paper(
        "warm-fibre",
        "Warm fibre",
        [32., 27., 22.],
        [243., 234., 217.],
        2.4,
        0.0,
    ),
    paper(
        "platinum",
        "Platinum",
        [55., 48., 43.],
        [231., 223., 208.],
        1.6,
        0.0,
    ),
    paper(
        "cyanotype",
        "Cyanotype",
        [13., 42., 80.],
        [237., 238., 228.],
        2.6,
        0.0,
    ),
];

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
        let black = paper.map_or(0.0, |paper| toward(0.0, paper.black[channel] / 255.0));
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
                    (ends[0] - paper.black[channel]).abs() < 0.01,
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
