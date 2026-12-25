//! The chemistry of prints made with iron: platinum, palladium and cyanotype.
//!
//! The paper is soaked with an iron(III) oxalate. Ultraviolet light turns it into iron(II), which
//! reduces a salt of platinum or palladium to metal, or makes Prussian blue from ferricyanide. The
//! new image shades the iron below it, so shadows slow down while highlights catch up.
//!
//! The sources are Mike Ware's *Platinomicon* (2017) and *Cyanomicon* (2020). The constants marked
//! as fitted follow his step tablets, which the tests at the end hold.

use std::f64::consts::LN_10;

/// What the iron makes the image of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Process {
    /// Platinum, palladium or both.
    Metal,
    Cyanotype,
}

/// Humidity of the paper when it is exposed at which the step tablets were fitted, in percent.
pub const HUMIDITY: f64 = 55.0;

/// Depths of the coating, which light reaches one after the other.
const SLABS: usize = 16;
/// Log doses of a [Response], relative to what turns 63% of the iron at the top.
const DOSES: usize = 281;
const FIRST_DOSE: f64 = -4.0;
const DOSE_STEP: f64 = 0.025;

/// Absorbance at 365 nm of a coating with 7.5 mmol of iron(III) oxalate per square metre, and of
/// the ferricyanide in one for cyanotypes.
const OXALATE: f64 = 0.82;
const FERRICYANIDE: f64 = 0.3;
/// Absorbance at 365 nm of the image, by the density with which it is seen. That light passes the
/// image twice. Metal absorbs a little more in the ultraviolet, and Prussian blue less.
const METAL_SHADE: f64 = 0.6;
const BLUE_SHADE: f64 = 0.175;
/// RMS of how unevenly fibres take up the coating, in its logarithm.
pub const UNEVENNESS: f64 = 0.2;
/// How much of the image the parts of a paper hold, and the share of such parts.
pub type Parts = [[f64; 2]; 5];
/// How much of the image each part of the paper holds, relative to the mean, and the share of such
/// parts. Fibres take up the coating unevenly, with an RMS of 0.2 in its logarithm. Fitted, one
/// value for all processes. The nodes are those of Gauss and Hermite.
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

/// How Prussian blue forms and bleaches.
struct Blue {
    /// Density of all the blue that a coating can make, if it were spread evenly. Fitted.
    most: f64,
    /// Iron(II) prefers ferricyanide, which makes Prussian blue, by this factor over a full
    /// conversion. Fitted.
    rate: f64,
    /// The same for Prussian blue, which becomes Prussian white, relative to `rate`.
    bleach: f64,
}

/// The bleaching leaves as much blue, 31% once all the iron is used, as in a fit to the curves that
/// Tomoda measured on blueprint paper during and after the exposure (1955).
const BLUE: Blue = Blue {
    most: 3.612,
    rate: 4.675,
    bleach: 0.325,
};
/// Of film model 4, where the bleaching was a guess.
const EARLY_BLUE: Blue = Blue {
    most: 3.484,
    rate: 6.46,
    bleach: 0.6,
};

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
    pub process: Process,
    /// Share of palladium, from 0 to 1.
    pub palladium: f64,
    /// Relative humidity of the paper, in percent.
    pub humidity: f64,
    /// How much metal or ferricyanide is in the coating, relative to a normal one.
    pub coat: f64,
    /// Whether it is as in film model 4.
    pub early: bool,
}

/// What a slab holds after a share of its iron has been reduced, relative to all it can hold.
struct Slab {
    /// Image that is there while the light is on, and shades what is below.
    shading: f64,
    image: f64,
    white: f64,
    ferricyanide: f64,
}

