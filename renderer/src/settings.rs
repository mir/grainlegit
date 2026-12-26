//! The settings of the film, as edits and exports store them, and the stocks to choose from.

use crate::iron::HUMIDITY;
use crate::mill::Make;
use crate::paper::{Image, PAPERS};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// How a sheet was made, relative to an ordinary one of its kind, which has 1 of each. Each kind uses
/// only some of these.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Making {
    /// Size of the threads of cloth.
    pub threads: f64,
    /// How much the thickness and the dye of the yarn vary.
    pub uneven: f64,
    /// Thick places in the yarn.
    pub slubs: f64,
    /// Small knots in cotton.
    pub neps: f64,
    /// Shade between the threads.
    pub gaps: f64,
    /// Flecks of straw in linen.
    pub straw: f64,
    /// How far cloth is out of shape.
    pub stretch: f64,
    /// Height of its soft wrinkles, since film model 9.
    pub wrinkles: f64,
    /// How far ink runs along the threads.
    pub bleed: f64,
    /// How much brushed fibre covers the weave of wool.
    pub fluff: f64,
    /// Length of its fibres.
    pub length: f64,
    /// How wavy they are.
    pub curl: f64,
    /// How far they stray from the way they were brushed.
    pub tangle: f64,
    /// How much their colours differ.
    pub colours: f64,
    /// Balls of tangled fibre.
    pub pills: f64,
    /// Size of the pattern that a roller leaves in the plastic of a paper.
    pub pattern: f64,
    /// Height of the ripples in gelatin that dried in the air.
    pub ripples: f64,
    /// Distance between them.
    pub ripple: f64,
    /// Height of the finer grain of the surface under the ripples.
    pub tooth: f64,
    /// Height of the marks that felt leaves in rag paper.
    pub marks: f64,
    /// Distance between them.
    pub felt: f64,
    /// Height of its fibres, and how much of a coating they take up.
    pub fibres: f64,
}

