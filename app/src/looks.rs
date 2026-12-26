//! Ready-made combinations of film, lens and print.

use crate::edit::{Edit, Tool};
use grainlegit_renderer::{FILTERS, PAPERS, negative_stocks};

pub struct Look {
    pub name: &'static str,
    /// Ids, as saved edits have them.
    stock: &'static str,
    filter: &'static str,
    paper: &'static str,
    /// Changes from the defaults, in this order: some defaults depend on the tools before.
    values: &'static [(Tool, f32)],
}

const fn look(
    name: &'static str,
    stock: &'static str,
    paper: &'static str,
    values: &'static [(Tool, f32)],
) -> Look {
    Look {
        name,
        stock,
        filter: "none",
        paper,
        values,
    }
}

const fn filtered(filter: &'static str, look: Look) -> Look {
    Look { filter, ..look }
}

/// The look of photos that have no edit yet, which leaves them as they are.
pub const CLEAN: usize = 0;

/// At most as many as the painter has thumbnails.
pub static LOOKS: [Look; 22] = [
    look("Clean", "generic", "none", &[(Tool::Grain, 0.0)]),
    look(
        "Natural",
        "portra-400",
        "soft",
        &[(Tool::StockStrength, 1.0)],
    ),
    look(
        "Golden",
        "gold-200",
        "warm",
        &[(Tool::StockStrength, 1.2), (Tool::PaperTone, 0.2)],
    ),
    look(
        "Overcast",
        "superia-xtra-400",
        "soft",
        &[(Tool::PaperTone, -0.35), (Tool::PaperContrast, -0.1)],
    ),
    look(
        "Smooth",
        "t-max-400",
        "warm-fibre",
        &[(Tool::PaperContrast, -0.1), (Tool::PaperBrightness, 0.1)],
    ),
    look(
        "Portrait",
        "portra-160",
        "soft",
        &[
            (Tool::StockStrength, 1.5),
            (Tool::PaperContrast, -0.1),
            (Tool::PaperBrightness, 0.2),
            (Tool::PaperTone, 0.1),
        ],
    ),
    look(
        "Airy",
        "portra-400",
        "soft",
        &[
            (Tool::StockStrength, 1.0),
            (Tool::CameraExposure, 0.4),
            (Tool::PaperContrast, -0.15),
            (Tool::PaperBrightness, 0.25),
            (Tool::PaperBlack, 0.15),
        ],
    ),
    look(
        "Vivid",
        "ektar-100",
        "gloss",
        &[(Tool::StockStrength, 1.0), (Tool::PaperContrast, -0.15)],
    ),
    look(
        "Summer",
        "ultramax-400",
        "warm",
        &[
            (Tool::StockStrength, 1.3),
            (Tool::PaperContrast, 0.15),
            (Tool::PaperBrightness, 0.1),
        ],
    ),
    look(
        "Faded",
        "superia-xtra-400",
        "matte",
        &[(Tool::PaperBlack, 0.3), (Tool::PaperTone, 0.15)],
    ),
    look("Cinema", "vision3-500t", "cinema", &[]),
    look(
        "Night",
        "vision3-500t",
        "cinema",
        &[
            (Tool::LensGlow, 0.45),
            (Tool::PaperTone, -0.3),
            (Tool::PaperContrast, 0.15),
        ],
    ),
    look(
        "Dream",
        "portra-160",
        "soft",
        &[
            (Tool::LensAperture, 1.8),
            (Tool::LensGlow, 0.6),
            (Tool::LensVignette, -0.8),
            (Tool::PaperBrightness, 0.2),
            (Tool::PaperBlack, 0.2),
        ],
    ),
    look("Silver", "portra-800", "silver", &[]),
    look("Classic", "tri-x-400", "fibre", &[]),
    filtered(
        "red",
        look(
            "Storm",
            "tri-x-400",
            "fibre",
            &[(Tool::PaperContrast, 0.45)],
        ),
    ),
    look(
        "Gritty",
        "t-max-p3200",
        "fibre",
        &[
            (Tool::GrainSize, 1.58),
            (Tool::Development, 1.0),
            (Tool::PaperContrast, 0.5),
        ],
    ),
    look("Platinum", "t-max-400", "platinum", &[]),
    look(
        "Palladium",
        "t-max-400",
        "platinum",
        &[(Tool::PaperPalladium, 1.0)],
    ),
    filtered(
        "green",
        look(
            "Antique",
            "tri-x-400",
            "platinum",
            &[
                (Tool::LensAperture, 2.0),
                (Tool::LensVignette, -1.5),
                (Tool::PaperPalladium, 0.8),
                (Tool::PaperHumidity, 40.0),
            ],
        ),
    ),
    look("Blueprint", "t-max-400", "cyanotype", &[]),
    look(
        "Tannin",
        "t-max-400",
        "cyanotype",
        &[(Tool::PaperTone, 0.5)],
    ),
];

