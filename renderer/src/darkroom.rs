//! The physics of a print, as tables for `print.wgsl`.
//!
//! The light of an enlarger passes the negative and exposes the three layers of a paper. Each
//! layer develops dye, or silver, along a characteristic curve. The print is then seen by light
//! that passes the dye, scatters in the white base, and passes the dye again on its way out.
//!
//! The curve, dyes and sensitivities are read off the charts for Kodak Portra Endura (publication
//! E-4021). The grade, black, roughness, scatter and texture of each paper are estimates.
//!
//! Since film model 5, silver papers follow the grades of Ilford Multigrade FB Classic instead, and
//! colour papers can keep their silver.
//!
//! Since film model 6, [crate::mill] makes the sheets, and [crate::enlarger] has the spectra of the
//! film and a curve for each layer of colour paper.
//!
//! Platinum and cyanotype have no layers and no such curve. Since film model 4, [crate::iron] has
//! their chemistry, and the three layers of the tables hold the substances of the image instead.

use crate::emulsion;
use crate::enlarger;
use crate::iron::{self, HUMIDITY, Process, Response, Sheet};
use crate::mill::{self, Make};
use crate::paper::{Image, PAPERS, Paper};
use crate::settings::Settings;
use bytemuck::{Pod, Zeroable};
use std::f64::consts::{FRAC_PI_2, LN_10};
use std::sync::LazyLock;

/// Nodes of the paper's characteristic curves, and the log exposure that they cover.
pub const CURVE_NODES: usize = 512;
const CURVE_SPAN: [f64; 2] = [-0.5, 3.5];
/// Nodes along each side of [dyes], and the density at the last one.
pub const DYE_NODES: usize = 25;
const DYE_SPAN: f64 = 3.2;
/// The same for [iron_dyes]. Between the fibres, even much of an image lets some light through.
const IRON_SPAN: f64 = 4.2;

/// Linear light at which the toe of a film begins, with the flare of a camera.
const FILM_TOE: f64 = 0.04;
const GREY: f64 = 0.18;
/// Refractive index of gelatin.
const GELATIN: f64 = 1.53;
/// Light that an even surface mirrors when seen from straight above.
const MIRRORED: f64 = 0.04;
/// How bright the room is in that mirror, relative to the lamp over the print.
const ROOM: f64 = 0.06;
/// How widely the room around the lamp is lit, as the square of the slope that mirrors it.
const GLOW: f64 = 0.08;
/// Slope at which a surface mirrors a lamp at 45° to an eye straight above it: tan 22.5°.
const GLINT: f64 = 0.414_213_562;
/// Blur of the enlarger's lens and the paper's emulsion, in micrometres on the paper. A good lens
/// keeps about half of the contrast at 13 cycles/mm.
const EXPOSURE_SPREAD: f64 = 14.0;
/// Blurs below this many pixels do not show.
const LEAST_BLUR: f64 = 0.3;
/// How much of the way to the middle of its thread ink evens out. An estimate.
const SOAK: f64 = 0.6;
/// RMS slope of the shader's noise, per cell and unit of height.
const NOISE_SLOPE: f64 = 0.864;

/// Wavelengths of the spectra: 400 to 700 nm.
const BANDS: usize = 31;
type Spectrum = [f64; BANDS];

pub fn wavelength(band: usize) -> f64 {
    400.0 + 10.0 * band as f64
}

/// Spectral density of the cyan, magenta and yellow dye.
const DYES: [Spectrum; 3] = [
    [
        0.12, 0.11, 0.098, 0.082, 0.064, 0.05, 0.042, 0.037, 0.034, 0.034, 0.037, 0.045, 0.055,
        0.073, 0.10, 0.15, 0.21, 0.30, 0.41, 0.53, 0.67, 0.82, 0.94, 1.0, 0.98, 0.90, 0.79, 0.66,
        0.52, 0.38, 0.27,
    ],
    [
        0.045, 0.047, 0.05, 0.052, 0.057, 0.068, 0.09, 0.13, 0.19, 0.28, 0.39, 0.53, 0.68, 0.82,
        0.94, 1.0, 0.94, 0.80, 0.60, 0.41, 0.26, 0.16, 0.10, 0.065, 0.047, 0.04, 0.038, 0.035,
        0.032, 0.028, 0.025,
    ],
    [
        0.40, 0.60, 0.79, 0.92, 0.98, 1.0, 0.96, 0.86, 0.71, 0.52, 0.35, 0.22, 0.13, 0.075, 0.045,
        0.028, 0.02, 0.016, 0.013, 0.011, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01,
        0.01, 0.01,
    ],
];

/// Log sensitivity of the red, green and blue layers of the paper from 400 to 730 nm.
pub const SENSITIVITY: [[f64; 34]; 3] = [
    [
        -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -1.35, -1.25, -1.25, -1.15,
        -1.05, -1.05, -1.35, -1.42, -1.38, -1.35, -1.28, -1.15, -1.0, -0.92, -0.9, -0.93, -0.87,
        -0.75, -0.55, -0.3, -0.15, -0.25, -0.75, -1.3,
    ],
    [
        -0.45, -0.6, -0.7, -0.6, -0.4, -0.25, -0.08, 0.03, 0.2, 0.38, 0.53, 0.5, 0.48, 0.62, 0.95,
        1.12, 0.3, -0.9, -1.6, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0,
        -9.0, -9.0, -9.0, -9.0,
    ],
    [
        0.6, 0.72, 0.72, 0.9, 1.05, 1.2, 1.45, 1.72, 1.6, 0.6, -0.6, -1.5, -9.0, -9.0, -9.0, -9.0,
        -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0, -9.0,
        -9.0, -9.0, -9.0,
    ],
];

/// Characteristic curve of the paper: log exposure, and density above the base.
const CURVE: [(f64, f64); 15] = [
    (-3.0, 0.0),
    (-2.4, 0.003),
    (-2.2, 0.02),
    (-2.0, 0.1),
    (-1.8, 0.3),
    (-1.6, 0.7),
    (-1.5, 0.97),
    (-1.4, 1.3),
    (-1.3, 1.63),
    (-1.2, 1.92),
    (-1.1, 2.1),
    (-1.0, 2.23),
    (-0.8, 2.4),
    (-0.5, 2.5),
    (-0.2, 2.56),
];

/// Characteristic curves of Ilford Multigrade FB Classic, glossy, in Multigrade developer 1+9 for
/// two minutes, read off its data sheet (October 2013). The columns are the grades 00 to 5. Each has
/// the log exposure for a share of the deepest black, counted from the share 0.3. The two rows at
/// either end only round off the curve.
const GRADES: [(f64, [f64; 7]); 16] = [
    (0.0, [-0.87, -0.77, -0.71, -0.65, -0.63, -0.51, -0.42]),
    (
        0.015,
        [-0.626, -0.567, -0.516, -0.468, -0.401, -0.283, -0.223],
    ),
    (
        0.03,
        [-0.558, -0.512, -0.464, -0.416, -0.346, -0.239, -0.202],
    ),
    (
        0.06,
        [-0.461, -0.437, -0.401, -0.354, -0.273, -0.184, -0.156],
    ),
    (0.1, [-0.376, -0.355, -0.32, -0.275, -0.207, -0.145, -0.117]),
    (0.2, [-0.191, -0.177, -0.156, -0.127, -0.087, -0.06, -0.051]),
    (0.3, [0.0; 7]),
    (0.4, [0.181, 0.166, 0.131, 0.092, 0.072, 0.051, 0.044]),
    (0.5, [0.355, 0.306, 0.243, 0.175, 0.134, 0.097, 0.086]),
    (0.6, [0.529, 0.453, 0.336, 0.236, 0.187, 0.141, 0.128]),
    (0.7, [0.724, 0.586, 0.417, 0.301, 0.24, 0.187, 0.172]),
    (0.8, [0.968, 0.717, 0.499, 0.37, 0.294, 0.238, 0.223]),
    (0.88, [1.143, 0.824, 0.578, 0.433, 0.355, 0.298, 0.283]),
    (0.94, [1.264, 0.935, 0.656, 0.513, 0.44, 0.373, 0.363]),
    (0.98, [1.387, 1.113, 0.81, 0.666, 0.58, 0.506, 0.48]),
    (1.0, [1.74, 1.46, 1.16, 1.02, 0.93, 0.86, 0.83]),
];