impl Default for Making {
    fn default() -> Self {
        Self {
            threads: 1.0,
            uneven: 1.0,
            slubs: 1.0,
            neps: 1.0,
            gaps: 1.0,
            straw: 1.0,
            stretch: 1.0,
            wrinkles: 1.0,
            bleed: 1.0,
            fluff: 1.0,
            length: 1.0,
            curl: 1.0,
            tangle: 1.0,
            colours: 1.0,
            pills: 1.0,
            pattern: 1.0,
            ripples: 1.0,
            ripple: 1.0,
            tooth: 1.0,
            marks: 1.0,
            felt: 1.0,
            fibres: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub grain: f64,
    pub grain_size: f64,
    pub grain_load: f64,
    pub coarse_fraction: f64,
    pub layer_size: [f64; 3],
    pub negative_width: f64,
    pub exposure: f64,
    pub development: f64,
    pub enlargement: f64,
    pub enlarger_blur: f64,
    pub print_exposure: f64,
    pub print_lights: [f64; 3],
    pub print_grain: f64,
    pub scan_blur: f64,
    pub scan_aperture: f64,
    pub grain_colour: f64,
    /// Contrast of the negative's grain around its mean light; 1 is the simulated amount.
    pub grain_strength: f64,
    /// Grain balance from shadows (-1, up to 2× there) to highlights (+1, up to 2× there).
    pub grain_tone: f64,
    /// Blend from the generic negative (0) to the selected stock (1); up to 4 exaggerates the
    /// stock's tone and colour.
    pub stock_strength: f64,
    pub print_medium: u32,
    pub negative_stock: u32,
    /// 1 is the film and lens model of app version 0.19, which edits and exports without this
    /// field keep. 2 is the current film and lens with papers that are tone curves. 3 simulates
    /// the papers. 4 also simulates the chemistry of platinum. 5 corrects it, and has
    /// measured push development, silver that stays in colour paper, and grades of silver paper. 6
    /// makes the sheets as a paper mill does, and prints with the spectra of the film. 7 has stronger
    /// faults of the lens. 8 curls wool much more at the end of the slider, and tears cloth
    /// and wool like sheets that were pulled apart. 9 wrinkles them, draws the loose threads of
    /// cloth, and has finer linen and wool that is felted.
    pub film_model: u32,
    /// The paper of the finished picture, as its place in [crate::PAPERS] plus one. 0 is a scan.
    pub paper: u32,
    /// Blend from the scan (0) to the paper (1), and beyond.
    pub paper_strength: f64,
    pub paper_contrast: f64,
    pub paper_brightness: f64,
    /// From the deepest black (-1) to a faded one (+1).
    pub paper_black: f64,
    /// From cold (-1) to warm (+1).
    pub paper_tone: f64,
    /// Length of the longer side of the print, in millimetres.
    pub paper_size: f64,
    /// Relief of the paper's surface; 1 is that of the paper.
    pub paper_texture: f64,
    /// From a matte surface (-1) to a polished one (+1).
    pub paper_gloss: f64,
    /// Grain of the paper's own emulsion; 1 is the simulated amount.
    pub paper_grain: f64,
    /// Share of palladium in a platinum print.
    pub paper_palladium: f64,
    /// Relative humidity of a platinum print when it is exposed, in percent.
    pub paper_humidity: f64,
    /// How much of its silver a colour paper keeps, from none (0) to all of it (1), as when the
    /// bleach is skipped.
    pub paper_silver: f64,
    /// How a rag paper was pressed: smooth between hot plates (-1), as it is made (0), or barely (+1).
    pub paper_press: f64,
    /// Patches and strokes of the brush in a coating by hand; 1 is a careful one.
    pub paper_coating: f64,
    /// How the sheet was made.
    pub making: Making,
    /// The colour filter in front of a black-and-white film, as its place in [FILTERS].
    pub filter: u32,
}

/// A colour filter for black-and-white film.
pub struct Filter {
    pub id: &'static str,
    pub name: &'static str,
    /// What it does to a picture.
    pub effect: &'static str,
    /// The share of red, green and blue light that it lets through. Estimates.
    light: [f64; 3],
}

const fn filter(
    id: &'static str,
    name: &'static str,
    effect: &'static str,
    light: [f64; 3],
) -> Filter {
    Filter {
        id,
        name,
        effect,
        light,
    }
}

/// Saved edits hold the id, but [Settings::filter] is the place in this list, so only append.
pub static FILTERS: [Filter; 5] = [
    filter(
        "none",
        "None",
        "All colours as the film sees them",
        [1.0; 3],
    ),
    filter(
        "yellow",
        "Yellow",
        "Slightly darker skies",
        [1.0, 0.92, 0.25],
    ),
    filter(
        "orange",
        "Orange",
        "Darker skies, clearer skin",
        [1.0, 0.5, 0.06],
    ),
    filter("red", "Red", "Almost black skies", [1.0, 0.1, 0.02]),
    filter(
        "green",
        "Green",
        "Lighter leaves, darker lips",
        [0.3, 1.0, 0.3],
    ),
];

pub const FILM_MODEL: u32 = 10;

#[derive(Deserialize, Serialize)]
pub struct Stock {
    pub id: String,
    pub name: String,
    /// The top of this stock's strength slider, and the strength its picker preview uses. Stocks
    /// whose look is already strong blow out well before 4.
    #[serde(default = "full_strength_range")]
    pub max_strength: f64,
    /// How strongly a black-and-white film responds to red, green and blue light.
    #[serde(default)]
    pub spectrum: Option<[f64; 3]>,
}

fn full_strength_range() -> f64 {
    4.0
}

pub fn negative_stocks() -> &'static [Stock] {
    #[derive(Deserialize)]
    struct Profiles {
        negative_stocks: Vec<Stock>,
    }

    static STOCKS: OnceLock<Vec<Stock>> = OnceLock::new();
    STOCKS.get_or_init(|| {
        serde_json::from_str::<Profiles>(include_str!("../../profiles/emulsions.json"))
            .expect("bundled emulsion profiles")
            .negative_stocks
    })
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            grain: 1.0,
            grain_size: 1.0,
            grain_load: 1.0,
            coarse_fraction: -1.0,
            layer_size: [1.0; 3],
            negative_width: 36.0,
            exposure: 0.0,
            development: 0.0,
            enlargement: 6.0,
            enlarger_blur: 0.0,
            print_exposure: 0.0,
            print_lights: [0.0; 3],
            print_grain: 1.0,
            scan_blur: 0.0,
            scan_aperture: 1.0,
            grain_colour: 1.0,
            grain_strength: 1.0,
            grain_tone: 0.0,
            stock_strength: 1.0,
            print_medium: 0,
            negative_stock: 0,
            film_model: 1,
            paper: 0,
            paper_strength: 1.0,
            paper_contrast: 0.0,
            paper_brightness: 0.0,
            paper_black: 0.0,
            paper_tone: 0.0,
            paper_size: 254.0,
            paper_texture: 1.0,
            paper_gloss: 0.0,
            paper_grain: 1.0,
            paper_palladium: 0.0,
            paper_humidity: HUMIDITY,
            paper_silver: 0.0,
            paper_press: 0.0,
            paper_coating: 1.0,
            making: Making::default(),
            filter: 0,
        }
    }
}

