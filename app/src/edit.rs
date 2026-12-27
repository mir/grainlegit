//! The settings of an edit, saved in the format of the Kotlin app before 0.22.

use crate::geometry::Geometry;
use crate::looks::{CLEAN, LOOKS};
use grainlegit_renderer::{
    AGING, Adjust, Clouds, Edit as Native, FILTERS, FOLDS, Lens, Making, Mount, Negative, PAPERS,
    Printing, Scan, Settings, Subject, Table, auto_grain_size, negative_stocks,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const LENS_STOPS: [f32; 13] = [
    1.4, 1.6, 1.8, 2.0, 2.2, 2.5, 2.8, 3.2, 3.5, 4.0, 4.5, 5.0, 5.6,
];
pub const FORMATS: [(&str, f32); 6] = [
    ("Super 16", 12.5),
    ("110", 17.0),
    ("35 mm", 36.0),
    ("120 · 6×6", 56.0),
    ("4×5", 120.0),
    ("8×10", 245.0),
];

pub struct Spec {
    pub name: &'static str,
    pub title: &'static str,
    pub min: f32,
    pub max: f32,
    pub initial: f32,
    pub steps: u32,
    unit: &'static str,
    logarithmic: bool,
    /// Its name in a panel that says what it belongs to.
    pub chip: &'static str,
    pub shows: Shows,
    pub follows: Follows,
}

/// How a setting moves with the strength of a look.
#[derive(Clone, Copy)]
pub enum Follows {
    /// From nothing.
    Grows,
    /// From this value, by as many times for each step.
    From(f32),
    /// Not at all: it says what kind of thing the look has, or it is not about the look.
    Stays,
}

/// What appears above a slider while it moves.
#[derive(Clone, Copy)]
pub enum Shows {
    /// Nothing: the photo itself says it all.
    Photo,
    /// The chart that shows best what it does.
    Chart(Subject),
    /// The sheet from close by, with as many millimetres in a pixel, so that what it changes is in
    /// the picture and large enough to see.
    CloseUp(f64),
}

/// The second of two titles, if there are two.
const fn chip(titles: &[&'static str]) -> &'static str {
    titles[titles.len() - 1]
}

macro_rules! shows {
    (Photo) => {
        Shows::Photo
    };
    (Chart($subject:ident)) => {
        Shows::Chart(Subject::$subject)
    };
    (CloseUp($pitch:literal)) => {
        Shows::CloseUp($pitch)
    };
}

macro_rules! follows {
    (Grows) => {
        Follows::Grows
    };
    (Stays) => {
        Follows::Stays
    };
    (From($weakest:literal)) => {
        Follows::From($weakest)
    };
}

macro_rules! tools {
    ($($name:ident $title:literal $min:literal $max:literal $initial:literal $steps:literal $unit:literal $log:literal $(as $chip:literal)? => $shows:ident $(($what:tt))?, $follows:ident $(($weakest:literal))?;)*) => {
        /// The names are part of the saved format.
        #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
        pub enum Tool { $($name),* }

        impl Tool {
            pub const ALL: &[Tool] = &[$(Tool::$name),*];

            pub fn spec(self) -> &'static Spec {
                match self {
                    $(Tool::$name => const { &Spec {
                        name: stringify!($name), title: $title, min: $min, max: $max, initial: $initial,
                        steps: $steps, unit: $unit, logarithmic: $log,
                        chip: chip(&[$title $(, $chip)?]), shows: shows!($shows $(($what))?),
                        follows: follows!($follows $(($weakest))?),
                    } }),*
                }
            }
        }
    };
}

// Name, title, least, most, usual, steps, unit, whether it is logarithmic, its name in a panel if that
// is another one, what it shows, and how it follows the strength of a look. A new one also needs its line in [Edit::native], and its place in
// a section in controls.rs.
tools! {
    Exposure "Exposure" -3.0 3.0 0.0 60 " EV" false => Chart(Greys), Stays;
    Brightness "Brightness" -1.0 1.0 0.0 40 "" false => Chart(Greys), Stays;
    Highlights "Highlights" -1.0 1.0 0.0 40 "" false => Chart(Greys), Stays;
    Shadows "Shadows" -1.0 1.0 0.0 40 "" false => Chart(Greys), Stays;
    Contrast "Contrast" -1.0 1.0 0.0 40 "" false => Chart(Greys), Stays;
    Whites "Whites" -1.0 1.0 0.0 40 "" false => Chart(Greys), Stays;
    Blacks "Blacks" -1.0 1.0 0.0 40 "" false => Chart(Greys), Stays;
    Curves "Curves" -1.0 1.0 0.0 40 "" false => Chart(Colours), Stays;
    Temperature "Temperature" -1.0 1.0 0.0 40 "" false => Chart(Colours), Stays;
    Tint "Tint" -1.0 1.0 0.0 40 "" false => Chart(Colours), Stays;
    Saturation "Saturation" -1.0 1.0 0.0 40 "" false => Chart(Colours), Stays;
    Vibrance "Vibrance" -1.0 1.0 0.0 40 "" false => Chart(Colours), Stays;
    WhiteBalance "WB picker" -1.0 1.0 0.0 40 "" false => Chart(Colours), Stays;
    Sharpen "Sharpen" 0.0 2.0 0.0 40 "" false => Chart(Lines), Stays;
    CameraExposure "Negative exposure" -2.0 2.0 0.0 40 " EV" false as "Exposure" => Chart(Greys), Grows;
    StockStrength "Stock strength" 0.0 4.0 2.0 40 "×" false as "Strength" => Chart(Colours), Grows;
    LensAperture "Aperture" 1.4 5.6 5.6 12 "" false => Chart(Wall), From(5.6);
    LensVignette "Vignette" -4.0 0.0 -2.3 40 " EV" false => Chart(Wall), Stays;
    LensGlow "Glow" 0.0 1.0 0.30 100 "" false => Chart(Lamps), Grows;
    LensHaze "Haze" 0.0 0.12 0.03 12 "" false => Chart(Window), Stays;
    LensSoftness "Softness" 0.0 1.0 0.35 100 "" false => Chart(Mosaic), Stays;
    LensWarmth "Edge warmth" -1.0 1.0 0.12 200 "" false as "Warmth" => Chart(Wall), Stays;
    LensSaturation "Edge saturation" -1.0 1.0 -0.15 200 "" false as "Saturation" => Chart(Mosaic), Stays;
    Grain "Grain amount" 0.0 3.0 1.0 60 "×" false as "Amount" => Chart(Grain), Grows;
    GrainSize "Grain size" 0.1 15.85 1.0 22 "×" true as "Size" => Chart(Grain), From(0.5);
    GrainColour "Grain colour" 0.0 1.0 0.25 100 "" false as "Colour" => Chart(Grain), Stays;
    GrainStrength "Grain strength" 0.0 2.0 1.0 40 "×" false as "Strength" => Chart(Grain), Stays;
    GrainTone "Grain tone" -1.0 1.0 0.0 40 "" false as "Tone" => Chart(Grain), Stays;
    GrainLoad "Dye per cloud" 0.1 8.0 1.0 158 "×" false => Chart(Grain), Stays;
    CoarseFraction "Coarse fraction" 0.0 1.0 0.24 100 "" false => Chart(Grain), Stays;
    RedCloudSize "Red cloud size" 0.25 4.0 1.0 14 "×" true as "Red size" => Chart(Grain), Stays;
    GreenCloudSize "Green cloud size" 0.25 4.0 1.0 14 "×" true as "Green size" => Chart(Grain), Stays;
    BlueCloudSize "Blue cloud size" 0.25 4.0 1.0 14 "×" true as "Blue size" => Chart(Grain), Stays;
    Development "Development" -2.0 2.0 0.0 80 "" false => Chart(Greys), Grows;
    ScanBlur "Scan blur" 0.0 8.0 0.0 40 " px" false => Chart(Lines), Stays;
    Aperture "Scan aperture" 1.0 8.0 1.0 35 " px" false => Chart(Grain), Stays;
    PaperStrength "Paper strength" 0.0 1.5 1.0 30 "" false as "Strength" => Chart(Colours), Grows;
    PaperContrast "Print contrast" -1.0 1.0 0.0 40 "" false as "Contrast" => Chart(Greys), Grows;
    PaperBrightness "Print brightness" -1.0 1.0 0.0 40 "" false as "Brightness" => Chart(Greys), Grows;
    PaperBlack "Print blacks" -1.0 1.0 0.0 40 "" false as "Blacks" => Chart(Greys), Grows;
    PaperTone "Print tone" -1.0 1.0 0.0 40 "" false as "Tone" => Chart(Colours), Grows;
    PaperTexture "Paper texture" 0.0 3.0 1.0 60 "×" false as "Texture" => CloseUp(0.03), Grows;
    PaperGloss "Paper gloss" -1.0 1.0 0.0 40 "" false as "Surface" => CloseUp(0.03), Stays;
    PaperGrain "Paper grain" 0.0 4.0 1.0 80 "×" false as "Grain" => CloseUp(0.0175), Stays;
    PaperSize "Print size" 10.0 100.0 25.0 18 " cm" false => Chart(Print), Stays;
    PaperPalladium "Palladium" 0.0 1.0 0.0 20 "" false => Chart(Greys), Stays;
    PaperHumidity "Humidity" 32.0 80.0 55.0 48 "%" false => Chart(Greys), Stays;
    PaperSilver "Bleach bypass" 0.0 1.0 0.0 20 "" false => Chart(Colours), Stays;
    PaperPress "Press" -1.0 1.0 0.0 40 "" false => CloseUp(0.03), Stays;
    PaperCoating "Brushwork" 0.0 3.0 1.0 60 "×" false => CloseUp(0.16), Stays;
    Border "Border" 0.0 20.0 0.0 40 " mm" false as "Width" => Chart(Corner), Grows;
    TableLight "Table brightness" 0.0 1.0 0.913_725_5 255 "" false as "Brightness" => Photo, Stays;
    TableWarmth "Table temperature" -1.0 1.0 0.15 40 "" false as "Temperature" => Photo, Stays;
    TableColour "Table colour" 0.0 1.0 0.0 50 "" false as "Colour" => Photo, Stays;
    TableHue "Table hue" 0.0 360.0 250.0 72 "°" false as "Hue" => Photo, Stays;
    WearMarks "Wear marks" 0.0 3.0 1.0 60 "×" false => Chart(Corner), Grows;
    Tears "Big tears" 0.0 4.0 1.0 4 "" false => Chart(Tear), Stays;
    TearLength "Tear depth" 0.0 2.0 1.0 40 "×" false => Chart(Tear), Grows;
    TearWidth "Tear width" 0.0 3.0 1.0 60 "×" false => Chart(Tear), Stays;
    TornEdge "Torn edge" 0.0 3.0 1.0 60 "×" false => Chart(Tear), Stays;
    BentCorners "Bent corners" 0.0 2.0 1.0 40 "×" false => Chart(Corner), Stays;
    FoldThickness "Fold thickness" 0.25 4.0 1.0 16 "×" true => Chart(Crease), Grows;
    FoldWear "Fold wear" 0.0 1.0 0.35 20 "" false => Chart(Crease), Grows;
    Dust "Dust" 0.0 5.0 1.0 50 "×" false => Chart(Dust), Grows;
    LampLight "Lamp" 0.0 1.0 1.0 20 "" false => Photo, Grows;
    Age "Age" 0.0 1.0 0.5 50 "" false => Photo, Stays;
    ClothAge "Age" 0.0 1.0 0.0 50 "" false => Photo, Stays;
    Yellowing "Yellowing depth" 0.0 1.0 0.2 50 "" false => Photo, Stays;
    ClothThreads "Thread size" 0.5 2.0 1.0 14 "×" true => CloseUp(0.03), Stays;
    ClothUneven "Uneven yarn" 0.0 2.0 1.0 40 "×" false => CloseUp(0.05), Stays;
    ClothSlubs "Slubs" 0.0 3.0 1.0 60 "×" false => CloseUp(0.1), Stays;
    ClothNeps "Neps" 0.0 4.0 1.0 80 "×" false => CloseUp(0.05), Stays;
    ClothGaps "Gaps" 0.0 2.0 1.0 40 "×" false => CloseUp(0.025), Stays;
    ClothStraw "Straw" 0.0 4.0 1.0 80 "×" false => CloseUp(0.05), Stays;
    ClothStretch "Stretch" 0.0 3.0 1.0 60 "×" false => CloseUp(0.1), Stays;
    ClothBleed "Ink bleed" 0.0 3.0 1.0 60 "×" false => CloseUp(0.01), Stays;
    ClothWrinkles "Wrinkles" 0.0 3.0 1.0 60 "×" false => Chart(Wrinkles), Stays;
    WoolFluff "Fluff" 0.0 2.0 1.0 40 "×" false => CloseUp(0.03), Stays;
    WoolLength "Fibre length" 0.5 2.0 1.0 14 "×" true => CloseUp(0.025), Stays;
    WoolCurl "Curl" 0.0 2.0 1.0 40 "×" false => CloseUp(0.0175), Stays;
    WoolTangle "Tangle" 0.0 3.0 1.0 60 "×" false => CloseUp(0.025), Stays;
    WoolColours "Fibre colours" 0.0 3.0 1.0 60 "×" false => CloseUp(0.03), Stays;
    WoolPills "Pills" 0.0 4.0 1.0 80 "×" false => CloseUp(0.1), Stays;
    PlasticPattern "Pattern size" 0.5 2.0 1.0 14 "×" true => CloseUp(0.03), Stays;
    BarytaRipples "Ripples" 0.0 3.0 1.0 60 "×" false => CloseUp(0.03), Stays;
    BarytaRipple "Ripple size" 0.5 2.0 1.0 14 "×" true => CloseUp(0.03), Stays;
    BarytaTooth "Fine tooth" 0.0 3.0 1.0 60 "×" false => CloseUp(0.0175), Stays;
    RagMarks "Felt marks" 0.0 3.0 1.0 60 "×" false => CloseUp(0.03), Stays;
    RagFelt "Felt size" 0.5 2.0 1.0 14 "×" true => CloseUp(0.05), Stays;
    RagFibres "Fibres" 0.0 3.0 1.0 60 "×" false => CloseUp(0.01), Stays;
    LookStrength "Look strength" 0.0 1.5 1.0 30 "" false => Chart(Colours), Stays;
    Straighten "Straighten" -45.0 45.0 0.0 180 "°" false => Photo, Stays;
    Horizontal "Horizontal" -30.0 30.0 0.0 120 "°" false => Photo, Stays;
    Vertical "Vertical" -30.0 30.0 0.0 120 "°" false => Photo, Stays;
    Stock "Stock" -1.0 1.0 0.0 40 "" false => Chart(Colours), Stays;
    Format "Format" -1.0 1.0 0.0 40 "" false => Chart(Colours), Stays;
}

/// Rounds halves up, as Kotlin does.
fn round(value: f32) -> f32 {
    (value + 0.5).floor()
}

fn decimals(value: f32, digits: usize) -> String {
    let scale = 10_f64.powi(digits as i32);
    // Through the shortest decimal form, so 0.15 rounds as it reads.
    let value: f64 = value.to_string().parse().unwrap_or(0.0);
    let text = format!(
        "{:.digits$}",
        (value.abs() * scale + 0.5 + 1e-9).floor() / scale
    );
    if value < 0.0 && text.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        format!("-{text}")
    } else {
        text
    }
}

/// What a hue in OKLCh is called.
fn hue_name(hue: f32) -> &'static str {
    const NAMES: [(f32, &str); 9] = [
        (10.0, "Pink"),
        (40.0, "Red"),
        (75.0, "Orange"),
        (115.0, "Yellow"),
        (165.0, "Green"),
        (220.0, "Teal"),
        (275.0, "Blue"),
        (320.0, "Violet"),
        (361.0, "Pink"),
    ];
    let named = NAMES.iter().find(|(end, _)| hue < *end);
    named.map_or("Pink", |(_, name)| name)
}