/// Density of the silver in a print whose bleach was skipped, per density of its dyes: the infrared
/// densities that Deluxe published for its processes, 2.4 instead of 0.6 in the deepest black, over
/// the 4.1 of the dyes of Kodak's print film. An estimate for paper.
const RETAINED: f64 = 0.44;

/// CIE standard illuminant D65. The print is seen in light as white as the white of the screen.
const DAYLIGHT: Spectrum = [
    82.75, 91.49, 93.43, 86.68, 104.86, 117.01, 117.81, 114.86, 115.92, 108.81, 109.35, 107.80,
    104.79, 107.69, 104.41, 104.05, 100.0, 96.33, 95.79, 88.69, 90.01, 89.60, 87.70, 83.29, 83.70,
    80.03, 80.21, 82.28, 78.28, 69.72, 71.61,
];

/// How much each wavelength of reflected light adds to linear sRGB. A white object gives 1, 1, 1.
static EYE: LazyLock<[[f64; 3]; BANDS]> = LazyLock::new(|| {
    // The CIE 1931 observer in the fit of Wyman, Sloan and Shirley (2013).
    let lobe = |at: f64, centre: f64, below: f64, above: f64| {
        let scale = if at < centre { below } else { above };
        (-0.5 * ((at - centre) * scale).powi(2)).exp()
    };
    let mut eye: [[f64; 3]; BANDS] = std::array::from_fn(|band| {
        let at = wavelength(band);
        let x = 0.362 * lobe(at, 442.0, 0.0624, 0.0374) + 1.056 * lobe(at, 599.8, 0.0264, 0.0323)
            - 0.065 * lobe(at, 501.1, 0.0490, 0.0382);
        let y = 0.821 * lobe(at, 568.8, 0.0213, 0.0247) + 0.286 * lobe(at, 530.9, 0.0613, 0.0322);
        let z = 1.217 * lobe(at, 437.0, 0.0845, 0.0278) + 0.681 * lobe(at, 459.0, 0.0385, 0.0725);
        let [x, y, z] = [x, y, z].map(|value| value * DAYLIGHT[band]);
        [
            3.2406 * x - 1.5372 * y - 0.4986 * z,
            -0.9689 * x + 1.8758 * y + 0.0415 * z,
            0.0557 * x - 0.2040 * y + 1.0570 * z,
        ]
    });
    let sums: [f64; 3] = std::array::from_fn(|c| eye.iter().map(|row| row[c]).sum());
    for row in &mut eye {
        *row = std::array::from_fn(|c| row[c] / sums[c]);
    }
    eye
});

fn seen(reflectance: impl Fn(usize) -> f64) -> [f64; 3] {
    let mut sum = [0.0; 3];
    for (band, weights) in EYE.iter().enumerate() {
        let light = reflectance(band);
        for c in 0..3 {
            sum[c] += weights[c] * light;
        }
    }
    sum
}

/// How the layers of the paper see those of the negative: rows for the paper, columns for the
/// film. Each row adds up to one, because the filters of the enlarger are set for a neutral grey.
pub static CROSSTALK: LazyLock<[[f64; 3]; 3]> = LazyLock::new(|| {
    // The dyes of a colour negative.
    let dye = |layer: usize, at: f64| {
        let (peak, width) = [(695.0, 55.0), (550.0, 36.0), (450.0, 34.0)][layer];
        (-0.5 * f64::powi((at - peak) / width, 2)).exp()
    };
    let mask = mask();
    std::array::from_fn(|paper| {
        let mut row = [0.0; 3];
        for (band, sensitivity) in SENSITIVITY[paper].iter().enumerate() {
            let at = wavelength(band);
            let grey: f64 = (0..3).map(|layer| 0.6 * dye(layer, at)).sum();
            let light = halogen(at) * 10_f64.powf(sensitivity - grey);
            for (layer, sum) in row.iter_mut().enumerate() {
                *sum += light * dye(layer, at);
            }
        }
        let sum: f64 = row.iter().sum();
        std::array::from_fn(|layer| (1.0 - MASKED) * row[layer] / sum + MASKED * mask[paper][layer])
    })
});

/// Light of a halogen lamp at 3200 K.
pub fn halogen(at: f64) -> f64 {
    at.powi(-5) / ((1.4388e7 / (at * 3200.0)).exp() - 1.0)
}

/// The dyes of film and paper absorb outside their own bands, which would make greens yellow and
/// reds dark. The orange mask and the couplers of a negative are made to undo that in the print,
/// and get this far.
const MASKED: f64 = 0.85;

/// What the layers of a paper would have to see for a print with the colours of the scene: the
/// inverse of how its dyes mix around a middle grey.
fn mask() -> [[f64; 3]; 3] {
    let table = dyes(&PAPERS[0]);
    const GREY_NODE: usize = 5;
    let density = |red: usize, green: usize, blue: usize, c: usize| {
        let root = table[red + DYE_NODES * (green + DYE_NODES * blue)][c];
        -3.0 * f64::from(root).log10()
    };
    let [low, node, high] = [GREY_NODE - 1, GREY_NODE, GREY_NODE + 1];
    let mix: [[f64; 3]; 3] = std::array::from_fn(|c| {
        let row = [
            density(high, node, node, c) - density(low, node, node, c),
            density(node, high, node, c) - density(node, low, node, c),
            density(node, node, high, c) - density(node, node, low, c),
        ];
        let sum: f64 = row.iter().sum();
        row.map(|value| value / sum)
    });
    enlarger::inverse(&mix)
}

/// The curve of a silver paper at some contrast, from grade 00 (-1) over 2 (0) to 5 (+1).
fn graded(contrast: f64) -> [(f64, f64); GRADES.len()] {
    let at = 3.0 * (contrast.clamp(-1.0, 1.0) + 1.0);
    let low = (at as usize).min(5);
    let t = at - low as f64;
    GRADES.map(|(share, exposures)| {
        let [low, high] = [exposures[low], exposures[low + 1]];
        (low + (high - low) * t, share)
    })
}

