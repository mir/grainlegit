//! The settings of the film, as edits and exports store them, and the stocks to choose from.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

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
    /// field keep. 2 is the current one.
    pub film_model: u32,
}

pub const FILM_MODEL: u32 = 2;

#[derive(Deserialize, Serialize)]
pub struct Stock {
    pub id: String,
    pub name: String,
    /// The top of this stock's strength slider, and the strength its picker preview uses. Stocks
    /// whose look is already strong blow out well before 4.
    #[serde(default = "full_strength_range")]
    pub max_strength: f64,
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
        }
    }
}

impl Settings {
    pub fn effective_negative_stock(&self) -> u32 {
        if self.stock_strength == 0.0 {
            0
        } else {
            self.negative_stock
        }
    }

    /// Whether this is the film model of app version 0.19.
    pub fn legacy(&self) -> bool {
        self.film_model < 2
    }

    pub fn bypass(&self) -> bool {
        self.grain <= 1e-6
            && self.effective_negative_stock() == 0
            && self.exposure == 0.0
            && self.development == 0.0
            && self.print_medium == 0
            && self.scan_blur == 0.0
            && self.scan_aperture == 1.0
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
            ]
        );

        let capped: Vec<_> = stocks
            .iter()
            .filter(|stock| stock.max_strength != 4.0)
            .map(|stock| (stock.id.as_str(), stock.max_strength))
            .collect();
        assert_eq!(capped, [("vision3-500t", 2.0), ("portra-800", 2.0)]);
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
