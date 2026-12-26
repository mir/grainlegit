//! The chemistry of prints made with iron: platinum and palladium.
//!
//! The paper is soaked with an iron(III) oxalate. Ultraviolet light turns it into iron(II), which
//! reduces a salt of platinum or palladium to metal. The new image shades the iron below it, so shadows slow down while highlights catch up.
//!
//! The source is Mike Ware's *Platinomicon* (2017). The constants marked as fitted follow his step
//! tablets, which the tests at the end hold.

use std::f64::consts::LN_10;

/// Humidity of the paper when it is exposed at which the step tablets were fitted, in percent.
pub const HUMIDITY: f64 = 55.0;

/// Depths of the coating, which light reaches one after the other.
const SLABS: usize = 16;
/// Log doses of a [Response], relative to what turns 63% of the iron at the top.
const DOSES: usize = 281;
const FIRST_DOSE: f64 = -4.0;
const DOSE_STEP: f64 = 0.025;

/// Absorbance at 365 nm of a coating with 7.5 mmol of iron(III) oxalate per square metre.
const OXALATE: f64 = 0.82;
/// Absorbance at 365 nm of the image, by the density with which it is seen. That light passes the
/// image twice, and metal absorbs a little more in the ultraviolet.
const METAL_SHADE: f64 = 0.6;
/// RMS of how unevenly fibres take up the coating, in its logarithm.
pub const UNEVENNESS: f64 = 0.2;
/// How much of the image the parts of a paper hold, and the share of such parts.
pub type Parts = [[f64; 2]; 5];
/// How much of the image each part of the paper holds, relative to the mean, and the share of such
/// parts. Fibres take up the coating unevenly, with an RMS of 0.2 in its logarithm. Fitted, one
/// value for both metals. The nodes are those of Gauss and Hermite.
const UNEVEN: Parts = [
    [0.241298, 0.011257],
    [0.481751, 0.222076],
    [0.899391, 0.533334],
    [1.679092, 0.222076],
    [3.352296, 0.011257],
];

/// Density of all the image that a coating can make, if it were spread evenly. Fitted.
const PLATINUM_MOST: f64 = 3.342;
const PALLADIUM_MOST: f64 = 2.761;
/// Platinum takes two electrons, and loses iron(II) to side reactions while there is little of it.
/// This is how much holds it back. Palladium reacts at once. Fitted.
const PLATINUM_DELAY: f64 = 0.12;

/// Humidity in percent, and how many log units of exposure platinum and palladium gain in the
/// developer. In damp paper, the whole image forms in the light. Platinomicon, table 7.1.
const DEVELOPMENT: [[f64; 3]; 3] = [[32.0, 0.9, 0.4], [55.0, 0.3, 0.2], [80.0, 0.0, 0.0]];
/// Share of particles so small that they look brown, at the same humidities. Estimates, from
/// Ware's names of the colours and photographs of step tablets by the National Gallery of Art.
const FINE: [[f64; 3]; 3] = [[32.0, 0.25, 0.6], [55.0, 0.15, 0.28], [80.0, 0.05, 0.1]];
/// Of film model 4, from the names alone.
const EARLY_FINE: [[f64; 3]; 3] = [[32.0, 0.3, 0.9], [55.0, 0.18, 0.5], [80.0, 0.05, 0.1]];

/// The platinum and palladium columns of a table at some humidity.
fn at_humidity(table: &[[f64; 3]; 3], humidity: f64) -> [f64; 2] {
    let upper = if humidity < table[1][0] { 1 } else { 2 };
    let [low, high] = [table[upper - 1], table[upper]];
    let t = ((humidity - low[0]) / (high[0] - low[0])).clamp(0.0, 1.0);
    [1, 2].map(|metal| low[metal] + (high[metal] - low[metal]) * t)
}

/// A sheet and how it is worked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    /// Share of palladium, from 0 to 1.
    pub palladium: f64,
    /// Relative humidity of the paper, in percent.
    pub humidity: f64,
    /// How much metal is in the coating, relative to a normal one.
    pub coat: f64,
    /// Whether it is as in film model 4.
    pub early: bool,
}

