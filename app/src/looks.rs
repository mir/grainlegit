//! Ready-made combinations of film, lens and print.

use crate::edit::{Edit, Follows, Tool, usual_glow};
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

/// The border of a look, in millimetres, and what happened to its print, 1 for the usual amount.
#[derive(Clone, Copy)]
struct Wear {
    border: f32,
    dust: f32,
    marks: f32,
    tears: f32,
}

/// Clean has no print. This is what one gets that is made from it by hand.
const OWN: Wear = Wear {
    border: 0.0,
    dust: 1.0,
    marks: 1.0,
    tears: 1.0,
};
/// Fresh from the lab, and cut to the picture.
const BARE: Wear = Wear {
    border: 0.0,
    dust: 0.0,
    marks: 0.0,
    tears: 0.0,
};
/// The same with its border.
const FRESH: Wear = Wear {
    border: 10.0,
    ..BARE
};
const HANDLED: Wear = Wear {
    dust: 0.5,
    marks: 0.6,
    ..FRESH
};
const WORN: Wear = Wear {
    dust: 1.5,
    marks: 1.6,
    ..FRESH
};
const TORN: Wear = Wear { tears: 1.0, ..WORN };

pub struct Look {
    pub name: &'static str,
    /// Ids, as saved edits have them.
    stock: &'static str,
    filter: &'static str,
    paper: &'static str,
    wear: Wear,
    crease: Crease,
    /// What else differs from the usual.
    values: &'static [(Tool, f32)],
}