/// Density on a characteristic curve, given by its points.
fn follow(points: &[(f64, f64)], exposure: f64) -> f64 {
    let upper = points
        .partition_point(|&(at, _)| at < exposure)
        .clamp(1, points.len() - 1);
    let [(x0, y0), (x1, y1)] = [points[upper - 1], points[upper]];
    let t = ((exposure - x0) / (x1 - x0)).clamp(0.0, 1.0);
    // Without corners, which would show as edges in a smooth sky, and never falling.
    let secant = |i: usize| {
        let [(x0, y0), (x1, y1)] = [points[i], points[i + 1]];
        (y1 - y0) / (x1 - x0)
    };
    let slope = |i: usize| {
        if i == 0 || i == points.len() - 1 {
            return 0.0;
        }
        let [low, high] = [secant(i - 1), secant(i)];
        (0.5 * (low + high)).min(3.0 * low.min(high)) * (x1 - x0)
    };
    let [m0, m1] = [slope(upper - 1), slope(upper)];
    let [t2, t3] = [t * t, t * t * t];
    (2.0 * t3 - 3.0 * t2 + 1.0) * y0
        + (t3 - 2.0 * t2 + t) * m0
        + (3.0 * t2 - 2.0 * t3) * y1
        + (t3 - t2) * m1
}