/// What a slab holds after a share of its iron has been reduced, relative to all it can hold.
struct Slab {
    /// Image that is there while the light is on, and shades what is below.
    shading: f64,
    image: f64,
}

impl Sheet {
    fn slab(&self, reduced: f64) -> Slab {
        let platinum = reduced * reduced * (1.0 + PLATINUM_DELAY) / (reduced + PLATINUM_DELAY);
        // Both metals form side by side.
        let [printed_pt, printed_pd] =
            at_humidity(&DEVELOPMENT, self.humidity).map(|gain| 10_f64.powf(-gain));
        let [pt, pd] = [
            (1.0 - self.palladium) * platinum * PLATINUM_MOST,
            self.palladium * reduced * PALLADIUM_MOST,
        ];
        Slab {
            shading: METAL_SHADE * (pt * printed_pt + pd * printed_pd),
            image: pt + pd,
        }
    }

    /// Exposes the sheet to every dose.
    pub fn expose(&self) -> Response {
        let dose = |node: usize| 10_f64.powf(FIRST_DOSE + DOSE_STEP * node as f64);
        let depth = LN_10 / SLABS as f64;
        // The iron(III) that is left after some more light, by the law of Beer and Lambert.
        let exposed = |iron: &[f64; SLABS], from: &[f64; SLABS], dose: f64| {
            let mut above = 0.0;
            std::array::from_fn(|i| {
                let slab = self.slab(1.0 - iron[i]);
                let absorbed = depth * (OXALATE * iron[i] + self.coat * slab.shading);
                let light = (-above - 0.5 * absorbed).exp();
                above += absorbed;
                from[i] * (-light * dose).exp()
            })
        };
        let mut iron = [1.0; SLABS];
        let mut before = 0.0;
        let nodes = (0..DOSES)
            .map(|node| {
                let step = dose(node) - before;
                before = dose(node);
                let halfway = exposed(&iron, &iron, 0.5 * step);
                iron = exposed(&halfway, &iron, step);
                let sum: f64 = iron.iter().map(|iron| self.slab(1.0 - iron).image).sum();
                self.coat * sum / SLABS as f64
            })
            .collect();
        Response(nodes)
    }

    /// The image as its substances, for its density: the metal, and then what looks brown. `tone`
    /// goes from cold (-1) to warm (+1).
    ///
    /// Metal particles stay small, and brown, where there is little water or little metal.
    pub fn inks(&self, density: f64, tone: f64) -> [f64; 2] {
        let brown = density * self.fine(density, tone);
        [density - brown, brown]
    }

    /// The share of metal in particles so fine that they look brown.
    fn fine(&self, density: f64, tone: f64) -> f64 {
        let table = if self.early { &EARLY_FINE } else { &FINE };
        let [pt, pd] = at_humidity(table, self.humidity);
        let fine = pt + (pd - pt) * self.palladium;
        let fine = if tone > 0.0 {
            fine + 0.5 * tone
        } else {
            fine * (1.0 + tone)
        };
        let light = 1.0 - (density / (PLATINUM_MOST * self.coat)).min(1.0);
        (fine * (1.0 + 0.5 * light)).clamp(0.0, 1.0)
    }
}

/// The parts of a paper where a print shows some of the unevenness, so that less is left between
/// its pixels. `shown` is an RMS, as [UNEVENNESS] is.
pub fn hidden_parts(shown: f64) -> Parts {
    if shown == 0.0 {
        return UNEVEN;
    }
    let spread = LN_10 * (UNEVENNESS * UNEVENNESS - shown * shown).max(0.0).sqrt();
    // The nodes of [UNEVEN], as multiples of its spread.
    let nodes = [-2.856_970, -1.355_626, 0.0, 1.355_626, 2.856_970];
    std::array::from_fn(|i| {
        let amount = (nodes[i] * spread - 0.5 * spread * spread).exp();
        [amount, UNEVEN[i][1]]
    })
}

/// Light that comes back through an image of some mean density. More gets out between the fibres
/// that hold little of it, so a print looks lighter than its density, and its colours less pure.
pub fn through(parts: &Parts, density: f64) -> f64 {
    parts
        .iter()
        .map(|[amount, share]| share * (-LN_10 * amount * density).exp())
        .sum()
}

