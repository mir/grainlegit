//! Ready-made combinations of film, lens and print.

use crate::edit::{Edit, Tool};
use grainlegit_renderer::{FILTERS, PAPERS, negative_stocks};

/// How the print of a look is folded.
#[derive(Clone, Copy)]
struct Crease {
    /// As a place in [grainlegit_renderer::FOLDS].
    folds: u32,
    /// Also for folds that are added later.
    thickness: f32,
    wear: f32,
}

const fn folded(folds: u32, thickness: f32, wear: f32) -> Crease {
    Crease {
        folds,
        thickness,
        wear,
    }
}

const fn flat(thickness: f32, wear: f32) -> Crease {
    folded(0, thickness, wear)
}

const fn half(thickness: f32, wear: f32) -> Crease {
    folded(1, thickness, wear)
}

const fn quarter(thickness: f32, wear: f32) -> Crease {
    folded(2, thickness, wear)
}

const fn diagonal(thickness: f32, wear: f32) -> Crease {
    folded(3, thickness, wear)
}

pub struct Look {
    pub name: &'static str,
    /// Ids, as saved edits have them.
    stock: &'static str,
    filter: &'static str,
    paper: &'static str,
    crease: Crease,
    /// Changes from the defaults, in this order: some defaults depend on the tools before.
    values: &'static [(Tool, f32)],
}

const fn look(
    name: &'static str,
    stock: &'static str,
    paper: &'static str,
    crease: Crease,
    values: &'static [(Tool, f32)],
) -> Look {
    Look {
        name,
        stock,
        filter: "none",
        paper,
        crease,
        values,
    }
}

const fn filtered(filter: &'static str, look: Look) -> Look {
    Look { filter, ..look }
}

/// The look of photos that have no edit yet, which leaves them as they are.
pub const CLEAN: usize = 0;