const fn look(
    name: &'static str,
    stock: &'static str,
    paper: &'static str,
    wear: Wear,
    crease: Crease,
    values: &'static [(Tool, f32)],
) -> Look {
    Look {
        name,
        stock,
        filter: "none",
        paper,
        wear,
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
        OWN,
        flat(0.42, 0.35),
        &[(Tool::Grain, 0.0)],
    ),
    look(
        "Natural",
        "portra-400",
        "cinema",
        FRESH,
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
        HANDLED,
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
        HANDLED,
        flat(0.42, 0.2),
        &[(Tool::PaperTone, -0.35), (Tool::PaperContrast, -0.1)],
    ),
    look(
        "Smooth",
        "t-max-400",
        "fibre",
        FRESH,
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
        BARE,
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
        FRESH,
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
        BARE,
        flat(0.35, 0.25),
        &[(Tool::StockStrength, 1.0), (Tool::PaperContrast, -0.15)],
    ),
    look(
        "Summer",
        "ultramax-400",
        "cotton",
        HANDLED,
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
        WORN,
        flat(0.3, 0.3),
        &[(Tool::PaperBlack, 0.3), (Tool::PaperTone, 0.15)],
    ),
    look(
        "Cinema",
        "vision3-500t",
        "cinema",
        BARE,
        flat(0.42, 0.3),
        &[],
    ),
    look(
        "Night",
        "vision3-500t",
        "cinema",
        WORN,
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
        HANDLED,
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
        HANDLED,
        diagonal(0.3, 0.25),
        &[
            (Tool::PaperSilver, 1.0),
            (Tool::PaperContrast, -0.15),
            (Tool::PaperBrightness, 0.15),
            (Tool::PaperBlack, -0.15),
            (Tool::PaperTone, -0.45),
        ],
    ),
    look("Classic", "tri-x-400", "fibre", WORN, half(0.3, 0.2), &[]),
    filtered(
        "red",
        look(
            "Storm",
            "tri-x-400",
            "fibre",
            WORN,
            quarter(0.3, 0.3),
            &[(Tool::PaperContrast, 0.45)],
        ),
    ),
    look(
        "Gritty",
        "t-max-p3200",
        "cotton",
        WORN,
        flat(0.3, 0.3),
        &[
            (Tool::GrainSize, 1.58),
            (Tool::Development, 1.0),
            (Tool::PaperContrast, 0.5),
        ],
    ),
    look(
        "Platinum",
        "t-max-400",
        "platinum",
        FRESH,
        flat(0.42, 0.3),
        &[],
    ),
    look(
        "Palladium",
        "t-max-400",
        "platinum",
        FRESH,
        flat(0.3, 0.18),
        &[(Tool::PaperPalladium, 1.0)],
    ),
    filtered(
        "green",
        look(
            "Antique",
            "tri-x-400",
            "platinum",
            TORN,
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

impl Look {
    /// What it sets a tool to at full strength. None leaves the usual value.
    fn lists(&self, tool: Tool) -> Option<f32> {
        Some(match tool {
            Tool::Border => self.wear.border,
            Tool::Dust => self.wear.dust,
            Tool::WearMarks => self.wear.marks,
            Tool::Tears => self.wear.tears,
            Tool::FoldThickness => self.crease.thickness,
            Tool::FoldWear => self.crease.wear,
            _ => self.values.iter().find(|(other, _)| *other == tool)?.1,
        })
    }
}

/// Stops of the slider in the strength of 1.
const STOPS: f32 = 20.0;

/// A setting on the way from no look (0) to all of it (1), and beyond.
fn at_strength(tool: Tool, full: f32, strength: f32) -> f32 {
    match tool.spec().follows {
        _ if strength == 1.0 => full,
        Follows::Stays => full,
        Follows::Grows => full * strength,
        Follows::From(weakest) => weakest * (full / weakest).powf(strength),
    }
}

impl Edit {
    /// What a tool is set to unless it was changed by hand: that of the look at its strength.
    pub(crate) fn base(&self, tool: Tool) -> f32 {
        let Some(place) = self.look else {
            return self.initial(tool);
        };
        let look = &LOOKS[place];
        // Another film brings its own strength, and also grain where the look has no film.
        let of_film = tool == Tool::StockStrength || (tool == Tool::Grain && place == CLEAN);
        let listed = look
            .lists(tool)
            .filter(|_| !of_film || self.stock == stock(look.stock));
        let full = match tool {
            // It depends on how far the lens is open at full strength.
            Tool::LensGlow => listed.unwrap_or_else(|| {
                let aperture = self.own(Tool::LensAperture);
                let aperture = aperture.or(look.lists(Tool::LensAperture));
                usual_glow(aperture.unwrap_or(Tool::LensAperture.spec().initial))
            }),
            _ => listed.unwrap_or_else(|| self.initial(tool)),
        };
        let spec = tool.spec();
        if place == CLEAN || matches!(spec.follows, Follows::Stays) {
            return full;
        }
        let least = match spec.follows {
            // Flatter than the slider goes.
            Follows::Grows => spec.min.min(0.0),
            _ => spec.min,
        };
        let mut strength = self.get(Tool::LookStrength);
        if tool.mounts() || matches!(tool, Tool::PaperTexture | Tool::LampLight) {
            // The sheet and its light take most of a frame, so they only change at the stops of the
            // slider. Between them, the film and its tones move alone.
            strength = (strength * STOPS).round() / STOPS;
        }
        at_strength(tool, full, strength).clamp(least, self.top(tool))
    }

    /// Takes the film, lens and print of a look, at full strength. The adjustments and the crop stay,
    /// and so does what was done to the print by hand.
    pub fn with_look(&self, place: usize) -> Self {
        let look = &LOOKS[place];
        let mut edit = Self::plain();
        edit.look = Some(place);
        edit.balance = self.balance;
        edit.curves = self.curves;
        edit.geometry = self.geometry;
        edit.mounted = self.mounted;
        edit.stock = stock(look.stock);
        edit.filter = FILTERS
            .iter()
            .position(|filter| filter.id == look.filter)
            .unwrap_or(0);
        edit.paper = PAPERS
            .iter()
            .position(|paper| paper.id == look.paper)
            .map_or(0, |paper| paper + 1);
        for &tool in Tool::ALL {
            if let Some(value) = self.own(tool)
                && (tool.adjusts() || tool.mounts())
                && !self.came_with_older_look(tool, value)
            {
                edit.set(tool, value);
            }
        }
        if self.mounted.folds == self.folds_of_look() {
            edit.mounted.folds = look.crease.folds;
        }
        edit
    }

    /// The folds that its look brought.
    fn folds_of_look(&self) -> u32 {
        match self.look {
            Some(look) if self.older && LOOKS[look].name == "Palladium" => 1,
            Some(look) => LOOKS[look].crease.folds,
            None => 0,
        }
    }

    /// Whether an edit from before looks had wear of their own has a value only because every look
    /// had it. Such an edit has it as if it was set by hand, to open as it was.
    fn came_with_older_look(&self, tool: Tool, value: f32) -> bool {
        let Some(look) = self.look.filter(|_| self.older) else {
            return false;
        };
        // Those from when looks had no border at all have neither of these.
        let bare = self.get(Tool::Border) == 0.0 && self.get(Tool::Tears) == 1.0;
        match tool {
            Tool::Border => value == 10.0 || bare,
            Tool::Tears => value == 0.0 || bare,
            Tool::Dust | Tool::WearMarks | Tool::TearLength => value == 1.0,
            Tool::FoldThickness | Tool::FoldWear => LOOKS[look].lists(tool) == Some(value),
            _ => false,
        }
    }

    /// An edit that has all its values as its own, now as changes of a look.
    pub(crate) fn on_older_look(self, look: Option<usize>) -> Self {
        let mut edit = Self {
            look,
            older: look.is_some(),
            values: Default::default(),
            ..self.clone()
        };
        if look.is_some_and(|look| look != CLEAN) {
            edit.set(Tool::LookStrength, self.get(Tool::LookStrength));
        }
        // Its turn did nothing to a sheet that gets old in only one way.
        if edit.native().film.print.agings().len() == 1 {
            edit.mounted.aging_turn = 0;
        }
        // The glow is compared with that of the aperture, so the aperture comes first in the list.
        for &tool in Tool::ALL {
            if tool != Tool::LookStrength {
                edit.set(tool, self.get(tool));
            }
        }
        edit
    }

    /// What it was before anything was changed by hand: its look, at the strength that it has now.
    pub fn untouched(&self) -> Self {
        let plain = Self::plain();
        match self.look {
            Some(look) => plain
                .with_look(look)
                .with(Tool::LookStrength, self.get(Tool::LookStrength)),
            None => plain,
        }
    }

    /// The look that it began with, unless it has another film, filter or paper by now.
    pub fn look(&self) -> Option<usize> {
        self.look.filter(|&look| {
            let full = Self::plain().with_look(look);
            [full.stock, full.filter, full.paper] == [self.stock, self.filter, self.paper]
        })
    }

    /// Whether it has a look that can be weaker or stronger. Clean has nothing of that.
    pub fn has_strength(&self) -> bool {
        self.look().is_some_and(|look| look != CLEAN)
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

    /// How strongly a look has something: nothing, less, as listed, and more.
    const STRENGTHS: [f32; 4] = [0.0, 0.5, 1.0, 1.5];

    fn named(name: &str) -> Edit {
        let look = LOOKS.iter().position(|look| look.name == name);
        Edit::plain().with_look(look.unwrap())
    }

    #[test]
    fn a_look_has_only_the_wear_that_it_lists() {
        let mut kinds = std::collections::BTreeSet::new();
        for (index, look) in LOOKS.iter().enumerate().skip(1) {
            let full = Edit::plain().with_look(index);
            assert!(full.values.is_empty(), "a look leaves nothing by hand");
            let [border, dust, marks, tears] =
                [Tool::Border, Tool::Dust, Tool::WearMarks, Tool::Tears].map(|tool| full.get(tool));
            kinds.insert([
                border > 0.0,
                dust > 0.0,
                full.mounted.folds > 0,
                tears > 0.0,
            ]);
            // Without a border, there is no edge to handle.
            assert!(border > 0.0 || marks + tears == 0.0, "{}", look.name);
            assert_eq!(dust > 0.0, marks > 0.0, "{}", look.name);
            // Wool does not keep a fold.
            assert!(full.mounted.folds == 0 || full.native().film.print.creases());
            for strength in STRENGTHS {
                let mount = full
                    .clone()
                    .with(Tool::LookStrength, strength)
                    .native()
                    .mount;
                let grown = f64::from(strength);
                assert_eq!(mount.border, f64::from(border) * grown, "{}", look.name);
                assert!((mount.dust - f64::from(dust) * grown).abs() < 1e-6);
                assert!((mount.handling - f64::from(marks) * grown).abs() < 1e-6);
                assert_eq!(mount.folds, full.mounted.folds);
                assert_eq!(mount.tears, tears as u32);
                assert_eq!(mount.tear_length, grown);
            }
        }
        assert!(kinds.len() >= 5, "looks are all alike: {kinds:?}");
    }

    #[test]
    fn what_was_done_by_hand_stays() {
        let hand = [
            (Tool::Border, 15.0),
            (Tool::Dust, 2.0),
            (Tool::Tears, 3.0),
            (Tool::FoldWear, 0.9),
            (Tool::TableLight, 0.2),
            (Tool::Exposure, 0.5),
        ];
        let mut edit = named("Vivid");
        for (tool, value) in hand {
            edit.set(tool, value);
        }
        edit.mounted.folds = 2;
        edit.set(Tool::LensGlow, 0.8);
        for strength in STRENGTHS {
            let edit = edit.clone().with(Tool::LookStrength, strength);
            for (tool, value) in hand.into_iter().chain([(Tool::LensGlow, 0.8)]) {
                assert_eq!(edit.get(tool), value);
            }
            assert_eq!(edit.get(Tool::PaperStrength), strength);
            assert_eq!(edit.with(Tool::LookStrength, 1.0).values.len(), 7);
        }
        // The next look keeps what is about the print and the photo, but not the lens.
        for look in 0..LOOKS.len() {
            let next = edit.with_look(look);
            for (tool, value) in hand {
                assert_eq!(next.get(tool), value, "{}", LOOKS[look].name);
            }
            assert_eq!(next.mounted.folds, 2);
            assert_eq!(next.own(Tool::LensGlow), None);
        }
        // Given back, it is that of the look again.
        for (tool, _) in hand {
            edit.forget(tool);
        }
        assert_eq!(edit.get(Tool::Border), 0.0);
        // Without anything by hand, each look brings its own.
        assert_eq!(named("Vivid").with_look(2), named("Golden"));
        assert_eq!(named("Storm").with_look(7), named("Vivid"));
    }

    #[test]
    fn a_look_at_no_strength_is_the_photo() {
        for (index, look) in LOOKS.iter().enumerate().skip(1) {
            let full = Edit::plain().with_look(index);
            let none = full.clone().with(Tool::LookStrength, 0.0);
            let native = none.native();
            assert_eq!(native.lens, Default::default(), "{}", look.name);
            assert_eq!(native.film.clouds.grain, 0.0);
            assert!(!native.film.print.prints(), "{}", look.name);
            assert_eq!(none.framed([1000, 700]), [1000, 700]);
            // Black-and-white film has no colours at any strength.
            assert_eq!(native.film.bypass(), !full.is_mono(), "{}", look.name);
            let half = none.with(Tool::LookStrength, 0.5);
            assert!(half.get(Tool::GrainSize) < full.get(Tool::GrainSize));
            assert_eq!(half.get(Tool::Grain), 0.5 * full.get(Tool::Grain));
            assert_eq!(half.get(Tool::PaperTexture), 0.5);
            assert_eq!(Edit::restore(&half.save()).as_ref(), Some(&half));
            assert_eq!(half.with(Tool::LookStrength, 1.0), full, "{}", look.name);
            let strong = full.clone().with(Tool::LookStrength, 1.5);
            for &tool in Tool::ALL {
                assert!((tool.spec().min..=full.top(tool)).contains(&strong.get(tool)));
            }
        }
    }

    #[test]
    fn the_sheet_moves_at_the_stops_of_the_slider() {
        let spec = Tool::LookStrength.spec();
        assert_eq!(STOPS, spec.steps as f32 / (spec.max - spec.min));
        let of = |strength| named("Antique").with(Tool::LookStrength, strength).native();
        let [stop, beside, next] = [0.5, 0.52, 0.55].map(of);
        assert_eq!(stop.mount, beside.mount);
        assert_eq!(
            stop.film.print.paper_texture,
            beside.film.print.paper_texture
        );
        assert_ne!(stop.film.clouds, beside.film.clouds);
        assert_ne!(stop.mount, next.mount);
    }

    #[test]
    fn clean_has_no_strength() {
        assert!(!Edit::default().has_strength() && !Edit::plain().has_strength());
        assert!((1..LOOKS.len()).all(|look| Edit::plain().with_look(look).has_strength()));
    }

    #[test]
    fn the_strength_of_a_look_moves_only_what_it_changes_and_as_much() {
        for (index, look) in LOOKS.iter().enumerate() {
            let full = Edit::plain().with_look(index);
            let [weak, strong] =
                [0.5, 1.5].map(|strength| full.clone().with(Tool::LookStrength, strength));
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
            let half = full.clone().with(Tool::LookStrength, 0.5);
            full.get(Tool::PaperBrightness) - half.get(Tool::PaperBrightness)
        };
        assert!(brightness("Airy") > 2.0 * brightness("Summer"));
    }
}