/// The glow that a lens has at an aperture.
pub(crate) fn usual_glow(aperture: f32) -> f32 {
    let stops = (aperture / Tool::LensAperture.spec().min).log2();
    Tool::LensGlow.spec().initial * (1.0 - stops).clamp(0.0, 1.0).powi(2)
}

impl Tool {
    pub fn display(self, value: f32) -> String {
        let spec = self.spec();
        match self {
            Tool::LensAperture => format!("f/{}", decimals(value, 1)),
            _ if spec.logarithmic => decimals(value, 2) + spec.unit,
            Tool::Development => decimals(value, 1),
            Tool::GrainTone if value < -0.005 => format!("Shadows {}%", round(-value * 100.0)),
            Tool::GrainTone if value > 0.005 => format!("Highlights {}%", round(value * 100.0)),
            Tool::GrainTone => "Even".into(),
            Tool::PaperTone | Tool::TableWarmth if value < -0.005 => {
                format!("Cool {}%", round(-value * 100.0))
            }
            Tool::PaperTone | Tool::TableWarmth if value > 0.005 => {
                format!("Warm {}%", round(value * 100.0))
            }
            Tool::PaperTone | Tool::TableWarmth => "Neutral".into(),
            Tool::PaperBlack if value < -0.005 => format!("Deep {}%", round(-value * 100.0)),
            Tool::PaperBlack if value > 0.005 => format!("Faded {}%", round(value * 100.0)),
            Tool::PaperGloss if value < -0.005 => format!("Matte {}%", round(-value * 100.0)),
            Tool::PaperGloss if value > 0.005 => format!("Gloss {}%", round(value * 100.0)),
            Tool::PaperGloss => "As made".into(),
            Tool::PaperPress if value < -0.005 => format!("Hot {}%", round(-value * 100.0)),
            Tool::PaperPress if value > 0.005 => format!("Rough {}%", round(value * 100.0)),
            Tool::PaperPress => "As made".into(),
            Tool::Border if value == 0.0 => "Off".into(),
            Tool::Tears
            | Tool::Dust
            | Tool::WearMarks
            | Tool::BentCorners
            | Tool::TornEdge
            | Tool::TableColour
                if value == 0.0 =>
            {
                "None".into()
            }
            Tool::Age | Tool::ClothAge if value == 0.0 => "New".into(),
            Tool::TableHue => format!("{} {}°", hue_name(value), round(value)),
            Tool::Tears => decimals(value, 0),
            Tool::PaperSize | Tool::PaperHumidity => decimals(value, 0) + spec.unit,
            _ if !spec.unit.is_empty() => decimals(value, 1) + spec.unit,
            _ => format!("{}%", round(value * 100.0) + 0.0),
        }
    }