/// At most as many as the painter has thumbnails.
pub static LOOKS: [Look; 20] = [
    look(
        "Clean",
        "generic",
        "none",
        flat(0.42, 0.35),
        &[(Tool::Grain, 0.0)],
    ),
    look(
        "Natural",
        "portra-400",
        "cinema",
        flat(0.42, 0.3),
        &[
            (Tool::StockStrength, 1.0),
            (Tool::PaperContrast, -0.3),
            (Tool::PaperBrightness, 0.15),
            (Tool::PaperBlack, 0.1),
            (Tool::PaperTone, -0.4),
        ],
    ),
    look(
        "Golden",
        "gold-200",
        "cinema",
        diagonal(0.3, 0.22),
        &[
            (Tool::StockStrength, 1.2),
            (Tool::PaperContrast, -0.15),
            (Tool::PaperBrightness, 0.15),
            (Tool::PaperBlack, 0.4),
            (Tool::PaperTone, 0.45),
        ],
    ),
    look(
        "Overcast",
        "superia-xtra-400",
        "wool",
        flat(0.42, 0.2),
        &[(Tool::PaperTone, -0.35), (Tool::PaperContrast, -0.1)],
    ),
    look(
        "Smooth",
        "t-max-400",
        "fibre",
        flat(0.35, 0.15),
        &[
            (Tool::PaperContrast, -0.3),
            (Tool::PaperBlack, -0.3),
            (Tool::PaperTone, 0.3),
        ],
    ),
    look(
        "Portrait",
        "portra-160",
        "cinema",
        flat(0.35, 0.1),
        &[
            (Tool::StockStrength, 1.5),
            (Tool::PaperContrast, -0.4),
            (Tool::PaperBrightness, 0.35),
            (Tool::PaperBlack, 0.1),
            (Tool::PaperTone, -0.3),
        ],
    ),
    look(
        "Airy",
        "portra-400",
        "linen",
        flat(0.3, 0.18),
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
        flat(0.35, 0.25),
        &[(Tool::StockStrength, 1.0), (Tool::PaperContrast, -0.15)],
    ),
    look(
        "Summer",
        "ultramax-400",
        "cotton",
        flat(0.3, 0.2),
        &[
            (Tool::StockStrength, 1.3),
            (Tool::PaperTone, 0.25),
            (Tool::PaperContrast, 0.15),
            (Tool::PaperBrightness, 0.1),
        ],
    ),
    look(
        "Faded",
        "superia-xtra-400",
        "linen",
        flat(0.3, 0.3),
        &[(Tool::PaperBlack, 0.3), (Tool::PaperTone, 0.15)],
    ),
    look("Cinema", "vision3-500t", "cinema", flat(0.42, 0.3), &[]),
    look(
        "Night",
        "vision3-500t",
        "cinema",
        half(0.3, 0.2),
        &[
            (Tool::LensGlow, 0.45),
            (Tool::PaperTone, -0.3),
            (Tool::PaperContrast, 0.15),
        ],
    ),
    look(
        "Dream",
        "portra-160",
        "wool",
        flat(0.42, 0.2),
        &[
            (Tool::LensAperture, 1.8),
            (Tool::LensGlow, 0.6),
            (Tool::LensVignette, -0.8),
            (Tool::PaperBrightness, 0.2),
            (Tool::PaperBlack, 0.2),
        ],
    ),
    look(
        "Silver",
        "portra-800",
        "cinema",
        diagonal(0.3, 0.25),
        &[
            (Tool::PaperSilver, 1.0),
            (Tool::PaperContrast, -0.15),
            (Tool::PaperBrightness, 0.15),
            (Tool::PaperBlack, -0.15),
            (Tool::PaperTone, -0.45),
        ],
    ),
    look("Classic", "tri-x-400", "fibre", half(0.3, 0.2), &[]),
    filtered(
        "red",
        look(
            "Storm",
            "tri-x-400",
            "fibre",
            quarter(0.3, 0.3),
            &[(Tool::PaperContrast, 0.45)],
        ),
    ),
    look(
        "Gritty",
        "t-max-p3200",
        "cotton",
        flat(0.3, 0.3),
        &[
            (Tool::GrainSize, 1.58),
            (Tool::Development, 1.0),
            (Tool::PaperContrast, 0.5),
        ],
    ),
    look("Platinum", "t-max-400", "platinum", flat(0.42, 0.3), &[]),
    look(
        "Palladium",
        "t-max-400",
        "platinum",
        half(0.3, 0.18),
        &[(Tool::PaperPalladium, 1.0)],
    ),
    filtered(
        "green",
        look(
            "Antique",
            "tri-x-400",
            "platinum",
            quarter(0.3, 0.32),
            &[
                (Tool::LensAperture, 2.0),
                (Tool::LensVignette, -1.5),
                (Tool::PaperPalladium, 0.8),
                (Tool::PaperHumidity, 40.0),
            ],
        ),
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

/// Turns the folds and tears of one print into those of another look. Doing it again turns them back,
/// so a look always has the same ones, whichever looks were chosen before it.
fn reroll(look: Option<usize>) -> u32 {
    (look.unwrap_or(CLEAN) as u32).wrapping_mul(0x9e37_79b9)
}

/// The border and the number of big tears that come with a look. The border is in the middle of its
/// slider. Clean leaves the photo as it is, and a border that is added to it brings a tear.
fn framing(look: Option<usize>) -> [(Tool, f32); 2] {
    let (border, tears) = match look {
        None | Some(CLEAN) => (0.0, Tool::Tears.spec().initial),
        Some(_) => (Tool::Border.spec().max / 2.0, 0.0),
    };
    [(Tool::Border, border), (Tool::Tears, tears)]
}

impl Edit {
    /// Takes the film, lens and print of a look. The adjustments and the crop stay, and so do a
    /// border and a number of tears that were chosen by hand. Each look has folds and tears of its
    /// own.
    pub fn with_look(&self, look: usize) -> Self {
        let Look {
            stock: film,
            filter,
            paper,
            crease,
            values,
            ..
        } = &LOOKS[look];
        let mut edit = Self::plain();
        edit.look = Some(look);
        edit.balance = self.balance;
        edit.curves = self.curves;
        edit.geometry = self.geometry;
        edit.mounted = self.mounted;
        let other = reroll(self.look) ^ reroll(Some(look));
        edit.mounted.folded ^= other;
        edit.mounted.torn ^= other;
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
        // Looks had no border for a while, so an edit without one may only be older.
        let bare = framing(None)
            .iter()
            .all(|&(tool, value)| self.get(tool) == value);
        for ((tool, before), (_, after)) in framing(self.look).into_iter().zip(framing(Some(look)))
        {
            if bare || self.get(tool) == before {
                edit.set(tool, after);
            }
        }
        for &(tool, value) in *values {
            edit.set(tool, value);
        }
        edit.mounted.folds = crease.folds;
        edit.set(Tool::FoldThickness, crease.thickness);
        edit.set(Tool::FoldWear, crease.wear);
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

    /// What it was before anything was changed by hand: its look, at the strength that it has now.
    pub fn untouched(&self) -> Self {
        let plain = Self::plain();
        match self.look {
            Some(look) => plain
                .with_look(look)
                .with_look_strength(self.get(Tool::LookStrength)),
            None => plain,
        }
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
            if ["cotton", "linen", "wool"].contains(&look.paper) {
                assert_eq!(look.crease.folds, 0, "{} is on fabric", look.name);
            }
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
    fn each_look_folds_and_tears_in_its_own_way() {
        let mut edit = Edit::plain()
            .with_look(1)
            .with(Tool::Border, 12.0)
            .with(Tool::Tears, 3.0);
        edit.mounted.folded = 5;
        edit.mounted.torn = 8;
        let all: Vec<_> = (0..LOOKS.len()).map(|look| edit.with_look(look)).collect();
        for (index, one) in all.iter().enumerate() {
            let mount = one.native().mount;
            assert_eq!(mount.tears, 3);
            assert!(mount.thickness < 0.6, "{}", LOOKS[index].name);
            for other in &all[..index] {
                let other = other.native().mount;
                assert!(mount.folded != other.folded && mount.torn != other.torn);
            }
            // Whichever look was there before.
            for (look, other) in all.iter().enumerate() {
                assert_eq!(&one.with_look(look), other);
            }
        }
        assert_eq!(all[1].mounted, edit.mounted);
        for folds in 0..4 {
            assert!(all.iter().any(|edit| edit.mounted.folds == folds));
        }
        // Wool does not keep a fold.
        for edit in &all {
            assert!(edit.mounted.folds == 0 || edit.native().film.print.creases());
        }
    }

    #[test]
    fn looks_bring_a_border_unless_one_was_chosen() {
        let framed = |edit: &Edit| [edit.get(Tool::Border), edit.get(Tool::Tears)];
        let clean = Edit::default();
        assert_eq!(framed(&clean), [0.0, 1.0]);
        for look in 1..LOOKS.len() {
            let edit = clean.with_look(look);
            assert_eq!(framed(&edit), [10.0, 0.0], "{}", LOOKS[look].name);
            assert!(edit.get(Tool::FoldWear) <= 0.35, "{}", LOOKS[look].name);
            assert_eq!(edit.with_look(CLEAN), clean);
        }
        let edit = clean.with_look(1);
        let [none, wide] = [0.0, 15.0].map(|border| edit.clone().with(Tool::Border, border));
        assert_eq!(framed(&none.with_look(2)), [0.0, 0.0]);
        assert_eq!(framed(&wide.with_look(2)), [15.0, 0.0]);
        let dustless = edit.clone().with(Tool::Dust, 0.0);
        assert_eq!(dustless.with_look(2).get(Tool::Dust), 0.0);
        let torn = edit.clone().with(Tool::Tears, 3.0);
        assert_eq!(framed(&torn.with_look(2)), [10.0, 3.0]);
        // From when looks had no border. It gets one with the next look, but not by itself.
        let older = none.with(Tool::Tears, 1.0);
        assert_eq!(framed(&Edit::restore(&older.save()).unwrap()), [0.0, 1.0]);
        assert_eq!(framed(&older.with_look_strength(0.5)), [0.0, 1.0]);
        assert_eq!(framed(&older.with_look(2)), [10.0, 0.0]);
    }

    #[test]
    fn the_strength_of_a_look_moves_its_settings() {
        for (index, look) in LOOKS.iter().enumerate() {
            let full = Edit::plain().with_look(index);
            let none = full.with_look_strength(0.0);
            let native = none.native();
            assert_eq!(native.lens, Default::default(), "{}", look.name);
            assert_eq!(native.film.clouds.grain, 0.0);
            assert!(!native.film.print.prints(), "{}", look.name);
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
