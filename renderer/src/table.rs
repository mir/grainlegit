//! The colour of the table that a print lies on.
//!
//! It is a plain paint: a grey, warmer or cooler, with some dye in it. The amounts were chosen by eye.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Table {
    /// The sRGB code value of its brightest channel, from black (0) to white (1). It stays the same
    /// whatever the colour is.
    pub light: f64,
    /// From cool (-1) over a plain grey (0) to warm (+1).
    pub warmth: f64,
    /// How much dye is in it, from none (0) to full (1), and its hue in OKLCh, in degrees.
    pub colour: f64,
    pub hue: f64,
}

/// An off-white.
impl Default for Table {
    fn default() -> Self {
        Self {
            light: 233.0 / 255.0,
            warmth: 0.15,
            colour: 0.0,
            hue: 250.0,
        }
    }
}

/// How much of the middle and of the far end of the spectrum the warmest and the coolest table take
/// away, as densities to the base e.
const WARMTH: [f64; 2] = [0.195502, 0.661183];
/// Lightness and chroma of the dyes in OKLCh, before they are made as light as they can be.
const DYE: [f64; 2] = [0.65, 0.15];
/// The least light that a dye leaves. None is pure.
const LEAST: f64 = 0.03;

impl Table {
    /// The share of red, green and blue light that it reflects.
    pub(crate) fn reflects(&self) -> [f64; 3] {
        let [middle, far] = WARMTH.map(|density| (-density * self.warmth.abs()).exp());
        let grey = if self.warmth < 0.0 {
            [far, middle, 1.0]
        } else {
            [1.0, middle, far]
        };
        let dye = dye(self.hue);
        // Twice the dye takes away the same share twice.
        let paint: [f64; 3] = std::array::from_fn(|i| grey[i] * dye[i].powf(self.colour.max(0.0)));
        let brightest = paint.into_iter().fold(0.0, f64::max);
        let light = linear(self.light.clamp(0.0, 1.0));
        paint.map(|share| light * share / brightest)
    }

    /// Its sRGB code values, from 0 to 1.
    pub fn codes(&self) -> [f32; 3] {
        self.reflects().map(|light| {
            let code = if light <= 0.003_130_8 {
                12.92 * light
            } else {
                1.055 * light.powf(1.0 / 2.4) - 0.055
            };
            code as f32
        })
    }
}

fn linear(code: f64) -> f64 {
    if code <= 0.04045 {
        code / 12.92
    } else {
        ((code + 0.055) / 1.055).powf(2.4)
    }
}

/// The light that a full dye of this hue leaves.
fn dye(hue: f64) -> [f64; 3] {
    let [lightness, chroma] = DYE;
    let (sin, cos) = hue.to_radians().sin_cos();
    let [a, b] = [chroma * cos, chroma * sin];
    // Björn Ottosson's OKLab to linear sRGB.
    let l = (lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m = (lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s = (lightness - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
    ]
    .map(|light| light.max(LEAST))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(table: Table) -> [u8; 3] {
        table.codes().map(|code| (255.0 * code).round() as u8)
    }

    #[test]
    fn it_can_be_what_there_was_to_choose_from() {
        let grey = |light, warmth| Table {
            light,
            warmth,
            ..Table::default()
        };
        for (table, before) in [
            (Table::default(), [233, 230, 223_u8]),
            (grey(1.0, 0.0), [255, 255, 255]),
            (grey(43.0 / 255.0, 0.35), [43, 40, 38]),
        ] {
            let now = bytes(table);
            let apart = now.into_iter().zip(before).map(|(a, b)| a.abs_diff(b));
            // Only the dark one is not quite the same.
            let most = if table.light < 0.5 { 2 } else { 0 };
            assert!(apart.max() <= Some(most), "{now:?} for {before:?}");
        }
    }

    #[test]
    fn each_control_does_what_it_says() {
        let plain = Table {
            warmth: 0.0,
            ..Table::default()
        };
        let [red, _, blue] = Table {
            warmth: 1.0,
            ..plain
        }
        .codes();
        assert!(red > blue + 0.15);
        let [red, _, blue] = Table {
            warmth: -1.0,
            ..plain
        }
        .codes();
        assert!(blue > red + 0.15);
        for hue in (0..=360).step_by(5) {
            let mut before = 0.0;
            for step in 0..=10 {
                let table = Table {
                    colour: f64::from(step) / 10.0,
                    hue: hue.into(),
                    ..Table::default()
                };
                let codes = table.codes();
                let most = codes.into_iter().fold(0.0, f32::max);
                let least = codes.into_iter().fold(1.0, f32::min);
                assert!((f64::from(most) - table.light).abs() < 1e-5, "{hue}");
                if table.colour > 0.2 {
                    assert!(most - least > before, "{hue} {step}");
                }
                before = most - least;
            }
            assert!(before > 0.35, "{hue}: {before}");
        }
        let black = Table {
            light: 0.0,
            colour: 1.0,
            ..plain
        };
        assert_eq!(bytes(black), [0; 3]);
    }
}