fn stock(id: &str) -> usize {
    let place = negative_stocks().iter().position(|stock| stock.id == id);
    place.map_or(0, |place| place + 1)
}

/// A setting of a look at no strength, where the photo is as it came from the camera. The further
/// the look is from it, the more its slider moves the setting. What the look leaves alone stays.
fn weakest(tool: Tool, full: f32) -> f32 {
    match tool {
        Tool::StockStrength
        | Tool::CameraExposure
        | Tool::Development
        | Tool::Grain
        | Tool::LensGlow
        | Tool::PaperStrength
        | Tool::PaperContrast
        | Tool::PaperBrightness
        | Tool::PaperBlack
        | Tool::PaperTone => 0.0,
        Tool::GrainSize => 0.5,
        // Stopped down, a lens has no faults. Opening it brings them out, each as much as the look
        // has of it. Most looks leave it stopped down.
        Tool::LensAperture => tool.spec().max,
        // What kind of film and lens it is.
        _ => full,
    }
}

/// A setting on the way from its weakest value (0) to that of the look (1), and beyond.
fn at_strength(tool: Tool, full: f32, strength: f32) -> f32 {
    let weakest = weakest(tool, full);
    if strength == 1.0 || weakest == full {
        full
    } else if matches!(tool, Tool::GrainSize | Tool::LensAperture) {
        weakest * (full / weakest).powf(strength)
    } else {
        weakest + (full - weakest) * strength
    }
}

impl Edit {
    /// Takes the film, lens and print of a look. The adjustments and the crop stay.
    pub fn with_look(&self, look: usize) -> Self {
        let Look {
            stock: film,
            filter,
            paper,
            values,
            ..
        } = &LOOKS[look];
        let mut edit = Self::plain();
        edit.look = Some(look);
        edit.balance = self.balance;
        edit.curves = self.curves;
        edit.geometry = self.geometry;
        edit.mounted = self.mounted;
        edit.stock = stock(film);
        edit.filter = FILTERS.iter().position(|f| f.id == *filter).unwrap_or(0);
        edit.paper = PAPERS
            .iter()
            .position(|p| p.id == *paper)
            .map_or(0, |p| p + 1);
        for &tool in Tool::ALL
            .iter()
            .filter(|tool| tool.adjusts() || tool.mounts())
        {
            edit.set(tool, self.get(tool));
        }
        for &(tool, value) in *values {
            edit.set(tool, value);
        }
        edit
    }

    /// The settings of a look at a strength.
    fn look_settings(&self, look: usize, strength: f32) -> Vec<(Tool, f32)> {
        let full = self.with_look(look);
        let setting = |&tool: &Tool| {
            let value = at_strength(tool, full.get(tool), strength);
            (tool, value.clamp(tool.spec().min, full.top(tool)))
        };
        Tool::ALL.iter().map(setting).collect()
    }

    /// Moves the settings of its look to another strength, except those that were changed since.
    pub fn with_look_strength(&self, strength: f32) -> Self {
        let Some(look) = self.look() else {
            return self.clone();
        };
        let before = self.look_settings(look, self.get(Tool::LookStrength));
        let after = self.look_settings(look, strength);
        let mut edit = self.clone();
        for ((tool, before), (_, after)) in before.into_iter().zip(after) {
            if self.get(tool) == before {
                edit.set(tool, after);
            }
        }
        edit.with(Tool::LookStrength, strength)
    }