impl Settings {
    pub fn effective_negative_stock(&self) -> u32 {
        // Without its strength, a black-and-white film is still black and white.
        if self.stock_strength == 0.0 && self.spectrum().is_none() {
            0
        } else {
            self.negative_stock
        }
    }

    /// Whether this is the film model of app version 0.19.
    pub fn legacy(&self) -> bool {
        self.film_model < 2
    }

    /// The share of red, green and blue light in the exposure of a black-and-white film, through
    /// its filter. A filter changes colours and leaves greys alone, as if the exposure made up for
    /// it. None for a colour film.
    pub fn spectrum(&self) -> Option<[f64; 3]> {
        let stock = negative_stocks().get(self.negative_stock.checked_sub(1)? as usize)?;
        let filter = FILTERS.get(self.filter as usize).unwrap_or(&FILTERS[0]);
        let film = stock.spectrum?;
        let light: [f64; 3] = std::array::from_fn(|i| film[i] * filter.light[i]);
        let sum: f64 = light.iter().sum();
        Some(light.map(|share| share / sum))
    }

    /// Whether development, silver and iron follow the measurements that film model 5 brought.
    pub fn measured(&self) -> bool {
        self.film_model >= 5
    }

    /// Whether sheets are made as a paper mill does, and the enlarger has the spectra of real dyes.
    pub fn milled(&self) -> bool {
        self.film_model >= 6
    }

    /// Whether the faults of the lens are strong enough to see at a glance.
    pub fn strong_lens(&self) -> bool {
        self.film_model >= 7
    }

    /// Whether wool with more curl than usual has ringlets.
    pub fn ringlets(&self) -> bool {
        self.film_model >= 8
    }

    /// Whether cloth and wool tear like sheets that were pulled apart.
    pub fn stretches(&self) -> bool {
        self.film_model >= 8
    }

    /// Whether cloth is limp and wrinkles, its loose threads are drawn one by one, linen is finer,
    /// and wool is felted.
    pub fn limp(&self) -> bool {
        self.film_model >= 9
    }

    /// Whether the print is on a bare sheet of rag paper, which only a press has smoothed.
    pub fn on_rag(&self) -> bool {
        let paper = PAPERS.get((self.paper as usize).wrapping_sub(1));
        self.milled()
            && self.darkroom()
            && paper.is_some_and(|paper| matches!(paper.make, Make::Rag { .. }))
    }