impl Sheet {
    fn blue(&self) -> &'static Blue {
        if self.early { &EARLY_BLUE } else { &BLUE }
    }

    fn slab(&self, reduced: f64) -> Slab {
        match self.process {
            Process::Metal => {
                let platinum =
                    reduced * reduced * (1.0 + PLATINUM_DELAY) / (reduced + PLATINUM_DELAY);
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
                    white: 0.0,
                    ferricyanide: 0.0,
                }
            }
            Process::Cyanotype => {
                let &Blue { most, rate, bleach } = self.blue();
                let bleach = bleach * rate;
                let ferricyanide = (-rate * reduced).exp();
                let blue = rate / (bleach - rate) * (ferricyanide - (-bleach * reduced).exp());
                Slab {
                    shading: BLUE_SHADE * most * blue,
                    image: most * (1.0 - ferricyanide),
                    white: most * (1.0 - ferricyanide - blue),
                    ferricyanide,
                }
            }
        }
    }

    /// Exposes the sheet to every dose.
    pub fn expose(&self) -> Response {
        let dose = |node: usize| 10_f64.powf(FIRST_DOSE + DOSE_STEP * node as f64);
        let filter = match self.process {
            Process::Metal => 0.0,
            Process::Cyanotype => FERRICYANIDE,
        };
        let depth = LN_10 / SLABS as f64;
        // The iron(III) that is left after some more light, by the law of Beer and Lambert.
        let exposed = |iron: &[f64; SLABS], from: &[f64; SLABS], dose: f64| {
            let mut above = 0.0;
            std::array::from_fn(|i| {
                let slab = self.slab(1.0 - iron[i]);
                let absorbed = depth
                    * (OXALATE * iron[i] + self.coat * (filter * slab.ferricyanide + slab.shading));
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
                let mut sum = [0.0; 2];
                for iron in iron {
                    let slab = self.slab(1.0 - iron);
                    sum[0] += slab.image;
                    sum[1] += slab.white;
                }
                sum.map(|sum| self.coat * sum / SLABS as f64)
            })
            .collect();
        Response(nodes)
    }

    /// The image as its substances, for its density: the metal or Prussian blue, then what looks
    /// brown, then iron tannate. `tone` goes from cold (-1) to warm (+1).
    ///
    /// Metal particles stay small, and brown, where there is little water or little metal. A bath
    /// of tannin turns Prussian blue into iron tannate, which is a blue-black like that of iron
    /// gall ink. It turns brown with age, or in tea, which also stains.
    pub fn inks(&self, density: f64, tone: f64) -> [f64; 3] {
        let [brown, tannate] = match self.process {
            Process::Metal => [self.fine(density, tone), 0.0],
            Process::Cyanotype if self.early => [0.9 * tone.max(0.0), 0.0],
            Process::Cyanotype => {
                let bath = 2.0 * tone.max(0.0);
                let brown = (bath - 1.0).max(0.0);
                [brown, bath.min(1.0) - brown]
            }
        };
        let [brown, tannate] = [brown, tannate].map(|share| density * share);
        [density - brown - tannate, brown, tannate]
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

/// The image by log dose: its density once the print is dry, and the part of it that was
/// Prussian white when the light went out. Air turns that blue again within a day.
pub struct Response(Vec<[f64; 2]>);

impl Response {
    pub const DOSES: [f64; 2] = [FIRST_DOSE, FIRST_DOSE + DOSE_STEP * (DOSES - 1) as f64];

    pub fn at(&self, dose: f64) -> [f64; 2] {
        let node = ((dose - FIRST_DOSE) / DOSE_STEP).clamp(0.0, (DOSES - 1) as f64 - 1e-9);
        let [low, high] = [self.0[node as usize], self.0[node as usize + 1]];
        std::array::from_fn(|i| low[i] + (high[i] - low[i]) * node.fract())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed(density: f64) -> f64 {
        through(&UNEVEN, density)
    }

    const PLATINUM: Sheet = Sheet {
        process: Process::Metal,
        palladium: 0.0,
        humidity: HUMIDITY,
        coat: 1.0,
        early: false,
    };
    const PALLADIUM: Sheet = Sheet {
        palladium: 1.0,
        ..PLATINUM
    };
    const CYANOTYPE: Sheet = Sheet {
        process: Process::Cyanotype,
        ..PLATINUM
    };

    /// Density over the base as a densitometer sees it, with light from a matte surface.
    fn measured(density: f64, veil: f64) -> f64 {
        -((passed(density) + veil) / (1.0 + veil)).log10()
    }

    fn compare(sheet: Sheet, veil: f64, speed: f64, steps: &[(f64, f64)]) {
        let response = sheet.expose();
        for &(exposure, density) in steps {
            let ours = measured(response.at(exposure - speed)[0], veil);
            assert!(
                (ours - density).abs() < 0.035,
                "{sheet:?} at {exposure}: {ours:.3}, not {density}"
            );
        }
    }

    /// Log exposure from 0.04 over the base to 90% of the deepest black, as Ware measures it.
    fn range(sheet: Sheet, veil: f64) -> f64 {
        let response = sheet.expose();
        let density = |dose: f64| measured(response.at(dose)[0], veil);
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
        // Figure 7.1 of the Cyanomicon, developed in acid, in red light.
        let cyanotype = [
            (-2.67, 0.045),
            (-2.34, 0.115),
            (-2.03, 0.23),
            (-1.70, 0.415),
            (-1.36, 0.70),
            (-1.05, 1.0),
            (-0.75, 1.24),
            (-0.44, 1.40),
            (-0.1, 1.435),
        ];
        compare(CYANOTYPE, 0.031, -0.665, &cyanotype);
        let early = Sheet {
            early: true,
            ..CYANOTYPE
        };
        compare(early, 0.031, -0.538, &cyanotype);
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
        let cyanotype = range(CYANOTYPE, 0.031);
        assert!((2.1..2.4).contains(&cyanotype), "{cyanotype}");
    }

    #[test]
    fn the_coating_absorbs_as_much_as_a_real_one() {
        // The Cyanomicon has 65% of the light at 365 nm absorbed by the oxalate.
        let all = OXALATE + FERRICYANIDE;
        let share = (1.0 - 10_f64.powf(-all)) * OXALATE / all;
        assert!((share - 0.65).abs() < 0.03, "{share}");
    }

    #[test]
    fn only_a_cyanotype_reverses_and_only_in_its_shadows() {
        let response = CYANOTYPE.expose();
        let blue = |dose: f64| {
            let [image, white] = response.at(dose);
            image - white
        };
        assert!(blue(0.0) > blue(-1.0) && blue(1.0) < 0.8 * blue(0.25));
        let slab = CYANOTYPE.slab(1.0);
        let left = (slab.image - slab.white) / BLUE.most;
        assert!((left - 0.31).abs() < 0.01, "{left}");
        // On his paper, which holds less blue, the density fell from 0.90 to 0.62.
        let doses = (0..DOSES).map(|node| FIRST_DOSE + DOSE_STEP * node as f64);
        let most = doses.map(blue).fold(0.0, f64::max);
        let [most, later] = [most, blue(2.0)].map(|density| measured(density, 0.031));
        assert!((0.6..0.8).contains(&(later / most)), "{most} {later}");
        let response = PALLADIUM.expose();
        for node in 0..DOSES {
            assert_eq!(response.at(FIRST_DOSE + DOSE_STEP * node as f64)[1], 0.0);
        }
    }

    #[test]
    fn more_light_never_makes_less_image() {
        for palladium in [0.0, 0.5, 1.0] {
            for humidity in [32.0, 55.0, 80.0] {
                for coat in [0.6, 1.0, 1.15] {
                    for process in [Process::Metal, Process::Cyanotype] {
                        let sheet = Sheet {
                            process,
                            palladium,
                            humidity,
                            coat,
                            early: false,
                        };
                        let Response(nodes) = sheet.expose();
                        for pair in nodes.windows(2) {
                            assert!(pair[1][0] >= pair[0][0] - 1e-9, "{sheet:?}");
                            assert!(pair[1][1] >= -1e-9 && pair[1][1] <= pair[1][0]);
                        }
                    }
                }
            }
        }
    }
}