/// The density of the image by log dose, once the print is dry.
pub struct Response(Vec<f64>);

impl Response {
    pub const DOSES: [f64; 2] = [FIRST_DOSE, FIRST_DOSE + DOSE_STEP * (DOSES - 1) as f64];

    pub fn at(&self, dose: f64) -> f64 {
        let node = ((dose - FIRST_DOSE) / DOSE_STEP).clamp(0.0, (DOSES - 1) as f64 - 1e-9);
        let [low, high] = [self.0[node as usize], self.0[node as usize + 1]];
        low + (high - low) * node.fract()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed(density: f64) -> f64 {
        through(&UNEVEN, density)
    }

    const PLATINUM: Sheet = Sheet {
        palladium: 0.0,
        humidity: HUMIDITY,
        coat: 1.0,
        early: false,
    };
    const PALLADIUM: Sheet = Sheet {
        palladium: 1.0,
        ..PLATINUM
    };

    /// Density over the base as a densitometer sees it, with light from a matte surface.
    fn measured(density: f64, veil: f64) -> f64 {
        -((passed(density) + veil) / (1.0 + veil)).log10()
    }

    fn compare(sheet: Sheet, veil: f64, speed: f64, steps: &[(f64, f64)]) {
        let response = sheet.expose();
        for &(exposure, density) in steps {
            let ours = measured(response.at(exposure - speed), veil);
            assert!(
                (ours - density).abs() < 0.035,
                "{sheet:?} at {exposure}: {ours:.3}, not {density}"
            );
        }
    }

    /// Log exposure from 0.04 over the base to 90% of the deepest black, as Ware measures it.
    fn range(sheet: Sheet, veil: f64) -> f64 {
        let response = sheet.expose();
        let density = |dose: f64| measured(response.at(dose), veil);
        let find = |target: f64| {
            let [mut low, mut high] = Response::DOSES;
            for _ in 0..40 {
                let middle = 0.5 * (low + high);
                if density(middle) < target {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            low
        };
        find(0.9 * density(Response::DOSES[1])) - find(0.04)
    }

    #[test]
    fn step_tablets_match_the_published_ones() {
        // Read off figure 11.3 of the Platinomicon, less the density of the paper.
        let platinum = [
            (1.2, 0.035),
            (1.5, 0.165),
            (1.8, 0.41),
            (2.1, 0.69),
            (2.4, 1.01),
            (2.7, 1.235),
            (3.0, 1.338),
        ];
        compare(PLATINUM, 0.036, 2.124, &platinum);
        let palladium = [
            (0.6, 0.03),
            (0.9, 0.08),
            (1.2, 0.16),
            (1.5, 0.30),
            (1.8, 0.505),
            (2.1, 0.735),
            (2.4, 0.965),
            (2.7, 1.16),
            (3.0, 1.297),
        ];
        compare(PALLADIUM, 0.036, 2.047, &palladium);
    }

    #[test]
    fn humidity_changes_the_range_as_published() {
        // Table 7.1 of the Platinomicon. Only the step tablets at 55% were fitted.
        for (sheet, ranges) in [(PLATINUM, [1.5, 1.5, 1.8]), (PALLADIUM, [2.0, 2.2, 2.4])] {
            for (humidity, expected) in [32.0, 55.0, 80.0].into_iter().zip(ranges) {
                let ours = range(Sheet { humidity, ..sheet }, 0.036);
                assert!((ours - expected).abs() < 0.2, "{humidity}: {ours:.2}");
            }
        }
    }

    #[test]
    fn more_light_never_makes_less_image() {
        for palladium in [0.0, 0.5, 1.0] {
            for humidity in [32.0, 55.0, 80.0] {
                for coat in [0.6, 1.0, 1.15] {
                    let sheet = Sheet {
                        palladium,
                        humidity,
                        coat,
                        early: false,
                    };
                    let Response(nodes) = sheet.expose();
                    for pair in nodes.windows(2) {
                        assert!(pair[1] >= pair[0] - 1e-9, "{sheet:?}");
                    }
                }
            }
        }
    }
}