    /// Whether the scan is printed on paper, or changed by the controls of the print.
    pub fn prints(&self) -> bool {
        (self.paper != 0 && self.paper_strength > 0.0)
            || self.paper_contrast != 0.0
            || self.paper_brightness != 0.0
            || self.paper_black != 0.0
            || self.paper_tone != 0.0
    }

    /// Whether the print is simulated, instead of a tone curve on the scan.
    pub fn darkroom(&self) -> bool {
        self.film_model >= 3
            && self.print_medium == 0
            && self.paper != 0
            && self.paper_strength > 0.0
    }

    /// Whether the print is made with iron, and its chemistry is simulated.
    pub fn iron(&self) -> bool {
        self.film_model >= 4
            && self.darkroom()
            && PAPERS
                .get(self.paper as usize - 1)
                .is_some_and(|paper| paper.iron)
    }

    /// Whether the print is on a colour paper that can keep its silver.
    pub fn keeps_silver(&self) -> bool {
        let paper = PAPERS.get((self.paper as usize).wrapping_sub(1));
        self.measured()
            && self.darkroom()
            && paper.is_some_and(|paper| paper.image == Image::Dyes && paper.coated)
    }

    /// These settings with the default print, for what does not depend on it.
    pub fn without_print(self) -> Self {
        let scan = Self::default();
        Self {
            paper: scan.paper,
            paper_strength: scan.paper_strength,
            paper_contrast: scan.paper_contrast,
            paper_brightness: scan.paper_brightness,
            paper_black: scan.paper_black,
            paper_tone: scan.paper_tone,
            paper_size: scan.paper_size,
            paper_texture: scan.paper_texture,
            paper_gloss: scan.paper_gloss,
            paper_grain: scan.paper_grain,
            paper_palladium: scan.paper_palladium,
            paper_humidity: scan.paper_humidity,
            paper_silver: scan.paper_silver,
            paper_press: scan.paper_press,
            paper_coating: scan.paper_coating,
            making: scan.making,
            ..self
        }
    }

    pub fn bypass(&self) -> bool {
        self.grain <= 1e-6
            && self.effective_negative_stock() == 0
            && self.exposure == 0.0
            && self.development == 0.0
            && self.print_medium == 0
            && self.scan_blur == 0.0
            && self.scan_aperture == 1.0
            && !self.prints()
    }
}

#[cfg(test)]
mod tests {
    use super::{Settings, negative_stocks};

    #[test]
    fn bundled_stock_ids_match_renderer_order() {
        let stocks = negative_stocks();
        let stock_ids: Vec<_> = stocks.iter().map(|stock| stock.id.as_str()).collect();
        assert_eq!(
            stock_ids,
            [
                "portra-400",
                "gold-200",
                "ektar-100",
                "vision3-500t",
                "portra-160",
                "portra-800",
                "ultramax-400",
                "superia-xtra-400",
                "tri-x-400",
                "t-max-400",
                "t-max-p3200",
            ]
        );

        let capped: Vec<_> = stocks
            .iter()
            .filter(|stock| stock.max_strength != 4.0)
            .map(|stock| (stock.id.as_str(), stock.max_strength))
            .collect();
        let mono = ["tri-x-400", "t-max-400", "t-max-p3200"];
        let expected = [&["vision3-500t", "portra-800"][..], &mono].concat();
        assert_eq!(
            capped,
            expected.iter().map(|id| (*id, 2.0)).collect::<Vec<_>>()
        );
        for stock in stocks {
            assert_eq!(stock.spectrum.is_some(), mono.contains(&&*stock.id));
        }
    }

    #[test]
    fn stock_strength_defaults_to_full_in_saved_edits() {
        let mut settings: Settings =
            serde_json::from_str(r#"{"negative_stock":1,"grain":0}"#).unwrap();
        assert_eq!(settings.stock_strength, 1.0);
        assert!(!settings.bypass());
        settings.stock_strength = 0.0;
        assert!(settings.bypass());
    }
}