    /// Whether it is about the print as an object. What was set by hand stays with the next look.
    pub fn mounts(self) -> bool {
        matches!(
            self,
            Tool::Border
                | Tool::TableLight
                | Tool::TableWarmth
                | Tool::TableColour
                | Tool::TableHue
                | Tool::WearMarks
                | Tool::Tears
                | Tool::TearLength
                | Tool::TearWidth
                | Tool::TornEdge
                | Tool::BentCorners
                | Tool::FoldThickness
                | Tool::FoldWear
                | Tool::Dust
                | Tool::Age
                | Tool::ClothAge
                | Tool::Yellowing
        )
    }

    /// Whether it corrects the photo, whatever film it is on.
    pub fn adjusts(self) -> bool {
        self <= Tool::Sharpen
    }

    /// Stops on the slider when `top` narrows its upper end. They keep their size.
    pub fn stops(self, top: f32) -> u32 {
        let s = self.spec();
        if top == s.max {
            s.steps
        } else {
            round(s.steps as f32 * (top - s.min) / (s.max - s.min)) as u32
        }
    }

    /// Place of a value on the slider, from 0 to 1.
    pub fn position(self, value: f32, top: f32) -> f32 {
        let s = self.spec();
        let value = value.clamp(s.min, top);
        if self == Tool::LensAperture {
            let nearest = (0..LENS_STOPS.len())
                .min_by(|&a, &b| {
                    let gap = |i: usize| (LENS_STOPS[i] - value).abs();
                    gap(a).total_cmp(&gap(b))
                })
                .unwrap_or(0);
            nearest as f32 / s.steps as f32
        } else if s.logarithmic {
            (value / s.min).ln() / (s.max / s.min).ln()
        } else {
            (value - s.min) / (top - s.min)
        }
    }

    /// The value under a moving thumb, between the stops of [Self::value_at].
    pub fn drag_value(self, position: f32, top: f32) -> f32 {
        let s = self.spec();
        let position = position.clamp(0.0, 1.0);
        if self == Tool::LensAperture {
            let at = position * s.steps as f32;
            let stop = (at as usize).min(s.steps as usize - 1);
            LENS_STOPS[stop] + (LENS_STOPS[stop + 1] - LENS_STOPS[stop]) * (at - stop as f32)
        } else if s.logarithmic {
            s.min * (s.max / s.min).powf(position)
        } else {
            s.min + (top - s.min) * position
        }
    }

    /// The value at the stop nearest to a position.
    pub fn value_at(self, position: f32, top: f32) -> f32 {
        let stops = self.stops(top) as f32;
        let stop = round(position.clamp(0.0, 1.0) * stops);
        if self == Tool::LensAperture {
            LENS_STOPS[stop as usize]
        } else {
            self.drag_value(stop / stops, top)
        }
    }
}