/// The log exposure at which the curve reaches a density.
fn exposure_for(points: &[(f64, f64)], density: f64, dmax: f64) -> f64 {
    let [mut low, mut high] = [points[0].0, points[points.len() - 1].0];
    for _ in 0..40 {
        let middle = 0.5 * (low + high);
        if dmax * follow(points, middle) < density {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

fn to_linear(code: f64) -> f64 {
    if code <= 0.04045 {
        code / 12.92
    } else {
        ((code + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance([r, g, b]: [f64; 3]) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Density of a film for linear light, per unit of its gamma.
fn printing_density(light: f64) -> f64 {
    (1.0 + light / FILM_TOE).log10()
}

/// Light of the lamp that a surface mirrors to the eye. `roughness` is the squared RMS slope.
fn sheen(roughness: f64) -> f64 {
    sheen_scale() * (-GLINT * GLINT / roughness).exp() / roughness
}

/// A Beckmann surface under a lamp at 45°, relative to a white diffuser.
fn sheen_scale() -> f64 {
    let cos4 = (1.0 + GLINT * GLINT).powi(-2);
    MIRRORED / (4.0 * FRAC_PI_2.sin() * 0.5 * cos4)
}

/// The surface of a sheet, as squared RMS slopes.
struct Surface {
    /// Of what is too fine to resolve on any print.
    roughness: f64,
    /// RMS slope of the texture along each axis.
    slope: f64,
    /// Whether the room is brighter around the lamp.
    glow: bool,
    /// As in [Paper].
    combed: f64,
    shine: f64,
}

impl Surface {
    /// The surface of a sheet from [mill] as it is made, and with the settings of the print.
    fn milled(paper: &Paper, settings: &Settings, made: f64, slope: f64) -> Self {
        let mut paper = *paper;
        paper.slope = made.sqrt();
        let even = Self::new(&paper, settings);
        Self {
            slope: slope.sqrt() * settings.paper_texture.max(0.0),
            glow: true,
            combed: paper.combed,
            shine: paper.shine,
            ..even
        }
    }

    fn new(paper: &Paper, settings: &Settings) -> Self {
        let gloss = settings.paper_gloss.clamp(-1.0, 1.0);
        let target = if gloss > 0.0 { 0.04 } else { 0.32 };
        let rms = paper.roughness + (target - paper.roughness).max(-1.0) * gloss.abs();
        let rms = if gloss < 0.0 {
            rms.max(paper.roughness)
        } else {
            rms.min(paper.roughness)
        };
        // The roughness of a paper counts its texture.
        let own = 2.0 * paper.slope.powi(2);
        Self {
            roughness: (rms * rms - own).max(0.0016),
            slope: paper.slope * settings.paper_texture.max(0.0),
            glow: false,
            combed: 0.0,
            shine: 1.0,
        }
    }

    fn sheen(&self, roughness: f64) -> f64 {
        if self.combed == 0.0 {
            return sheen(roughness);
        }
        // The lamp is halfway between the directions of the threads.
        let wide = 0.5 * (self.combed + 1.0 / self.combed);
        sheen_scale() * (-GLINT * GLINT * wide / roughness).exp() / roughness
    }

    /// Light from the surface of an average spot, which no black of the print can go below.
    fn veil(&self) -> f64 {
        let roughness = self.roughness + 2.0 * self.slope * self.slope;
        let room = if self.glow {
            // The mean over all slopes, as the shader has it.
            let width = GLOW + roughness;
            GLOW / width * (GLINT * GLINT * (1.0 / GLOW - 1.0 / width)).exp()
        } else {
            1.0
        };
        MIRRORED * ROOM * room + self.shine * self.sheen(roughness)
    }
}

// The order is shared with print.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Params {
    /// Log exposure of the paper's layers per printing density of the film's.
    layers: [[f32; 4]; 3],
    /// White base, tinted by the Tone control.
    tint: [f32; 4],
    scan: [f32; 3],
    toe: f32,
    curve_start: f32,
    curve_scale: f32,
    dye_scale: f32,
    strength: f32,
    purity: f32,
    grain: f32,
    single: u32,
    /// Light from the room that the surface mirrors.
    room: f32,
    /// Noise cells per pixel and slope, of two octaves.
    texture: [[f32; 2]; 2],
    roughness: f32,
    sheen: f32,
    glint: f32,
    /// How much the slope of the surface shades the picture under it.
    shading: f32,
    pub origin: [u32; 2],
    pub seed: [u32; 2],
    silver: f32,
    film: f32,
    film_start: f32,
    film_scale: f32,
    pub relief: f32,
    glow: f32,
    /// How much wider the sheen is across the warp than along it. Zero for sheets without threads.
    combed: f32,
    unused: f32,
    /// How far ink runs along a thread, and to its middle for each thread of the warp and the weft
    /// that it is away from there, in pixels. Then the density of the colour of the threads.
    wick: [f32; 4],
    pub inset: [i32; 2],
    /// What is exposed around the picture: nothing, 1 for a filed carrier, or 2 for all of it.
    pub exposed: u32,
    /// Millimetres in a pixel, and in the picture.
    pitch: f32,
    pub size: [f32; 2],
    unused_too: [f32; 2],
    pub ground: [f32; 4],
    pub core: [f32; 4],
}

pub struct Print {
    pub params: Params,
    /// Density of each layer by log exposure.
    pub curves: Vec<[f32; 4]>,
    /// Whether `curves` are the inks of [iron_dyes] instead of the layers of [dyes].
    pub process: Option<Process>,
    /// Whether they are the inks of film model 4.
    pub early: bool,
    /// The sheet, since film model 6.
    pub sheet: Option<mill::Recipe>,
    /// Hundredths of the unevenness of a coating by hand that the print shows.
    pub uneven: u32,
    /// Blur of the light on the paper, and of the light in it, in pixels. Zero if neither shows.
    pub spreads: [f64; 2],
}

impl Print {
    /// Whether the sheet has a colour that differs from place to place, as cloth and leather do.
    pub fn stained(&self) -> bool {
        self.params.wick[3] > 0.0
    }
}

/// Millimetres of the print in a pixel of a frame whose longer side has `edge` pixels.
pub fn pitch_mm(edge: u32, settings: &Settings) -> f64 {
    pitch(edge, settings) / 1000.0
}

/// Micrometres of the print in a pixel.
fn pitch(edge: u32, settings: &Settings) -> f64 {
    1000.0 * settings.paper_size.clamp(20.0, 5000.0) / f64::from(edge)
}

/// As in [Params].
fn wick(edge: u32, settings: &Settings, paper: &Paper) -> [f64; 4] {
    let cloth = match paper.make {
        Make::Cloth(cloth) => cloth.made(&settings.making),
        Make::Hide(_) => return [0.0, 0.0, 0.0, 0.5],
        _ => return [0.0; 4],
    };
    let pitch = pitch(edge, settings) / 1000.0;
    cloth.detail.map_or([0.0; 4], |detail| {
        let [warp, weft] = [cloth.warp, cloth.weft].map(|own| SOAK * own.spacing / pitch);
        [detail.wick / pitch, warp, weft, 0.5]
    })
}

fn spreads(edge: u32, settings: &Settings, paper: &Paper) -> [f64; 2] {
    let pitch = pitch(edge, settings);
    let spreads = [EXPOSURE_SPREAD, paper.scatter].map(|spread| spread / pitch);
    let wick = wick(edge, settings, paper)[0];
    if spreads.iter().all(|&spread| spread < LEAST_BLUR) && wick < LEAST_BLUR {
        [0.0; 2]
    } else {
        spreads
    }
}

fn paper(settings: &Settings) -> Option<Paper> {
    if !settings.darkroom() {
        return None;
    }
    let &paper = PAPERS.get(settings.paper as usize - 1)?;
    Some(if settings.measured() {
        paper.measured()
    } else {
        paper
    })
}

/// How far a print spreads light, in pixels.
pub fn padding(edge: u32, settings: &Settings) -> u32 {
    paper(settings).map_or(0, |paper| {
        let spreads = spreads(edge, settings, &paper);
        let blurs = spreads.map(|spread| (4.0 * spread).ceil() as u32);
        let [wick, warp, weft, _] = wick(edge, settings, &paper);
        // The shader looks as far as this along a thread, and half a thread across.
        let soaked = if spreads == [0.0; 2] {
            0.0
        } else {
            (2.25 * wick).max(0.5 * warp.max(weft)).ceil()
        };
        blurs.iter().sum::<u32>() + soaked as u32
    })
}

/// How to print a frame whose longer side has `edge` pixels. None without a paper, or for edits
/// that were made before papers were simulated.
pub fn print(edge: u32, settings: &Settings) -> Option<Print> {
    let paper = &paper(settings)?;
    let _span = crate::trace::span("print tables");
    let mill = |settings: &Settings| {
        let pitch = pitch(edge, settings) / 1000.0;
        mill::sheet(
            paper.make,
            pitch,
            paper.scatter,
            paper.process.is_some(),
            settings,
        )
    };
    let sheet = settings.milled().then(|| mill(settings));
    let [surface, own] = if let Some(sheet) = &sheet {
        let plain = Settings::default();
        let made = mill(&plain).slope;
        [(settings, sheet.slope), (&plain, made)]
            .map(|(settings, slope)| Surface::milled(paper, settings, made, slope))
    } else {
        [settings, &Settings::default()].map(|settings| Surface::new(paper, settings))
    };
    let white = luminance(paper.white());
    let brightness = settings.paper_brightness.clamp(-1.0, 1.0);
    let fade = settings.paper_black.clamp(-1.0, 1.0);
    let tone = settings.paper_tone.clamp(-1.0, 1.0);

    // The test strip: the grade is fixed, the exposure puts middle grey where it belongs, and
    // clear film then gives the deepest black. A softer or harder grade keeps the grey.
    let grey_light = printing_density(GREY);
    let grey = (white / (paper.grey - own.veil())).log10();
    let contrast = settings.paper_contrast.clamp(-1.0, 1.0);
    let graded = (settings.measured() && matches!(paper.image, Image::Silver { .. }))
        .then(|| graded(contrast));
    let single = paper.image != Image::Dyes;
    let spectral = settings.milled() && !single;
    let curves: [&[(f64, f64)]; 3] = match &graded {
        Some(points) => [points; 3],
        None if spectral => enlarger::CURVES.each_ref().map(|curve| &curve[..]),
        None => [&CURVE; 3],
    };
    // The layer that the eye sees most.
    let points = curves[1];
    let curve = |exposure: f64| follow(points, exposure);
    // The black of a silver paper is its own, whether or not the negative reaches it.
    let scale = if graded.is_some() {
        paper.black
    } else {
        let [mut low, mut high] = [paper.black / 2.6, paper.black / 0.5];
        for _ in 0..40 {
            let middle = 0.5 * (low + high);
            let clear = exposure_for(points, grey, middle) + paper.grade * grey_light;
            if middle * curve(clear) < paper.black {
                low = middle;
            } else {
                high = middle;
            }
        }
        0.5 * (low + high)
    };
    let grade = if graded.is_some() {
        paper.grade
    } else {
        // A softer grade also greys the black and the white, so it needs less.
        paper.grade * (if contrast > 0.0 { 0.7 } else { 0.45 } * contrast).exp2()
    };
    let scale = scale * (1.0 - if fade > 0.0 { 0.4 } else { 0.15 } * fade);
    // Exposed for less time, the print is brighter. The colour filters of the enlarger, or the
    // toner of a silver print, set the tone.
    // Silver darkens the print, which gets less light in return.
    let kept = if settings.keeps_silver() {
        settings.paper_silver.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let silver = RETAINED * kept;
    let beyond = if spectral {
        enlarger::beyond([grade * grey_light; 3])
    } else {
        [0.0; 3]
    };
    let clear: [f64; 3] = std::array::from_fn(|layer| {
        let filter = [-0.09, 0.0, 0.11][layer] * tone;
        let target = (grey * (1.0 - 0.55 * brightness) / (1.0 + silver) + filter).max(0.02);
        let points = curves[layer];
        let deepest = scale * points[points.len() - 1].1;
        exposure_for(points, target.min(0.9 * deepest), scale) + grade * grey_light + beyond[layer]
    });
    let withheld = |node: usize| {
        let t = node as f64 / (CURVE_NODES - 1) as f64;
        CURVE_SPAN[0] + t * (CURVE_SPAN[1] - CURVE_SPAN[0])
    };
    let process = settings.process();
    let (grade, curves) = if let Some(process) = process {
        let iron = IronPrint::new(process, paper, settings, grey, own.veil() / white);
        let curves = (0..CURVE_NODES).map(|node| iron.inks(withheld(node)));
        (iron.grade, curves.collect())
    } else {
        let curves = (0..CURVE_NODES).map(|node| {
            let [r, g, b] = std::array::from_fn(|layer| {
                (scale * follow(curves[layer], clear[layer] - withheld(node))) as f32
            });
            [r, g, b, 0.0]
        });
        (grade, curves.collect())
    };

    // Sensitive to every colour like Kodak's Panalure, which was made to print colour negatives in
    // black and white. Ordinary paper is blind to red, and would turn skin dark.
    let rows = if single {
        [[0.25, 0.62, 0.13]; 3]
    } else {
        *CROSSTALK
    };
    let pitch = pitch(edge, settings);
    let unresolved = |shown: f64| 2.0 * (surface.slope * surface.slope - shown).max(0.0);
    let texture = std::array::from_fn(|octave| {
        let cells = paper.cells * [1.0, 2.17][octave] * pitch / 1000.0;
        let slope = surface.slope * [0.8, 0.6][octave];
        // What falls between the pixels adds to the roughness instead.
        let resolved = (-1.2 * cells * cells).exp();
        (cells, slope * resolved)
    });
    let resolved: f64 = texture.iter().map(|(_, slope)| slope * slope).sum();
    let unresolved = unresolved(sheet.as_ref().map_or(resolved, |sheet| {
        sheet.shown * settings.paper_texture.max(0.0).powi(2)
    }));
    let tint: [f64; 3] = [
        1.0 - 0.07 * (-tone).max(0.0),
        1.0 - 0.02 * tone.abs(),
        1.0 - 0.10 * tone.max(0.0),
    ]
    .map(|code| code.powf(2.4));
    // A deeper black than the paper has takes a lamp that does not shine back.
    let shine = 1.0 + fade.min(0.0);
    let row = |[a, b, c]: [f64; 3]| [a as f32, b as f32, c as f32, 0.0];
    Some(Print {
        params: Params {
            layers: rows.map(|weights| row(weights.map(|weight| weight * grade))),
            tint: row(tint),
            scan: emulsion::scan_curve(),
            toe: FILM_TOE as f32,
            curve_start: CURVE_SPAN[0] as f32,
            curve_scale: ((CURVE_NODES - 1) as f64 / (CURVE_SPAN[1] - CURVE_SPAN[0])) as f32,
            dye_scale: (1.0
                / if process.is_some() {
                    IRON_SPAN
                } else {
                    DYE_SPAN
                }) as f32,
            strength: settings.paper_strength as f32,
            purity: paper.purity as f32,
            // Selwyn's law: the noise falls with the side of the pixel. Granularity is measured
            // through a round hole 48 µm wide.
            // Grains of silver are coarser than clouds of dye. How much is an estimate.
            grain: (paper.granularity * (1.0 + 0.5 * kept) * settings.paper_grain.max(0.0) * 42.5
                / pitch.max(10.0)) as f32,
            single: u32::from(single),
            room: (MIRRORED * ROOM * shine) as f32,
            texture: texture.map(|(cells, slope)| [cells as f32, (slope / NOISE_SLOPE) as f32]),
            roughness: (surface.roughness + unresolved) as f32,
            sheen: (sheen_scale() * shine * surface.shine) as f32,
            glint: GLINT as f32,
            shading: if paper.coated { 0.15 } else { 0.35 },
            origin: [0; 2],
            seed: [0; 2],
            silver: silver as f32,
            film: if spectral { grade as f32 } else { 0.0 },
            film_start: enlarger::REACH[0] as f32,
            film_scale: (1.0 / (enlarger::REACH[1] - enlarger::REACH[0])) as f32,
            relief: settings.paper_texture.max(0.0) as f32,
            glow: GLOW as f32,
            combed: paper.combed as f32,
            unused: 0.0,
            wick: wick(edge, settings, paper).map(|value| value as f32),
            inset: [0; 2],
            exposed: 0,
            pitch: (pitch / 1000.0) as f32,
            size: [0.0; 2],
            unused_too: [0.0; 2],
            ground: [0.0; 4],
            core: [0.0; 4],
        },
        uneven: sheet
            .as_ref()
            .map_or(0, |sheet| (100.0 * sheet.uneven).round() as u32),
        sheet: sheet.map(|sheet| sheet.recipe),
        curves,
        process,
        early: !settings.measured(),
        spreads: spreads(edge, settings, paper),
    })
}

/// Light that comes back from a base under a layer of gelatin and dye.
///
/// F. C. Williams and F. R. Clapper, "Multiple Internal Reflections in Photographic Color Prints"
/// (1953): light that meets the surface from inside at a flat angle is thrown back, and passes the
/// dye once more. So thin dye looks denser on paper than on film.
struct Layered {
    /// Share of the light that a bounce returns to the base, by density of the layer.
    bounce: Vec<f64>,
    through: f64,
    path: f64,
}

impl Layered {
    const STEP: f64 = 0.05;

    fn new() -> Self {
        let bounce = (0..=80).map(|node| {
            let density = node as f64 * Self::STEP;
            const ANGLES: usize = 180;
            (0..ANGLES)
                .map(|i| {
                    let angle = (i as f64 + 0.5) / ANGLES as f64 * FRAC_PI_2;
                    let (sin, cos) = angle.sin_cos();
                    2.0 * mirrored(GELATIN, angle) * 10_f64.powf(-2.0 * density / cos) * sin * cos
                })
                .sum::<f64>()
                * FRAC_PI_2
                / ANGLES as f64
        });
        let lamp = std::f64::consts::FRAC_PI_4;
        let inside = (lamp.sin() / GELATIN).asin();
        Self {
            bounce: bounce.collect(),
            through: (1.0 - mirrored(1.0 / GELATIN, lamp)) * (1.0 - mirrored(1.0 / GELATIN, 0.0))
                / (GELATIN * GELATIN),
            path: 1.0 + 1.0 / inside.cos(),
        }
    }

    fn reflect(&self, base: f64, density: f64) -> f64 {
        let at = (density / Self::STEP).clamp(0.0, self.bounce.len() as f64 - 1.001);
        let node = at as usize;
        let bounce = self.bounce[node] + (self.bounce[node + 1] - self.bounce[node]) * at.fract();
        self.through * base * (-LN_10 * self.path * density).exp() / (1.0 - base * bounce)
    }

    /// The base that gives a bare sheet this reflectance.
    fn base(&self, reflectance: f64) -> f64 {
        reflectance / (self.through + self.bounce[0] * reflectance)
    }
}

/// Fresnel reflectance of unpolarised light that enters a medium `ratio` times less dense.
fn mirrored(ratio: f64, angle: f64) -> f64 {
    let (sin, cos) = angle.sin_cos();
    let sin_out = ratio * sin;
    if sin_out >= 1.0 {
        return 1.0;
    }
    let cos_out = (1.0 - sin_out * sin_out).sqrt();
    let across = (ratio * cos - cos_out) / (ratio * cos + cos_out);
    let along = (cos - ratio * cos_out) / (cos + ratio * cos_out);
    0.5 * (across * across + along * along)
}

/// Shares of a wavelength in red, green and blue.
fn bands(at: f64) -> [f64; 3] {
    let step = |edge: f64| 1.0 / (1.0 + (-(at - edge) / 12.0).exp());
    [step(585.0), step(490.0) - step(585.0), 1.0 - step(490.0)]
}

/// A base with a smooth spectrum, whose bare sheet is `white`. `under` has the base that shows a
/// reflectance, and `bare` the opposite.
fn base(white: [f64; 3], under: impl Fn(f64) -> f64, bare: impl Fn(f64) -> f64) -> Spectrum {
    let mut levels = white;
    let mut base: Spectrum = [0.0; BANDS];
    for _ in 0..12 {
        base = std::array::from_fn(|band| {
            let shares = bands(wavelength(band));
            under((0..3).map(|c| shares[c] * levels[c]).sum())
        });
        let shown = seen(|band| bare(base[band]));
        levels = std::array::from_fn(|c| levels[c] * white[c] / shown[c]);
    }
    base
}

/// The image of a print made with iron, in the fibres of its paper.
struct Fibres {
    base: Spectrum,
    /// Density of what [Sheet::inks] has, for a unit of each.
    inks: [Spectrum; 3],
    /// How much of the image their parts hold.
    parts: iron::Parts,
}

impl Fibres {
    /// `uneven` is as in [Print].
    fn new(process: Process, paper: &Paper, early: bool, uneven: u32) -> Self {
        fn red(at: f64, less: f64) -> f64 {
            1.0 - less / (1.0 + (-(at - 600.0) / 20.0).exp())
        }
        let spectrum = |density: fn(f64) -> f64| std::array::from_fn(|i| density(wavelength(i)));
        // Small particles scatter and absorb more blue light. Metal absorbs a little less red. Both
        // were fitted to photographs of step tablets by the National Gallery of Art, so they are
        // estimates. Old iron tannate has the colour that a museum study measured after ageing.
        let brown = match process {
            _ if early => spectrum(|at| (550.0 / at).powf(1.3)),
            Process::Metal => spectrum(|at| (550.0 / at).powf(1.3) * red(at, 0.1)),
            Process::Cyanotype => spectrum(|at| (550.0 / at).powf(1.141) * red(at, 0.083)),
        };
        let main = match process {
            Process::Metal if early => spectrum(|at| (550.0 / at).powf(0.1)),
            Process::Metal => spectrum(|at| (550.0 / at).powf(0.1) * red(at, 0.1)),
            // The charge transfer band of Prussian blue is at 700 nm. Its width and the rest give
            // the colour that Bailao (2014) measured on watercolour. Densitometers see it at 620 nm.
            Process::Cyanotype => spectrum(|at| {
                let blue = |at: f64| 0.2 + 0.8 * (-0.5 * ((at - 700.0) / 89.5_f64).powi(2)).exp();
                blue(at) / blue(620.0)
            }),
        };
        // Fresh iron tannate absorbs most at 620 nm. The band gives the colour of dyed cotton.
        let tannate =
            spectrum(|at| 0.36 + 0.64 * (-0.5 * ((at - 620.0) / 232.0_f64).powi(2)).exp());
        Self {
            base: base(paper.white(), |light| light, |light| light),
            inks: [main, brown, tannate],
            parts: iron::hidden_parts(f64::from(uneven) / 100.0),
        }
    }

    fn colour(&self, [main, brown, tannate]: [f64; 3]) -> [f64; 3] {
        seen(|band| {
            let density = main * self.inks[0][band]
                + brown * self.inks[1][band]
                + tannate * self.inks[2][band];
            self.base[band] * iron::through(&self.parts, density)
        })
    }

    /// Density to the eye, over the bare paper.
    fn density(&self, inks: [f64; 3]) -> f64 {
        let bare = luminance(self.colour([0.0; 3]));
        -(luminance(self.colour(inks)) / bare).log10()
    }
}

/// Density of the white of the scene in a print made with iron. Printers want a trace of tone.
const FAINTEST: f64 = 0.06;

/// How a print is made with iron: under a copy of the negative, in contact, because the paper
/// needs far more light than an enlarger has.
struct IronPrint {
    sheet: Sheet,
    response: Response,
    /// Log dose under clear film.
    clear: f64,
    /// Contrast of the copy, relative to the film.
    grade: f64,
    tone: f64,
    reversal: f64,
}

impl IronPrint {
    /// `grey` is the density of a middle grey, and `veil` the light from the surface of the paper
    /// as it is made, relative to its white.
    fn new(process: Process, paper: &Paper, settings: &Settings, grey: f64, veil: f64) -> Self {
        let early = !settings.measured();
        let fibres = Fibres::new(process, paper, early, 0);
        let brightness = settings.paper_brightness.clamp(-1.0, 1.0);
        let contrast = settings.paper_contrast.clamp(-1.0, 1.0);
        let fade = settings.paper_black.clamp(-1.0, 1.0);
        let tone = settings.paper_tone.clamp(-1.0, 1.0);
        let normal = Sheet {
            process,
            palladium: settings.paper_palladium.clamp(0.0, 1.0),
            humidity: HUMIDITY,
            coat: 1.0,
            early,
        };
        let sheet = Sheet {
            humidity: settings.paper_humidity.clamp(32.0, 80.0),
            coat: 1.0 - if fade > 0.0 { 0.4 } else { 0.15 } * fade,
            ..normal
        };
        let density = |sheet: &Sheet, response: &Response, tone: f64, dose: f64| {
            let [image, _] = response.at(dose);
            fibres.density(sheet.inks(image, tone))
        };
        let find = |density: &dyn Fn(f64) -> f64, target: f64| {
            let [mut low, mut high] = Response::DOSES;
            for _ in 0..30 {
                let middle = 0.5 * (low + high);
                if density(middle) < target {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            0.5 * (low + high)
        };

        // The copy is made for the coating, but not for the weather. With middle grey where it
        // belongs, it has the range to reach almost the deepest black of the paper under clear
        // film, and almost its white under the white of the scene.
        let reference = normal.expose();
        let plain = |dose: f64| density(&normal, &reference, 0.0, dose);
        let shown = |dose: f64| -((10_f64.powf(-plain(dose)) + veil) / (1.0 + veil)).log10();
        let black = find(&shown, 0.95 * shown(Response::DOSES[1]));
        let middle = find(&plain, grey);
        let shadows = (black - middle) / printing_density(GREY);
        let lights =
            (middle - find(&plain, FAINTEST)) / (printing_density(1.0) - printing_density(GREY));
        let grade = shadows.max(lights);
        let grade = grade * (if contrast > 0.0 { 0.7 } else { 0.45 } * contrast).exp2();

        // The test strip, judged when it is dry.
        let response = if sheet == normal {
            reference
        } else {
            sheet.expose()
        };
        let printed = |dose: f64| density(&sheet, &response, tone, dose);
        let deepest = printed(Response::DOSES[1]);
        let target = (grey * (1.0 - 0.55 * brightness)).clamp(0.02, 0.9 * deepest);
        let clear = find(&printed, target) + grade * printing_density(GREY);
        Self {
            clear,
            grade,
            tone,
            reversal: settings.paper_reversal.clamp(0.0, 1.0),
            sheet,
            response,
        }
    }

    /// The image where the negative withholds some of the light, for the table of [iron_dyes].
    fn inks(&self, withheld: f64) -> [f32; 4] {
        let [image, white] = self.response.at(self.clear - withheld);
        let [main, brown, tannate] = self
            .sheet
            .inks(image - self.reversal * white, self.tone)
            .map(|ink| ink as f32);
        [main, brown, tannate, 0.0]
    }
}

/// The colour of a print made with iron, like [dyes]. The table has the substances of [Sheet::inks]
/// in place of the layers.
pub fn iron_dyes(process: Process, paper: &Paper, early: bool, uneven: u32) -> Vec<[f32; 4]> {
    let fibres = Fibres::new(process, paper, early, uneven);
    let amount = |node: usize| node as f64 / (DYE_NODES - 1) as f64 * IRON_SPAN;
    let root = |inks: [usize; 3]| {
        let [r, g, b] = fibres
            .colour(inks.map(amount))
            .map(|light| light.max(0.0).cbrt() as f32);
        [r, g, b, 1.0]
    };
    if early || process == Process::Metal {
        // Without tannate.
        let layer: Vec<_> = (0..DYE_NODES * DYE_NODES)
            .map(|node| root([node % DYE_NODES, node / DYE_NODES, 0]))
            .collect();
        return layer.repeat(DYE_NODES);
    }
    let mut table = Vec::with_capacity(DYE_NODES.pow(3));
    for tannate in 0..DYE_NODES {
        for brown in 0..DYE_NODES {
            for blue in 0..DYE_NODES {
                // All blue is gone before the tannate turns brown, so no print has both.
                table.push(if blue == 0 || brown == 0 {
                    root([blue, brown, tannate])
                } else {
                    table[table.len() - blue]
                });
            }
        }
    }
    table
}

/// The colour of a paper by the density of its three layers, as cube roots of linear sRGB, which
/// are smooth enough for a small table. Equal densities are the greys of that paper.
pub fn dyes(paper: &Paper) -> Vec<[f32; 4]> {
    let layered = Layered::new();
    let reflect = |base: f64, density: f64| {
        if paper.coated {
            layered.reflect(base, density)
        } else {
            // The image lies in the fibres.
            base * (-2.0 * LN_10 * density).exp()
        }
    };
    let white = paper.white();
    let base = base(
        white,
        |reflectance| {
            if paper.coated {
                layered.base(reflectance)
            } else {
                reflectance
            }
        },
        |base| reflect(base, 0.0),
    );

    let layers: [Spectrum; 3] = match paper.image {
        Image::Dyes => DYES,
        // Fine silver scatters blue light more, which makes it brown.
        Image::Silver { warmth } => std::array::from_fn(|layer| {
            std::array::from_fn(|band| {
                let at = wavelength(band);
                bands(at)[layer] * (550.0 / at).powf(warmth)
            })
        }),
        Image::PrussianBlue => std::array::from_fn(|layer| {
            std::array::from_fn(|band| {
                let at = wavelength(band);
                bands(at)[layer] * (0.3 + (-0.5 * ((at - 680.0) / 110.0_f64).powi(2)).exp())
            })
        }),
    };

    // The amount of each dye that makes a grey of each density.
    let look = |amounts: [f64; 3]| {
        seen(|band| {
            let density = (0..3)
                .map(|layer| amounts[layer] * layers[layer][band])
                .sum();
            reflect(base[band], density)
        })
    };
    let mut amounts = [0.0; 3];
    let greys: Vec<[f64; 3]> = (0..DYE_NODES)
        .map(|node| {
            let target = node as f64 / (DYE_NODES - 1) as f64 * DYE_SPAN;
            for _ in 0..60 {
                let colour = look(amounts);
                let missing: [f64; 3] = if paper.image == Image::Dyes {
                    std::array::from_fn(|c| target + (colour[c].max(1e-9) / white[c]).log10())
                } else {
                    [target + (luminance(colour) / luminance(white)).log10(); 3]
                };
                amounts = std::array::from_fn(|c| (amounts[c] + 0.2 * missing[c]).max(0.0));
            }
            amounts
        })
        .collect();

    // Light through each layer, so that the table needs no exponentials of its own.
    let densities: Vec<[Spectrum; 3]> = greys
        .iter()
        .map(|amounts| {
            std::array::from_fn(|layer| {
                std::array::from_fn(|band| amounts[layer] * layers[layer][band])
            })
        })
        .collect();
    let mut table = Vec::with_capacity(DYE_NODES.pow(3));
    for blue in &densities {
        for green in &densities {
            for red in &densities {
                let colour =
                    seen(|band| reflect(base[band], red[0][band] + green[1][band] + blue[2][band]));
                let [r, g, b] = colour.map(|light| light.cbrt() as f32);
                table.push([r, g, b, 1.0]);
            }
        }
    }
    table
}

impl Paper {
    /// Linear light from the bare sheet.
    fn white(&self) -> [f64; 3] {
        self.white.map(|code| to_linear(code / 255.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::FILM_MODEL;

    const PLATINUM: usize = 8;
    const CYANOTYPE: usize = 9;

    /// Density over the bare paper for linear light in the scene, and the colour.
    fn printed(settings: &Settings, light: f64) -> (f64, [f64; 3]) {
        let paper = &PAPERS[settings.paper as usize - 1];
        let print = print(4000, settings).unwrap();
        let grade: f64 = print.params.layers[0].iter().map(|&w| f64::from(w)).sum();
        let node =
            (grade * printing_density(light) - CURVE_SPAN[0]) * f64::from(print.params.curve_scale);
        let [main, brown, tannate, _] = print.curves[node.round() as usize];
        let fibres = Fibres::new(print.process.unwrap(), paper, print.early, 0);
        let inks = [main, brown, tannate].map(f64::from);
        (fibres.density(inks), fibres.colour(inks))
    }

    #[test]
    fn iron_prints_keep_middle_grey_and_reach_from_white_to_black() {
        for paper in [PLATINUM, CYANOTYPE] {
            for palladium in [0.0, 1.0] {
                for humidity in [32.0, 55.0, 80.0] {
                    let settings = Settings {
                        paper_palladium: palladium,
                        paper_humidity: humidity,
                        ..settings(paper)
                    };
                    let [black, grey, white] = [0.0, GREY, 1.0].map(|at| printed(&settings, at).0);
                    let sheet = &PAPERS[paper];
                    let veil = Surface::new(sheet, &settings).veil();
                    let expected = (luminance(sheet.white()) / (sheet.grey - veil)).log10();
                    eprintln!("{paper} {palladium} {humidity}: {black:.2} {grey:.2} {white:.2}");
                    assert!((grey - expected).abs() < 0.02, "{grey} {expected}");
                    // A blue is never as dark to the eye as in the red light it absorbs.
                    let least = if paper == PLATINUM { 1.45 } else { 1.1 };
                    assert!(black > least && white < 0.08, "{black} {white}");
                }
            }
        }
    }

    #[test]
    fn dry_paper_and_palladium_print_browner() {
        let warmth = |palladium: f64, humidity: f64| {
            let settings = Settings {
                paper_palladium: palladium,
                paper_humidity: humidity,
                ..settings(PLATINUM)
            };
            let [r, _, b] = printed(&settings, GREY).1;
            r / b
        };
        assert!(warmth(1.0, 32.0) > warmth(1.0, 55.0) && warmth(1.0, 55.0) > warmth(1.0, 80.0));
        assert!(warmth(1.0, 55.0) > warmth(0.0, 55.0));
    }

    #[test]
    fn prussian_blue_has_the_colour_of_the_pigment() {
        // Bailao (2014) measured L* 42.1, a* -8.4, b* -31.1 on watercolour: linear sRGB with
        // little red, and about half as much green as blue.
        let fibres = Fibres::new(Process::Cyanotype, &PAPERS[CYANOTYPE], false, 0);
        let [r, g, b] = fibres.colour([2.0, 0.0, 0.0]);
        assert!(
            r < 0.35 * g && (0.45..0.75).contains(&(g / b)),
            "{r} {g} {b}"
        );
    }

    #[test]
    fn a_cyanotype_that_did_not_dry_is_pale_in_its_shadows() {
        let wet = Settings {
            paper_reversal: 1.0,
            ..settings(CYANOTYPE)
        };
        let dry = printed(&settings(CYANOTYPE), 0.0).0;
        assert!(printed(&wet, 0.0).0 < 0.75 * dry);
        let [wet, dry] = [wet, settings(CYANOTYPE)].map(|s| printed(&s, 0.6).0);
        assert!(wet > 0.75 * dry, "{wet} {dry}");
    }

    fn settings(paper: usize) -> Settings {
        Settings {
            paper: paper as u32 + 1,
            film_model: FILM_MODEL,
            ..Settings::default()
        }
    }

    #[test]
    fn the_dyes_make_the_greys_and_the_white_of_each_paper() {
        for paper in &PAPERS {
            let table = dyes(paper);
            let white = paper.white();
            for node in 0..DYE_NODES {
                let row = table[node * (1 + DYE_NODES + DYE_NODES * DYE_NODES)];
                let colour: [f64; 3] = std::array::from_fn(|c| f64::from(row[c]).powi(3));
                let density = node as f64 / (DYE_NODES - 1) as f64 * DYE_SPAN;
                let ratio = luminance(colour) / luminance(white);
                assert!(
                    (-ratio.log10() - density).abs() < 0.01,
                    "{} {density}: {ratio}",
                    paper.id
                );
                if paper.image == Image::Dyes {
                    for c in 0..3 {
                        let own = -(colour[c] / white[c]).log10();
                        assert!((own - density).abs() < 0.02, "{} {density} {own}", paper.id);
                    }
                }
            }
        }
    }

    #[test]
    fn the_enlarger_keeps_greys_grey() {
        for row in *CROSSTALK {
            assert!((row.iter().sum::<f64>() - 1.0).abs() < 1e-9, "{row:?}");
        }
        for (layer, row) in CROSSTALK.iter().enumerate() {
            assert!(row[layer] > 0.8, "{:?}", *CROSSTALK);
        }
    }

    #[test]
    fn dye_is_denser_on_paper_than_on_film() {
        let layered = Layered::new();
        // The textbook share of diffuse light that gelatin keeps inside.
        assert!(
            (layered.bounce[0] - 0.6).abs() < 0.03,
            "{}",
            layered.bounce[0]
        );
        let bare = layered.reflect(0.95, 0.0);
        let ratio = (bare / layered.reflect(0.95, 0.05)).log10() / 0.05;
        let deep = (layered.reflect(0.95, 1.0) / layered.reflect(0.95, 1.1)).log10() / 0.1;
        assert!(ratio > 3.0 && (deep - 2.13).abs() < 0.05, "{ratio} {deep}");
    }

    #[test]
    fn more_light_never_prints_lighter() {
        for paper in 0..PAPERS.len() {
            for turn in 0..81 {
                let [a, b, c, d] = [1, 3, 9, 27].map(|place| f64::from(turn / place % 3 - 1));
                let settings = Settings {
                    paper_contrast: a,
                    paper_brightness: b,
                    paper_black: c,
                    paper_tone: d,
                    ..settings(paper)
                };
                let print = print(4000, &settings).unwrap();
                for pair in print.curves.windows(2) {
                    assert!(
                        (0..3).all(|c| pair[1][c] <= pair[0][c] + 1e-6),
                        "{settings:?}"
                    );
                }
            }
        }
    }

    /// Log exposure from 0.04 to 90% of the deepest black, as ISO 6846 has it.
    fn range(contrast: f64) -> f64 {
        let points = graded(contrast);
        exposure_for(&points, 0.9, 1.0) - exposure_for(&points, 0.04 / 2.1, 1.0)
    }

    #[test]
    fn grades_of_silver_paper_have_the_range_of_the_data_sheet() {
        let measured = [1.83, 1.45, 1.14, 0.94, 0.81, 0.63, 0.56];
        for (grade, measured) in measured.into_iter().enumerate() {
            let ours = range(grade as f64 / 3.0 - 1.0);
            assert!((ours - measured).abs() < 0.08, "{grade}: {ours:.2}");
        }
        for step in 0..60 {
            let [soft, hard] = [step, step + 1].map(|step| range(f64::from(step) / 30.0 - 1.0));
            assert!(hard < soft, "{step}");
        }
    }

    #[test]
    fn silver_that_stays_adds_contrast_and_keeps_middle_grey() {
        // Total density of grey light, as the shader adds it.
        let density = |silver: f64, light: f64| {
            let settings = Settings {
                paper_silver: silver,
                ..settings(0)
            };
            let print = print(4000, &settings).unwrap();
            let grade: f64 = print.params.layers[0].iter().map(|&w| f64::from(w)).sum();
            let withheld = grade * printing_density(light);
            let node = (withheld - CURVE_SPAN[0]) * f64::from(print.params.curve_scale);
            let layer = f64::from(print.curves[node.round() as usize][1]);
            layer * (1.0 + f64::from(print.params.silver))
        };
        assert!((density(1.0, GREY) - density(0.0, GREY)).abs() < 0.02);
        assert!(density(1.0, 0.01) > 1.15 * density(0.0, 0.01));
        assert!((density(1.0, 0.9) - density(0.0, 0.9)).abs() < 0.05);
        // Film model 4 does not know the control.
        let early = Settings {
            paper_silver: 1.0,
            film_model: 4,
            ..settings(0)
        };
        assert_eq!(print(4000, &early).unwrap().params.silver, 0.0);
    }

    #[test]
    fn tannin_turns_blue_to_blue_black_and_then_brown() {
        let colour = |tone: f64| {
            let settings = Settings {
                paper_tone: tone,
                ..settings(CYANOTYPE)
            };
            let [r, _, b] = printed(&settings, GREY).1;
            r / b
        };
        let [blue, black, brown] = [0.0, 0.5, 1.0].map(colour);
        assert!(blue < 0.5 && (0.7..1.0).contains(&black) && brown > 1.2);
    }

    #[test]
    fn a_rough_surface_lifts_the_black() {
        let veil = |gloss: f64| {
            let settings = Settings {
                paper_gloss: gloss,
                ..settings(0)
            };
            Surface::new(&PAPERS[0], &settings).veil()
        };
        assert!(veil(1.0) < veil(0.0) && veil(0.0) < veil(-1.0));
        assert!((veil(1.0) - MIRRORED * ROOM).abs() < 1e-3);
        for paper in &PAPERS {
            let own = 2.0 * paper.slope.powi(2);
            assert!(own < paper.roughness.powi(2), "{}", paper.id);
        }
    }

    #[test]
    fn light_spreads_only_as_far_as_the_padding() {
        for size in [100.0, 254.0, 1000.0] {
            let settings = Settings {
                paper_size: size,
                ..settings(8)
            };
            let print = print(8160, &settings).unwrap();
            let reach: f64 = print
                .spreads
                .iter()
                .map(|spread| (4.0 * spread).ceil())
                .sum();
            assert_eq!(padding(8160, &settings), reach as u32);
        }
        assert_eq!(padding(8160, &Settings::default()), 0);
    }

    /// The pipeline keeps prints while the exposure of the film changes.
    #[test]
    fn prints_do_not_depend_on_the_exposure_of_the_film() {
        for film_model in 3..=crate::settings::FILM_MODEL {
            for paper in 1..=PAPERS.len() as u32 {
                let [usual, bright] = [0.0, 1.5].map(|exposure| {
                    let settings = Settings {
                        film_model,
                        paper,
                        paper_strength: 1.0,
                        exposure,
                        ..Settings::default()
                    };
                    let print = print(1600, &settings).expect("a print");
                    let params = bytemuck::bytes_of(&print.params).to_vec();
                    (
                        params,
                        print.curves,
                        print.sheet,
                        print.uneven,
                        print.spreads,
                    )
                });
                assert!(usual == bright, "paper {paper} of film model {film_model}");
            }
        }
    }
}
