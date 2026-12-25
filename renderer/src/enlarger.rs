//! How the light of an enlarger carries the colours of a negative to a paper. Since film model 6.
//!
//! Each wavelength of the lamp passes the orange mask and the three dyes of the film, and exposes
//! the layers of the paper that are sensitive to it. Dyes and layers overlap, so a layer sees more
//! of the wrong dye the denser its own one is. A matrix can't say that, so this is a table.
//!
//! The spectra are those of Kodak Portra 400 (E-4050, January 2025), and the paper is Kodak Portra
//! Endura (E-4021, October 2003), both read off the vector drawings of the data sheets. All colour
//! films print with the dyes of Portra.

use crate::darkroom::{CROSSTALK, SENSITIVITY, halogen, wavelength};
use std::sync::LazyLock;

/// Characteristic curves of the red, green and blue layer: log exposure, and density above the
/// base. The first and last rows only round off the curves.
pub const CURVES: [[(f64, f64); 20]; 3] = {
    const EXPOSURE: [f64; 20] = [
        -2.15, -1.95, -1.85, -1.75, -1.65, -1.55, -1.45, -1.35, -1.25, -1.15, -1.05, -0.95, -0.85,
        -0.75, -0.65, -0.55, -0.45, -0.35, -0.15, 0.2,
    ];
    const DENSITY: [[f64; 20]; 3] = [
        [
            0.0, 0.004, 0.010, 0.025, 0.057, 0.122, 0.235, 0.404, 0.630, 0.907, 1.212, 1.513,
            1.784, 2.005, 2.167, 2.281, 2.362, 2.417, 2.488, 2.53,
        ],
        [
            0.0, 0.004, 0.011, 0.024, 0.053, 0.110, 0.212, 0.365, 0.570, 0.825, 1.119, 1.411,
            1.676, 1.892, 2.062, 2.194, 2.298, 2.375, 2.488, 2.56,
        ],
        [
            0.0, 0.004, 0.011, 0.027, 0.057, 0.117, 0.223, 0.388, 0.612, 0.891, 1.212, 1.522,
            1.797, 2.011, 2.158, 2.255, 2.314, 2.347, 2.382, 2.40,
        ],
    ];
    let mut curves = [[(0.0, 0.0); 20]; 3];
    let mut layer = 0;
    while layer < 3 {
        let mut point = 0;
        while point < 20 {
            curves[layer][point] = (EXPOSURE[point], DENSITY[layer][point]);
            point += 1;
        }
        layer += 1;
    }
    curves
};

/// Density of the film where no light fell, from 400 to 730 nm: the orange mask. Above 700 nm, the
/// chart ends.
const MASK: [f64; 34] = [
    0.697, 0.675, 0.740, 0.795, 0.818, 0.816, 0.801, 0.783, 0.766, 0.745, 0.759, 0.789, 0.742,
    0.661, 0.625, 0.604, 0.578, 0.521, 0.425, 0.318, 0.241, 0.205, 0.194, 0.190, 0.189, 0.196,
    0.202, 0.210, 0.216, 0.221, 0.221, 0.221, 0.221, 0.221,
];

/// Density of the cyan, magenta and yellow dye at some wavelength, for a unit at its peak.
///
/// The data sheet has only the sum of the three, for a grey. These bell curves, with their peak and
/// their widths below and above it, add up to that sum less the mask with an RMS error of 0.008. The
/// mask fades where dye forms, so they are the dyes as the mask corrects them.
fn dye(layer: usize, at: f64) -> f64 {
    let (peak, below, above) = [
        (706.3, 78.8, 80.0),
        (542.6, 34.3, 25.7),
        (449.6, 47.9, 36.6),
    ][layer];
    let width = if at < peak { below } else { above };
    (-0.5 * ((at - peak) / width).powi(2)).exp()
}

/// Log exposure that dyes keep from each layer of the paper.
fn blocked(dyes: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|layer| {
        let [mut clear, mut passed] = [0.0; 2];
        for (band, sensitivity) in SENSITIVITY[layer].iter().enumerate() {
            let at = wavelength(band);
            let light = halogen(at) * 10_f64.powf(sensitivity - MASK[band]);
            let density: f64 = (0..3).map(|i| dyes[i] * dye(i, at)).sum();
            clear += light;
            passed += light * 10_f64.powf(-density);
        }
        (clear / passed).log10()
    })
}