/// How a print was mounted, besides what has a slider. The numbers are as in [Mount].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mounted {
    pub exposed: bool,
    pub folds: u32,
    pub folded: u32,
    /// Changes with every move of the slider for tears.
    pub torn: u32,
    pub handled: u32,
    pub dusted: u32,
    pub sheet: u32,
    pub aging: u32,
    pub aging_turn: u32,
}

impl Mounted {
    /// Makes the print anew: another sheet, with other marks, dust, tears, places of its folds and
    /// damage of its years.
    pub fn roll(&mut self, turn: u32) {
        self.folded = turn;
        self.torn = turn;
        self.handled = turn;
        self.dusted = turn;
        self.sheet = turn;
        self.aging_turn = turn;
    }

    /// The highest turn that it has.
    pub fn turn(&self) -> u32 {
        let turns = [
            self.folded,
            self.torn,
            self.handled,
            self.dusted,
            self.sheet,
            self.aging_turn,
        ];
        turns.into_iter().fold(0, u32::max)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Only what was changed by hand. The rest comes from the look; see [Edit::base].
    pub(crate) values: BTreeMap<Tool, f32>,
    /// Zero is the generic negative.
    pub stock: usize,
    pub format: usize,
    /// Its place in [FILTERS]. Only black-and-white films use it.
    pub filter: usize,
    /// Its place in [PAPERS] plus one. Zero is the bare scan.
    pub paper: usize,
    /// The look that it began with, as its place in [LOOKS].
    pub(crate) look: Option<usize>,
    /// Whether it is from before looks had wear of their own.
    pub(crate) older: bool,
    pub balance: [f32; 3],
    /// RGB, red, green and blue, each at five fixed points.
    pub curves: [[f32; 5]; 4],
    pub geometry: Geometry,
    pub mounted: Mounted,
    pub stock_grain_mix: bool,
}

/// Settings that change the tones of film and paper.
const TONES: [Tool; 7] = [
    Tool::CameraExposure,
    Tool::Development,
    Tool::PaperContrast,
    Tool::PaperBrightness,
    Tool::PaperBlack,
    Tool::PaperTone,
    Tool::PaperSilver,
];

pub const NEUTRAL_CURVE: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

/// The edit of a photo that was not edited yet.
impl Default for Edit {
    fn default() -> Self {
        Self::plain().with_look(CLEAN)
    }
}

pub fn paper_name(paper: usize) -> &'static str {
    match paper {
        0 => "None",
        paper => PAPERS[paper - 1].name,
    }
}

/// The controls of how the sheet of a print was made, in their order. Papers mix them with those of
/// their chemistry and surface.
pub fn making(paper: usize) -> &'static [Tool] {
    use Tool::*;
    match paper_id(paper) {
        "cotton" => &[
            ClothThreads,
            ClothUneven,
            ClothNeps,
            ClothStretch,
            ClothWrinkles,
            ClothBleed,
        ],
        "linen" => &[
            ClothThreads,
            ClothUneven,
            ClothSlubs,
            ClothGaps,
            ClothStraw,
            ClothStretch,
            ClothWrinkles,
            ClothBleed,
        ],
        "wool" => &[
            WoolFluff,
            WoolLength,
            WoolCurl,
            WoolTangle,
            WoolColours,
            WoolPills,
            ClothWrinkles,
        ],
        // Too smooth for a pattern to show. The grain of the dyes in colour papers is far finer than
        // that of the film, so it has no control.
        "gloss" => &[PaperGloss],
        "matte" | "cinema" => &[PaperTexture, PlasticPattern, PaperGloss],
        "fibre" => &[
            BarytaRipples,
            BarytaRipple,
            BarytaTooth,
            PaperGloss,
            PaperGrain,
        ],
        "platinum" => &[
            PaperPalladium,
            PaperHumidity,
            PaperPress,
            RagMarks,
            RagFelt,
            RagFibres,
            PaperCoating,
            PaperGrain,
        ],
        _ => &[],
    }
}

/// What a control of the sheet is called on a paper, if that says more than its own title.
pub fn sheet_title(paper: usize, tool: Tool) -> Option<&'static str> {
    let id = paper_id(paper);
    Some(match (tool, id) {
        (Tool::PaperTexture, "matte" | "cinema") => "Pattern depth",
        (Tool::PaperTexture, _) if paper > 0 => "Relief",
        (Tool::PaperGrain, "fibre") => "Silver grain",
        (Tool::PaperGrain, "platinum") => "Metal grain",
        // Cloth and rag have no coating to scratch.
        (Tool::Dust, "gloss" | "cinema" | "matte" | "fibre") => "Dust & scratches",
        // There, the slider is about the sun.
        (Tool::Yellowing, "cotton" | "linen" | "wool") => "Fading depth",
        _ => return None,
    })
}

fn paper_id(paper: usize) -> &'static str {
    match paper {
        0 => "none",
        paper => PAPERS[paper - 1].id,
    }
}

/// A paper that there was for a while, and the one that is the closest to it now.
struct Gone {
    id: &'static str,
    now: &'static str,
    /// What makes a print on that one look the most like it, on top of what the edit has. Fitted
    /// to renders of a photo.
    contrast: f32,
    brightness: f32,
    black: f32,
    tone: f32,
}

const fn gone(
    id: &'static str,
    now: &'static str,
    [contrast, brightness, black, tone]: [f32; 4],
) -> Gone {
    Gone {
        id,
        now,
        contrast,
        brightness,
        black,
        tone,
    }
}

const GONE: [Gone; 7] = [
    gone("soft", "cinema", [-0.3, 0.15, 0.1, -0.4]),
    gone("warm", "cinema", [-0.15, 0.15, 0.4, 0.25]),
    gone("silver", "cinema", [-0.15, 0.15, -0.15, -0.45]),
    gone("warm-fibre", "fibre", [-0.2, -0.1, -0.3, 0.3]),
    gone("cyanotype", "platinum", [0.0; 4]),
    gone("silk", "cotton", [0.0; 4]),
    gone("leather", "cotton", [0.0; 4]),
];

impl Gone {
    fn find(id: &str) -> Option<&'static Self> {
        GONE.iter().find(|gone| gone.id == id)
    }

    fn replace(&self, edit: &mut Edit) {
        edit.paper = (1..=PAPERS.len())
            .find(|&paper| paper_id(paper) == self.now)
            .unwrap_or(0);
        match self.id {
            // It kept all of its silver unless told otherwise.
            "silver" => {
                edit.values.entry(Tool::PaperSilver).or_insert(1.0);
            }
            // Its tone was a bath of tannin.
            "cyanotype" => {
                edit.values.remove(&Tool::PaperTone);
            }
            "silk" => {
                edit.values.remove(&Tool::ClothSlubs);
            }
            _ => {}
        }
        for (tool, more) in [
            (Tool::PaperContrast, self.contrast),
            (Tool::PaperBrightness, self.brightness),
            (Tool::PaperBlack, self.black),
            (Tool::PaperTone, self.tone),
        ] {
            if more != 0.0 {
                // To a stop of the slider.
                let value = ((edit.get(tool) + more) * 20.0).round() / 20.0;
                edit.set(tool, value.clamp(-1.0, 1.0));
            }
        }
    }
}

impl Edit {
    /// A scan of the generic film, without a print.
    pub fn plain() -> Self {
        Self {
            values: BTreeMap::new(),
            stock: 0,
            format: 2,
            filter: 0,
            paper: 0,
            look: None,
            older: false,
            balance: [1.0; 3],
            curves: [NEUTRAL_CURVE; 4],
            geometry: Geometry::default(),
            mounted: Mounted::default(),
            stock_grain_mix: true,
        }
    }