    /// The look that it began with, unless it has another film, filter or paper by now.
    pub fn look(&self) -> Option<usize> {
        self.look.filter(|&look| {
            let full = self.with_look(look);
            [full.stock, full.filter, full.paper] == [self.stock, self.filter, self.paper]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_name_what_exists_and_differ() {
        for (index, look) in LOOKS.iter().enumerate() {
            let edit = Edit::plain().with_look(index);
            assert_eq!(edit.look(), Some(index), "{}", look.name);
            assert_eq!(edit.stock > 0, look.stock != "generic", "{}", look.name);
            assert_eq!(edit.paper > 0, look.paper != "none", "{}", look.name);
            assert_eq!(FILTERS[edit.filter].id, look.filter, "{}", look.name);
            assert_eq!(Edit::restore(&edit.save()), Some(edit), "{}", look.name);
        }
        assert_eq!(Edit::default().look(), Some(CLEAN));
    }

    #[test]
    fn clean_leaves_the_photo_alone_until_it_gets_a_film() {
        let clean = Edit::default();
        assert!(clean.native().film.bypass());
        assert_eq!(clean.native().lens, Default::default());
        assert_eq!(clean.clone().with_stock(0), clean);
        assert_eq!(clean.with_stock(1).get(Tool::Grain), 1.0);
        // Without grain by choice, it stays so with another film.
        let smooth = Edit::plain().with_look(1).with(Tool::Grain, 0.0);
        assert_eq!(smooth.with_stock(2).get(Tool::Grain), 0.0);
    }

    #[test]
    fn a_look_keeps_the_adjustments_and_the_crop() {
        let mut edit = Edit::plain()
            .with_look(1)
            .with(Tool::Exposure, 0.5)
            .with(Tool::Sharpen, 1.0)
            .with(Tool::GrainTone, 0.5);
        edit.geometry.turns = 1;
        let next = edit.with_look(5);
        assert_eq!(next.get(Tool::Exposure), 0.5);
        assert_eq!(next.get(Tool::Sharpen), 1.0);
        assert_eq!(next.get(Tool::GrainTone), 0.0);
        assert_eq!(next.geometry, edit.geometry);
        assert_eq!(next.look(), Some(5));
        assert_eq!(next.with_stock(0).look(), None);
    }

    #[test]
    fn the_strength_of_a_look_moves_its_settings() {
        for (index, look) in LOOKS.iter().enumerate() {
            let full = Edit::plain().with_look(index);
            let none = full.with_look_strength(0.0);
            let native = none.native();
            assert_eq!(native.lens, Default::default(), "{}", look.name);
            assert_eq!(native.film.grain, 0.0);
            assert!(!native.film.prints(), "{}", look.name);
            // Black-and-white film has no colours at any strength.
            assert_eq!(native.film.bypass(), !full.is_mono(), "{}", look.name);
            let half = none.with_look_strength(0.5);
            assert!(half.get(Tool::GrainSize) < full.get(Tool::GrainSize));
            assert_eq!(half.get(Tool::Grain), 0.5 * full.get(Tool::Grain));
            assert_eq!(Edit::restore(&half.save()).as_ref(), Some(&half));
            assert_eq!(half.with_look_strength(1.0), full, "{}", look.name);
            for &tool in Tool::ALL {
                let strong = full.with_look_strength(1.5).get(tool);
                assert!((tool.spec().min..=full.top(tool)).contains(&strong));
            }
        }
    }

    #[test]
    fn the_strength_of_a_look_moves_only_what_it_changes_and_as_much() {
        for (index, look) in LOOKS.iter().enumerate() {
            let full = Edit::plain().with_look(index);
            let [weak, strong] = [0.5, 1.5].map(|strength| full.with_look_strength(strength));
            for tool in [
                Tool::LensAperture,
                Tool::LensGlow,
                Tool::CameraExposure,
                Tool::Development,
                Tool::PaperContrast,
                Tool::PaperBrightness,
                Tool::PaperTone,
            ] {
                let [weak, full, strong] = [&weak, &full, &strong].map(|edit| edit.get(tool));
                let untouched = full == Edit::plain().get(tool);
                assert_eq!(weak == full, untouched, "{}: {tool:?}", look.name);
                assert_eq!(strong == full, untouched, "{}: {tool:?}", look.name);
            }
            if full.native().lens == Default::default() {
                assert_eq!(strong.native().lens, Default::default(), "{}", look.name);
            }
        }
        let brightness = |name: &str| {
            let look = LOOKS.iter().position(|look| look.name == name).unwrap();
            let full = Edit::plain().with_look(look);
            let half = full.with_look_strength(0.5);
            full.get(Tool::PaperBrightness) - half.get(Tool::PaperBrightness)
        };
        assert!(brightness("Airy") > 2.0 * brightness("Summer"));
    }

    #[test]
    fn the_strength_of_a_look_leaves_what_was_changed_since() {
        let changed = Edit::plain()
            .with_look(1)
            .with(Tool::LensGlow, 0.8)
            .with(Tool::Exposure, 0.5);
        let half = changed.with_look_strength(0.5);
        assert_eq!(half.get(Tool::LensGlow), 0.8);
        assert_eq!(half.get(Tool::Exposure), 0.5);
        assert_eq!(half.get(Tool::PaperStrength), 0.5);
        assert_eq!(half.with_look_strength(1.0), changed);
    }
}