/// The dyes of a middle grey, in the units of [reach].
const GREY: f64 = 0.45;

type Matrix = [[f64; 3]; 3];

/// The dyes that a film forms, by the density of its layers.
///
/// The layers of a real film have different contrasts, so that a grey prints grey, and its couplers
/// hold back the other layers, so that colours print pure. How far they go is an estimate, the
/// same as for older film models: around a middle grey, the print has the colours of [CROSSTALK].
static COUPLERS: LazyLock<Matrix> = LazyLock::new(|| {
    const STEP: f64 = 0.01;
    let mut seen: Matrix = [[0.0; 3]; 3];
    for film in 0..3 {
        let [low, high] = [-STEP, STEP].map(|step| {
            let mut dyes = [GREY; 3];
            dyes[film] += step;
            blocked(dyes)
        });
        for paper in 0..3 {
            seen[paper][film] = (high[paper] - low[paper]) / (2.0 * STEP);
        }
    }
    let inverse = inverse(&seen);
    std::array::from_fn(|row| {
        std::array::from_fn(|c| (0..3).map(|i| inverse[row][i] * CROSSTALK[i][c]).sum())
    })
});

pub fn inverse(matrix: &Matrix) -> Matrix {
    let minor = |row: usize, column: usize| {
        let at = |r: usize, c: usize| matrix[(row + r) % 3][(column + c) % 3];
        at(1, 1) * at(2, 2) - at(1, 2) * at(2, 1)
    };
    let determinant: f64 = (0..3).map(|c| matrix[0][c] * minor(0, c)).sum();
    std::array::from_fn(|row| std::array::from_fn(|c| minor(c, row) / determinant))
}

/// What the spectra add to [CROSSTALK], for the density of the film's layers times the grade.
pub fn beyond(film: [f64; 3]) -> [f64; 3] {
    let weigh =
        |matrix: &Matrix, row: usize| -> f64 { (0..3).map(|c| matrix[row][c] * film[c]).sum() };
    let exposure = blocked(std::array::from_fn(|row| weigh(&COUPLERS, row)));
    std::array::from_fn(|row| exposure[row] - weigh(&CROSSTALK, row))
}

/// Nodes along each side of [table], and the densities that they reach from and to.
pub const NODES: usize = 25;
pub const REACH: [f64; 2] = [-0.3, 2.4];

/// [beyond] for every mix of densities.
pub fn table() -> Vec<[f32; 4]> {
    let density = |node: usize| REACH[0] + (REACH[1] - REACH[0]) * node as f64 / (NODES - 1) as f64;
    (0..NODES.pow(3))
        .map(|node| {
            let film = [node % NODES, node / NODES % NODES, node / NODES / NODES].map(density);
            let [r, g, b] = beyond(film).map(|value| value as f32);
            [r, g, b, 0.0]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_around_grey_print_as_before() {
        let grey = beyond([GREY / 0.95; 3]);
        for layer in 0..3 {
            let step = 0.02;
            let mut film = [GREY / 0.95; 3];
            film[layer] += step;
            let change = beyond(film);
            for paper in 0..3 {
                let more = (change[paper] - grey[paper]) / step;
                assert!(more.abs() < 0.03, "{layer} {paper}: {more}");
            }
        }
    }

    #[test]
    fn dense_dyes_leak_more_into_the_wrong_layer() {
        // The green layer of the paper sees some of the yellow dye.
        let leak = |density: f64| {
            let [more, less] =
                [0.01, -0.01].map(|step| blocked([density, density, density + step])[1]);
            (more - less) / 0.02
        };
        assert!(leak(1.4) > 1.2 * leak(0.1), "{} {}", leak(0.1), leak(1.4));
    }

    #[test]
    fn the_curves_only_rise() {
        for curve in CURVES {
            assert!(curve.windows(2).all(|p| p[1].0 > p[0].0 && p[1].1 > p[0].1));
        }
    }
}