    /// Whether the film has no colours.
    pub fn is_mono(&self) -> bool {
        self.stock > 0 && negative_stocks()[self.stock - 1].spectrum.is_some()
    }
}

pub fn stock_name(stock: usize) -> &'static str {
    match stock {
        0 => "Generic",
        stock => &negative_stocks()[stock - 1].name,
    }
}

fn stock_id(stock: usize) -> &'static str {
    match stock {
        0 => "generic",
        stock => &negative_stocks()[stock - 1].id,
    }
}

impl Edit {
    /// The top of a tool's slider for this edit.
    pub fn top(&self, tool: Tool) -> f32 {
        match (tool, self.stock) {
            (Tool::StockStrength, 1..) => negative_stocks()[self.stock - 1].max_strength as f32,
            _ => tool.spec().max,
        }
    }

    pub fn initial(&self, tool: Tool) -> f32 {
        let spec = tool.spec();
        match tool {
            Tool::StockStrength => spec.initial * self.top(tool) / spec.max,
            Tool::LensGlow => usual_glow(self.get(Tool::LensAperture)),
            _ => spec.initial,
        }
    }

    pub fn get(&self, tool: Tool) -> f32 {
        match self.values.get(&tool) {
            // A strength may have been saved before its stock's range was capped.
            Some(value) if tool == Tool::StockStrength => value.min(self.top(tool)),
            Some(value) => *value,
            None => self.base(tool),
        }
    }

    /// What it was set to by hand.
    pub fn own(&self, tool: Tool) -> Option<f32> {
        self.values.contains_key(&tool).then(|| self.get(tool))
    }

    /// Gives a setting back to the look.
    pub fn forget(&mut self, tool: Tool) {
        self.values.remove(&tool);
    }

    pub fn set(&mut self, tool: Tool, value: f32) {
        if value == self.base(tool) {
            self.values.remove(&tool);
        } else {
            self.values.insert(tool, value);
        }
    }

    /// Without what else changes the tones, which could hide what this tool does.
    pub fn alone(&self, tool: Tool) -> Self {
        let mut edit = self.clone();
        edit.balance = Self::plain().balance;
        edit.curves = [NEUTRAL_CURVE; 4];
        for &other in Tool::ALL {
            // A look is made of tones.
            let tones = tool != Tool::LookStrength && TONES.contains(&other);
            if other != tool && (other.adjusts() || tones) {
                edit.set(other, other.spec().initial);
            }
        }
        edit
    }

    pub fn with(mut self, tool: Tool, value: f32) -> Self {
        self.set(tool, value);
        self
    }

    pub fn with_stock(mut self, stock: usize) -> Self {
        if stock != self.stock {
            self.stock = stock;
            self.values.remove(&Tool::StockStrength);
        }
        self
    }

    /// The grain size that shows with the whole photo on screen, and some grain if it was off.
    pub fn auto_grain(&self, photo: [u32; 2]) -> Self {
        let mut edit = self.clone();
        if edit.get(Tool::Grain) < 0.05 {
            edit.set(Tool::Grain, Tool::Grain.spec().initial);
        }
        edit.set(Tool::GrainSize, Tool::GrainSize.spec().initial);
        let size = auto_grain_size(photo, &edit.native().film);
        edit.with(Tool::GrainSize, size as f32)
    }

    /// Size of the finished picture for a frame, with its border.
    pub fn framed(&self, frame: [u32; 2]) -> [u32; 2] {
        if self.get(Tool::Border) == 0.0 {
            return frame;
        }
        self.native().framed(frame)
    }

    /// What the print lies on.
    pub fn table(&self) -> Table {
        let wide = |tool| f64::from(self.get(tool));
        Table {
            light: wide(Tool::TableLight),
            warmth: wide(Tool::TableWarmth),
            colour: wide(Tool::TableColour),
            hue: wide(Tool::TableHue),
        }
    }

    pub fn native(&self) -> Native {
        let get = |tool| self.get(tool);
        let wide = |tool| f64::from(self.get(tool));
        let film = Settings {
            clouds: Clouds {
                grain: wide(Tool::Grain),
                grain_size: wide(Tool::GrainSize),
                grain_load: wide(Tool::GrainLoad),
                coarse_fraction: if self.stock_grain_mix {
                    -1.0
                } else {
                    wide(Tool::CoarseFraction)
                },
                layer_size: [
                    wide(Tool::RedCloudSize),
                    wide(Tool::GreenCloudSize),
                    wide(Tool::BlueCloudSize),
                ],
            },
            negative: Negative {
                negative_width: FORMATS[self.format].1.into(),
                exposure: wide(Tool::CameraExposure),
                development: wide(Tool::Development),
                stock_strength: wide(Tool::StockStrength),
                negative_stock: self.stock as u32,
                filter: self.filter as u32,
            },
            scan: Scan {
                scan_blur: wide(Tool::ScanBlur),
                scan_aperture: wide(Tool::Aperture), // Silver has no colour.
                grain_colour: if self.is_mono() {
                    0.0
                } else {
                    wide(Tool::GrainColour)
                },
                grain_strength: wide(Tool::GrainStrength),
                grain_tone: wide(Tool::GrainTone),
            },
            print: Printing {
                paper: self.paper as u32,
                paper_strength: wide(Tool::PaperStrength),
                paper_contrast: wide(Tool::PaperContrast),
                paper_brightness: wide(Tool::PaperBrightness),
                paper_black: wide(Tool::PaperBlack),
                paper_tone: wide(Tool::PaperTone),
                paper_size: 10.0 * wide(Tool::PaperSize),
                paper_texture: wide(Tool::PaperTexture),
                paper_gloss: wide(Tool::PaperGloss),
                paper_grain: wide(Tool::PaperGrain),
                paper_palladium: wide(Tool::PaperPalladium),
                paper_humidity: wide(Tool::PaperHumidity),
                paper_silver: wide(Tool::PaperSilver),
                paper_press: wide(Tool::PaperPress),
                paper_coating: wide(Tool::PaperCoating),
                making: Making {
                    threads: wide(Tool::ClothThreads),
                    uneven: wide(Tool::ClothUneven),
                    slubs: wide(Tool::ClothSlubs),
                    neps: wide(Tool::ClothNeps),
                    gaps: wide(Tool::ClothGaps),
                    straw: wide(Tool::ClothStraw),
                    stretch: wide(Tool::ClothStretch),
                    bleed: wide(Tool::ClothBleed),
                    wrinkles: wide(Tool::ClothWrinkles),
                    fluff: wide(Tool::WoolFluff),
                    length: wide(Tool::WoolLength),
                    curl: wide(Tool::WoolCurl),
                    tangle: wide(Tool::WoolTangle),
                    colours: wide(Tool::WoolColours),
                    pills: wide(Tool::WoolPills),
                    pattern: wide(Tool::PlasticPattern),
                    ripples: wide(Tool::BarytaRipples),
                    ripple: wide(Tool::BarytaRipple),
                    tooth: wide(Tool::BarytaTooth),
                    marks: wide(Tool::RagMarks),
                    felt: wide(Tool::RagFelt),
                    fibres: wide(Tool::RagFibres),
                },
            },
        };
        let [r, g, b] = self.balance;
        let adjust = Adjust {
            light: [
                Tool::Exposure,
                Tool::Brightness,
                Tool::Highlights,
                Tool::Shadows,
            ]
            .map(get),
            tones: [Tool::Contrast, Tool::Whites, Tool::Blacks, Tool::Sharpen].map(get),
            colour: [
                Tool::Temperature,
                Tool::Tint,
                Tool::Saturation,
                Tool::Vibrance,
            ]
            .map(get),
            balance: [r, g, b, 1.0],
            curves: std::array::from_fn(|point| std::array::from_fn(|c| self.curves[c][point])),
        };
        let open = get(Tool::LensAperture) < Tool::LensAperture.spec().max;
        let lens = if open || get(Tool::LensGlow) > 0.0 {
            Lens {
                aperture: get(Tool::LensAperture),
                vignette: get(Tool::LensVignette),
                glow: get(Tool::LensGlow),
                haze: get(Tool::LensHaze),
                softness: get(Tool::LensSoftness),
                warmth: get(Tool::LensWarmth),
                saturation: get(Tool::LensSaturation),
            }
        } else {
            Lens::default()
        };
        let mounted = self.mounted;
        // A sheet that gets old in only one way needs no choice, just an age, which is new at first.
        let (aging, aging_turn, age) = match film.print.agings() {
            &[only] => (only, mounted.aging_turn, Tool::ClothAge),
            _ => (mounted.aging, mounted.aging_turn, Tool::Age),
        };
        let mount = Mount {
            sheet: mounted.sheet,
            border: wide(Tool::Border),
            exposed: mounted.exposed,
            handling: wide(Tool::WearMarks),
            handled: mounted.handled,
            folds: mounted.folds,
            folded: mounted.folded,
            tears: self.get(Tool::Tears) as u32,
            torn: mounted.torn,
            tear_length: wide(Tool::TearLength),
            tear_width: wide(Tool::TearWidth),
            torn_edge: wide(Tool::TornEdge),
            corners: wide(Tool::BentCorners),
            thickness: wide(Tool::FoldThickness),
            wear: wide(Tool::FoldWear),
            table: self.table(),
            lit: true,
            light: wide(Tool::LampLight),
            dust: wide(Tool::Dust),
            dusted: mounted.dusted,
            aging,
            aging_turn,
            age: wide(age),
            yellowing: wide(Tool::Yellowing),
        };
        Native {
            film,
            adjust,
            lens,
            mount,
        }
    }

    pub fn save(&self) -> Value {
        let changed: Map<_, _> = self
            .values
            .iter()
            .map(|(tool, value)| (tool.spec().name.to_owned(), json!(f64::from(*value))))
            .collect();
        json!({
            "changed": changed,
            "older": self.older,
            "stock": stock_id(self.stock),
            "format": self.format,
            "filter": FILTERS[self.filter].id,
            "paper": paper_id(self.paper),
            "look": self.look.map(|look| LOOKS[look].name),
            "balance": self.balance.map(f64::from),
            "curves": self.curves.map(|curve| curve.map(f64::from)),
            "geometry": self.geometry.save(),
            "mounted": {
                "exposed": self.mounted.exposed,
                "folds": self.mounted.folds,
                "folded": self.mounted.folded,
                "torn": self.mounted.torn,
                "handled": self.mounted.handled,
                "dusted": self.mounted.dusted,
                "sheet": self.mounted.sheet,
                "aging": self.mounted.aging,
                "aging_turn": self.mounted.aging_turn,
            },
            "useCoarseProfile": self.stock_grain_mix,
        })
    }

    pub fn restore(saved: &Value) -> Option<Self> {
        let numbers = |value: &Value| -> Option<Vec<f32>> {
            let values = value.as_array()?.iter();
            values.map(|v| v.as_f64().map(|v| v as f32)).collect()
        };
        let id = saved["stock"].as_str()?;
        let curves = saved["curves"].as_array()?;
        // Edits used to have all values that differ from the usual ones, also those of their look.
        let older = !saved["changed"].is_object();
        let look = LOOKS.iter().position(|look| saved["look"] == look.name);
        let edit = Self {
            values: Tool::ALL
                .iter()
                .filter_map(|&tool| {
                    let values = &saved[if older { "values" } else { "changed" }];
                    let value = values.get(tool.spec().name)?.as_f64()?;
                    Some((tool, value as f32))
                })
                .collect(),
            stock: (0..=negative_stocks().len()).find(|&stock| stock_id(stock) == id)?,
            format: (saved["format"].as_u64()? as usize).min(FORMATS.len() - 1),
            // Edits from before there were prints have none.
            filter: FILTERS
                .iter()
                .position(|filter| saved["filter"] == filter.id)
                .unwrap_or(0),
            paper: (0..=PAPERS.len())
                .find(|&paper| saved["paper"] == paper_id(paper))
                .unwrap_or(0),
            look: look.filter(|_| !older),
            older: saved["older"].as_bool().unwrap_or(false),
            balance: numbers(&saved["balance"])?.try_into().ok()?,
            curves: curves
                .iter()
                .map(|curve| <[f32; 5]>::try_from(numbers(curve)?).ok())
                .collect::<Option<Vec<_>>>()?
                .try_into()
                .ok()?,
            geometry: Geometry::restore(&saved["geometry"])?,
            // Edits from before there were borders have none.
            mounted: {
                let number = |name: &str| saved["mounted"][name].as_u64().unwrap_or(0) as u32;
                Mounted {
                    exposed: saved["mounted"]["exposed"].as_bool().unwrap_or(false),
                    folds: number("folds").min(FOLDS.len() as u32 - 1),
                    folded: number("folded"),
                    torn: number("torn"),
                    handled: number("handled"),
                    // Dust used to turn with the folds.
                    dusted: number(if older { "folded" } else { "dusted" }),
                    sheet: number("sheet"),
                    aging: number("aging").min(AGING.len() as u32 - 1),
                    aging_turn: number("aging_turn"),
                }
            },
            stock_grain_mix: saved["useCoarseProfile"].as_bool().unwrap_or(true),
        };
        if older {
            return Some(edit.updated(saved).on_older_look(look));
        }
        Some(edit)
    }

    /// Makes up for what changed since an older edit was saved.
    fn updated(self, saved: &Value) -> Self {
        let mut edit = self;
        // A strength left at its default is not saved. If the default has changed since, which
        // was 1 for every stock, the edit keeps the look it had.
        let default = saved["stockStrengthDefault"].as_f64().unwrap_or(1.0) as f32;
        if !edit.values.contains_key(&Tool::StockStrength)
            && default != edit.initial(Tool::StockStrength)
        {
            edit.values.insert(Tool::StockStrength, default);
        }
        // There could be more for a while.
        let most = Tool::Tears.spec().max;
        if edit.get(Tool::Tears) > most {
            edit.set(Tool::Tears, most);
        }
        if let Some(gone) = saved["paper"].as_str().and_then(Gone::find) {
            gone.replace(&mut edit);
        }
        // There were three tables to choose from: off-white, white and dark.
        let table = match saved["mounted"]["ground"].as_u64() {
            Some(1) => Some([1.0, 0.0]),
            Some(2) => Some([43.0 / 255.0, 0.35]),
            _ => None,
        };
        if let Some([light, warmth]) = table {
            edit.set(Tool::TableLight, light);
            edit.set(Tool::TableWarmth, warmth);
        }
        // Prints with a border from before there were big tears stay whole.
        if saved["mounted"]["torn"].is_null() && edit.get(Tool::Border) > 0.0 {
            edit.set(Tool::Tears, 0.0);
        }
        edit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_saved_by_the_kotlin_app_open_unchanged() {
        // With an object erased, which the app no longer does. The rest still counts.
        // As Kotlin's Edit.savedSettings writes it, numbers without a fraction as integers.
        let saved = json!({
            "values": {"Exposure": 0.30000001192092896, "LensAperture": 2, "Grain": 1.5},
            "stock": "portra-400", "format": 3, "balance": [1.25, 1, 0.75],
            "curves": [[0, 0.25, 0.5, 0.75, 1], [0, 0.25, 0.625, 0.75, 1], [0, 0.25, 0.5, 0.75, 1], [0, 0.25, 0.5, 0.75, 1]],
            "geometry": {"turns": 1, "flipH": true, "flipV": false, "straighten": 2.5, "horizontal": 0, "vertical": 0,
                "ratio": 3, "constrain": true, "width": 1, "height": 0.5, "x": 0.5, "y": 0.5},
            "useCoarseProfile": true, "retouches": [{
                "patch": "a.png", "left": 1, "top": 2, "width": 3, "height": 4, "model": "migan",
                "useDetail": true, "useGrain": true
            }], "stockStrengthDefault": 1, "filmModel": 2
        });
        let edit = Edit::restore(&saved).expect("a valid edit");
        assert_eq!(stock_name(edit.stock), "Portra 400");
        // The default strength was 1 when this was saved.
        assert_eq!(edit.get(Tool::StockStrength), 1.0);
        let native = edit.native();
        assert_eq!(native.adjust.light[0], 0.3);
        assert_eq!(native.adjust.curves[2], [0.5, 0.625, 0.5, 0.5]);
        assert_eq!(native.film.negative.negative_width, 56.0);
        assert_eq!(native.film.negative.negative_stock, edit.stock as u32);
        assert_eq!(native.lens.aperture, 2.0);
        assert!(
            !native.film.print.prints(),
            "no print that it was not saved with"
        );
        assert!(edit.save().get("retouches").is_none());
        assert_eq!(Edit::restore(&edit.save()), Some(edit));
    }

    /// An edit as it was saved when it had all values of its look, and every look had the same wear.
    fn saved_before(edit: &Edit) -> Value {
        let mut saved = edit.save();
        let object = saved.as_object_mut().unwrap();
        object.remove("changed");
        object.remove("older");
        let mounted = object["mounted"].as_object_mut().unwrap();
        mounted.remove("handled");
        mounted.remove("dusted");
        // Its print was folded.
        if object["look"] == "Palladium" {
            object["mounted"]["folds"] = json!(1);
        }
        let framed = edit.look.is_some_and(|look| look != CLEAN);
        let mut values = Map::new();
        for &tool in Tool::ALL {
            let value = match tool {
                Tool::Border if framed => edit.own(tool).unwrap_or(10.0),
                Tool::Tears if framed => edit.own(tool).unwrap_or(0.0),
                Tool::Dust => edit.own(tool).unwrap_or(1.0),
                Tool::WearMarks | Tool::TearLength | Tool::LampLight => continue,
                // These did not follow the strength.
                Tool::PaperTexture | Tool::FoldThickness | Tool::FoldWear => {
                    let full = edit.clone().with(Tool::LookStrength, 1.0);
                    full.get(tool)
                }
                _ => edit.get(tool),
            };
            // Usual values were left out.
            if value != edit.initial(tool) {
                values.insert(tool.spec().name.into(), json!(f64::from(value)));
            }
        }
        object.insert("values".into(), values.into());
        object.insert(
            "stockStrengthDefault".into(),
            json!(f64::from(edit.initial(Tool::StockStrength))),
        );
        saved
    }

    #[test]
    fn older_edits_open_as_they_were_and_let_go_with_the_next_look() {
        use Tool::*;
        for look in 1..LOOKS.len() {
            for strength in [1.0, 0.5, 1.5] {
                let edit = Edit::plain().with_look(look).with(LookStrength, strength);
                let mut saved = saved_before(&edit);
                saved["mounted"]["folded"] = json!(7);
                let old = Edit::restore(&saved).unwrap();
                let mount = old.native().mount;
                assert_eq!([mount.border, mount.dust, mount.handling], [10.0, 1.0, 1.0]);
                assert_eq!([mount.light, mount.tear_length], [1.0, 1.0]);
                assert_eq!((mount.tears, mount.dusted, mount.handled), (0, 7, 0));
                assert_eq!(old.get(PaperTexture), 1.0);
                assert_eq!(old.native().film.negative, edit.native().film.negative);
                assert_eq!(old.native().film.clouds, edit.native().film.clouds);
                assert_eq!(old.native().lens, edit.native().lens);
                // Its film and tones are those of the look, so its slider still moves them.
                for tool in [Grain, StockStrength, PaperContrast, PaperStrength, LensGlow] {
                    assert_eq!(old.own(tool), None, "{} {tool:?}", LOOKS[look].name);
                }
                assert_eq!(Edit::restore(&old.save()), Some(old.clone()));
                for next in 1..LOOKS.len() {
                    let mut fresh = Edit::plain().with_look(next);
                    let folds = fresh.mounted.folds;
                    fresh.mounted = old.mounted;
                    fresh.mounted.folds = folds;
                    assert_eq!(old.with_look(next), fresh, "{}", LOOKS[look].name);
                }
            }
        }
        // What was chosen by hand stays.
        let edit = Edit::plain()
            .with_look(2)
            .with(Border, 15.0)
            .with(Tears, 2.0);
        let old = Edit::restore(&saved_before(&edit)).unwrap().with_look(7);
        assert_eq!(
            [old.get(Border), old.get(Tears), old.get(Dust)],
            [15.0, 2.0, 0.0]
        );
        // Looks had no border for a while. It comes with the next one.
        let bare = Edit::plain()
            .with_look(2)
            .with(Border, 0.0)
            .with(Tears, 1.0);
        let old = Edit::restore(&saved_before(&bare)).unwrap();
        assert_eq!([old.get(Border), old.get(Tears)], [0.0, 1.0]);
        assert_eq!(old.with_look(1).get(Border), 10.0);
    }

    #[test]
    fn edits_of_older_versions_open_with_the_current_look() {
        let edit = Edit::plain().with_look(1).with(Tool::LensAperture, 2.0);
        for model in 1..=10 {
            let mut saved = edit.save();
            // Versions up to 0.40 saved these.
            saved["filmModel"] = json!(model);
            saved["medium"] = json!(1);
            saved["changed"]["Enlargement"] = json!(12.0);
            let opened = Edit::restore(&saved).unwrap();
            assert_eq!(opened, edit, "{model}");
            assert!(opened.native().mount.lit);
        }
    }

    #[test]
    fn papers_that_are_gone_open_on_the_closest_one() {
        let open = |id: &str, edit: &Edit| {
            let mut saved = saved_before(edit);
            saved["paper"] = id.into();
            Edit::restore(&saved).unwrap()
        };
        for gone in &GONE {
            let edit = open(gone.id, &Edit::plain());
            assert_eq!(paper_id(edit.paper), gone.now);
            assert_eq!(Edit::restore(&edit.save()), Some(edit));
        }
        assert_eq!(open("silver", &Edit::plain()).get(Tool::PaperSilver), 1.0);
        let bleached = open("soft", &Edit::plain().with(Tool::PaperBrightness, 0.9));
        assert_eq!(bleached.get(Tool::PaperSilver), 0.0);
        assert_eq!(bleached.get(Tool::PaperBrightness), 1.0);
        let toned = Edit::plain().with(Tool::PaperTone, 0.5);
        assert_eq!(open("cyanotype", &toned).get(Tool::PaperTone), 0.0);
        // Those with a look still have it, and its slider still moves it.
        for (name, id, before) in [
            ("Natural", "soft", [0.0, 0.0, 0.0]),
            ("Portrait", "soft", [-0.1, 0.2, 0.1]),
            ("Golden", "warm", [0.0, 0.0, 0.2]),
            ("Smooth", "warm-fibre", [-0.1, 0.1, 0.0]),
            ("Silver", "silver", [0.0, 0.0, 0.0]),
        ] {
            let look = LOOKS.iter().position(|look| look.name == name).unwrap();
            let now = Edit::plain().with_look(look);
            let old = now
                .clone()
                .with(Tool::PaperContrast, before[0])
                .with(Tool::PaperBrightness, before[1])
                .with(Tool::PaperTone, before[2])
                .with(Tool::PaperBlack, 0.0);
            let opened = open(id, &old);
            assert_eq!(opened.look(), Some(look), "{name}");
            for tool in TONES {
                assert_eq!(opened.own(tool), None, "{name} {tool:?}");
            }
        }
    }

    #[test]
    fn a_tool_alone_keeps_its_film_and_paper() {
        let edit = Edit::plain()
            .with(Tool::Exposure, 2.0)
            .with(Tool::Contrast, 0.5)
            .with(Tool::PaperTone, 0.5)
            .with(Tool::Grain, 2.0);
        let alone = edit.alone(Tool::Contrast);
        assert_eq!(
            alone,
            Edit::plain()
                .with(Tool::Contrast, 0.5)
                .with(Tool::Grain, 2.0)
        );
        assert_eq!(edit.alone(Tool::LookStrength).get(Tool::PaperTone), 0.5);
    }

    #[test]
    fn a_sheet_is_as_it_was_made_until_told_otherwise() {
        // These have settings of their own.
        const SHARED: [Tool; 7] = [
            Tool::PaperTexture,
            Tool::PaperGloss,
            Tool::PaperGrain,
            Tool::PaperPalladium,
            Tool::PaperHumidity,
            Tool::PaperPress,
            Tool::PaperCoating,
        ];
        assert_eq!(
            Edit::default().native().film.print.making,
            Making::default()
        );
        let mut tools = std::collections::BTreeSet::new();
        for paper in 1..=PAPERS.len() {
            for &tool in making(paper) {
                let mut edit = Edit::plain();
                edit.paper = paper;
                edit.set(tool, tool.spec().max);
                if SHARED.contains(&tool) {
                    continue;
                }
                tools.insert(tool);
                assert_ne!(
                    edit.native().film.print.making,
                    Making::default(),
                    "{tool:?}"
                );
                assert_eq!(Edit::restore(&edit.save()), Some(edit));
            }
        }
        assert_eq!(tools.len(), 22);
    }

    #[test]
    fn a_border_and_folds_are_saved_and_outlive_a_look() {
        let mut edit = Edit::plain()
            .with_look(1)
            .with(Tool::Border, 12.0)
            .with(Tool::Tears, 4.0)
            .with(Tool::FoldWear, 0.8)
            .with(Tool::TableLight, 0.4)
            .with(Tool::TableColour, 0.6)
            .with(Tool::TableHue, 30.0);
        edit.mounted = Mounted {
            exposed: true,
            folds: 2,
            folded: 7,
            torn: 9,
            handled: 3,
            dusted: 5,
            sheet: 6,
            aging: 2,
            aging_turn: 4,
        };
        assert_eq!(Edit::restore(&edit.save()), Some(edit.clone()));
        // All of it was set by hand, but for what the look brings by itself.
        let other = edit.with_look(2);
        assert_eq!(other.mounted, edit.mounted);
        for tool in [Tool::Border, Tool::Tears, Tool::FoldWear, Tool::TableHue] {
            assert_eq!(other.get(tool), edit.get(tool));
        }
        assert_ne!(other.get(Tool::Dust), edit.get(Tool::Dust));
        assert_eq!(edit.native().mount.tears, 4);
        // A new border comes with a tear, but an old one does not get any.
        let new = Edit::plain().with(Tool::Border, 12.0);
        assert_eq!(new.native().mount.tears, 1);
        assert_eq!(Edit::restore(&new.save()), Some(new.clone()));
        let mut old = saved_before(&new);
        old["mounted"].as_object_mut().unwrap().remove("torn");
        assert_eq!(Edit::restore(&old).unwrap().native().mount.tears, 0);
        let mut old = edit.save();
        old.as_object_mut().unwrap().remove("mounted");
        assert_eq!(Edit::restore(&old).unwrap().mounted, Mounted::default());
        let frame = [4000, 3000];
        assert_eq!(Edit::default().framed(frame), frame);
        assert!(edit.framed(frame)[0] > 4000);
    }

    #[test]
    fn the_tables_of_older_edits_became_sliders() {
        let table = |ground: u32| {
            let mut saved = saved_before(&Edit::plain());
            saved["mounted"]["ground"] = ground.into();
            let edit = Edit::restore(&saved).unwrap();
            assert_eq!(Edit::restore(&edit.save()), Some(edit.clone()));
            edit.native().mount.table.codes()
        };
        let apart = table(0).into_iter().zip(Table::default().codes());
        assert!(apart.map(|(a, b)| (a - b).abs()).all(|gap| gap < 1e-5));
        assert_eq!(table(1), [1.0; 3]);
        assert!(table(2).iter().all(|code| (0.14..0.18).contains(code)));
    }

    #[test]
    fn every_slider_stop_is_a_fixed_point() {
        let edit = Edit::default();
        for &tool in Tool::ALL {
            let top = edit.top(tool);
            let stops = tool.stops(top);
            for stop in 0..=stops {
                let value = tool.value_at(stop as f32 / stops as f32, top);
                let again = tool.value_at(tool.position(value, top), top);
                assert_eq!(value, again, "{tool:?} stop {stop}");
            }
        }
    }

    #[test]
    fn values_read_as_in_the_kotlin_app() {
        assert_eq!(Tool::Exposure.display(-0.3), "-0.3 EV");
        assert_eq!(Tool::Exposure.display(0.0), "0.0 EV");
        assert_eq!(Tool::Contrast.display(-0.05), "-5%");
        assert_eq!(Tool::LensAperture.display(1.4), "f/1.4");
        assert_eq!(Tool::GrainSize.display(1.0), "1.00×");
        assert_eq!(Tool::GrainTone.display(0.25), "Highlights 25%");
    }
}
