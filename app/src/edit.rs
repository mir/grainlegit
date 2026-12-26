//! The settings of an edit, saved in the format of the Kotlin app before 0.22.

use crate::geometry::Geometry;
use crate::looks::{CLEAN, LOOKS};
use grainlegit_renderer::{
    Adjust, Edit as Native, FILM_MODEL, FILTERS, FOLDS, GROUNDS, Lens, Making, Mount, PAPERS,
    Settings, auto_grain_size, negative_stocks,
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
}

macro_rules! tools {
    ($($name:ident $title:literal $min:literal $max:literal $initial:literal $steps:literal $unit:literal $log:literal;)*) => {
        /// The names are part of the saved format.
        #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
        pub enum Tool { $($name),* }

        impl Tool {
            pub const ALL: &[Tool] = &[$(Tool::$name),*];

            pub fn spec(self) -> &'static Spec {
                match self {
                    $(Tool::$name => &Spec {
                        name: stringify!($name), title: $title, min: $min, max: $max, initial: $initial,
                        steps: $steps, unit: $unit, logarithmic: $log,
                    }),*
                }
            }
        }
    };
}

tools! {
    Exposure "Exposure" -3.0 3.0 0.0 60 " EV" false;
    Brightness "Brightness" -1.0 1.0 0.0 40 "" false;
    Highlights "Highlights" -1.0 1.0 0.0 40 "" false;
    Shadows "Shadows" -1.0 1.0 0.0 40 "" false;
    Contrast "Contrast" -1.0 1.0 0.0 40 "" false;
    Whites "Whites" -1.0 1.0 0.0 40 "" false;
    Blacks "Blacks" -1.0 1.0 0.0 40 "" false;
    Curves "Curves" -1.0 1.0 0.0 40 "" false;
    Temperature "Temperature" -1.0 1.0 0.0 40 "" false;
    Tint "Tint" -1.0 1.0 0.0 40 "" false;
    Saturation "Saturation" -1.0 1.0 0.0 40 "" false;
    Vibrance "Vibrance" -1.0 1.0 0.0 40 "" false;
    WhiteBalance "WB picker" -1.0 1.0 0.0 40 "" false;
    Sharpen "Sharpen" 0.0 2.0 0.0 40 "" false;
    CameraExposure "Negative exposure" -2.0 2.0 0.0 40 " EV" false;
    StockStrength "Stock strength" 0.0 4.0 2.0 40 "×" false;
    LensAperture "Aperture" 1.4 5.6 5.6 12 "" false;
    LensVignette "Vignette" -4.0 0.0 -2.3 40 " EV" false;
    LensGlow "Glow" 0.0 1.0 0.30 100 "" false;
    LensHaze "Haze" 0.0 0.12 0.03 12 "" false;
    LensSoftness "Softness" 0.0 1.0 0.35 100 "" false;
    LensWarmth "Edge warmth" -1.0 1.0 0.12 200 "" false;
    LensSaturation "Edge saturation" -1.0 1.0 -0.15 200 "" false;
    LensGhosts "Ghosts" 0.0 1.0 0.0 100 "" false;
    Grain "Grain amount" 0.0 3.0 1.0 60 "×" false;
    GrainSize "Grain size" 0.1 15.85 1.0 22 "×" true;
    GrainColour "Grain colour" 0.0 1.0 0.25 100 "" false;
    GrainStrength "Grain strength" 0.0 2.0 1.0 40 "×" false;
    GrainTone "Grain tone" -1.0 1.0 0.0 40 "" false;
    GrainLoad "Dye per cloud" 0.1 8.0 1.0 158 "×" false;
    CoarseFraction "Coarse fraction" 0.0 1.0 0.24 100 "" false;
    RedCloudSize "Red cloud size" 0.25 4.0 1.0 14 "×" true;
    GreenCloudSize "Green cloud size" 0.25 4.0 1.0 14 "×" true;
    BlueCloudSize "Blue cloud size" 0.25 4.0 1.0 14 "×" true;
    Development "Development" -2.0 2.0 0.0 80 "" false;
    PrintExposure "Print exposure" -4.0 4.0 0.0 80 " EV" false;
    Enlargement "Enlargement" 1.0 30.0 6.0 58 "×" false;
    EnlargerBlur "Enlarger blur" 0.0 150.0 0.0 150 " µm" false;
    PrintGrain "Print grain" 0.0 4.0 1.0 80 "×" false;
    Cyan "Red light" -4.0 4.0 0.0 80 " EV" false;
    Magenta "Green light" -4.0 4.0 0.0 80 " EV" false;
    Yellow "Blue light" -4.0 4.0 0.0 80 " EV" false;
    ScanBlur "Scan blur" 0.0 8.0 0.0 40 " px" false;
    Aperture "Scan aperture" 1.0 8.0 1.0 35 " px" false;
    PaperStrength "Paper strength" 0.0 1.5 1.0 30 "" false;
    PaperContrast "Print contrast" -1.0 1.0 0.0 40 "" false;
    PaperBrightness "Print brightness" -1.0 1.0 0.0 40 "" false;
    PaperBlack "Print blacks" -1.0 1.0 0.0 40 "" false;
    PaperTone "Print tone" -1.0 1.0 0.0 40 "" false;
    PaperTexture "Paper texture" 0.0 3.0 1.0 60 "×" false;
    PaperGloss "Paper gloss" -1.0 1.0 0.0 40 "" false;
    PaperGrain "Paper grain" 0.0 4.0 1.0 80 "×" false;
    PaperSize "Print size" 10.0 100.0 25.0 18 " cm" false;
    PaperPalladium "Palladium" 0.0 1.0 0.0 20 "" false;
    PaperHumidity "Humidity" 32.0 80.0 55.0 48 "%" false;
    PaperSilver "Bleach bypass" 0.0 1.0 0.0 20 "" false;
    PaperPress "Press" -1.0 1.0 0.0 40 "" false;
    PaperCoating "Brushwork" 0.0 3.0 1.0 60 "×" false;
    Border "Border" 0.0 20.0 0.0 40 " mm" false;
    Tears "Big tears" 0.0 4.0 1.0 4 "" false;
    FoldThickness "Fold thickness" 0.25 4.0 1.0 16 "×" true;
    FoldWear "Fold wear" 0.0 1.0 0.35 20 "" false;
    Dust "Dust" 0.0 5.0 1.0 50 "×" false;
    ClothThreads "Thread size" 0.5 2.0 1.0 14 "×" true;
    ClothUneven "Uneven yarn" 0.0 2.0 1.0 40 "×" false;
    ClothSlubs "Slubs" 0.0 3.0 1.0 60 "×" false;
    ClothNeps "Neps" 0.0 4.0 1.0 80 "×" false;
    ClothGaps "Gaps" 0.0 2.0 1.0 40 "×" false;
    ClothStraw "Straw" 0.0 4.0 1.0 80 "×" false;
    ClothStretch "Stretch" 0.0 3.0 1.0 60 "×" false;
    ClothBleed "Ink bleed" 0.0 3.0 1.0 60 "×" false;
    ClothWrinkles "Wrinkles" 0.0 3.0 1.0 60 "×" false;
    WoolFluff "Fluff" 0.0 2.0 1.0 40 "×" false;
    WoolLength "Fibre length" 0.5 2.0 1.0 14 "×" true;
    WoolCurl "Curl" 0.0 2.0 1.0 40 "×" false;
    WoolTangle "Tangle" 0.0 3.0 1.0 60 "×" false;
    WoolColours "Fibre colours" 0.0 3.0 1.0 60 "×" false;
    WoolPills "Pills" 0.0 4.0 1.0 80 "×" false;
    PlasticPattern "Pattern size" 0.5 2.0 1.0 14 "×" true;
    BarytaRipples "Ripples" 0.0 3.0 1.0 60 "×" false;
    BarytaRipple "Ripple size" 0.5 2.0 1.0 14 "×" true;
    BarytaTooth "Fine tooth" 0.0 3.0 1.0 60 "×" false;
    RagMarks "Felt marks" 0.0 3.0 1.0 60 "×" false;
    RagFelt "Felt size" 0.5 2.0 1.0 14 "×" true;
    RagFibres "Fibres" 0.0 3.0 1.0 60 "×" false;
    LookStrength "Look strength" 0.0 1.5 1.0 30 "" false;
    Straighten "Straighten" -45.0 45.0 0.0 180 "°" false;
    Horizontal "Horizontal" -30.0 30.0 0.0 120 "°" false;
    Vertical "Vertical" -30.0 30.0 0.0 120 "°" false;
    Stock "Stock" -1.0 1.0 0.0 40 "" false;
    Format "Format" -1.0 1.0 0.0 40 "" false;
    Medium "Medium" -1.0 1.0 0.0 40 "" false;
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
            Tool::PaperTone if value < -0.005 => format!("Cool {}%", round(-value * 100.0)),
            Tool::PaperTone if value > 0.005 => format!("Warm {}%", round(value * 100.0)),
            Tool::PaperTone => "Neutral".into(),
            Tool::PaperBlack if value < -0.005 => format!("Deep {}%", round(-value * 100.0)),
            Tool::PaperBlack if value > 0.005 => format!("Faded {}%", round(value * 100.0)),
            Tool::PaperGloss if value < -0.005 => format!("Matte {}%", round(-value * 100.0)),
            Tool::PaperGloss if value > 0.005 => format!("Gloss {}%", round(value * 100.0)),
            Tool::PaperGloss => "As made".into(),
            Tool::PaperPress if value < -0.005 => format!("Hot {}%", round(-value * 100.0)),
            Tool::PaperPress if value > 0.005 => format!("Rough {}%", round(value * 100.0)),
            Tool::PaperPress => "As made".into(),
            Tool::Border if value == 0.0 => "Off".into(),
            Tool::Tears | Tool::Dust if value == 0.0 => "None".into(),
            Tool::Tears => decimals(value, 0),
            Tool::PaperSize | Tool::PaperHumidity => decimals(value, 0) + spec.unit,
            _ if !spec.unit.is_empty() => decimals(value, 1) + spec.unit,
            _ => format!("{}%", round(value * 100.0) + 0.0),
        }
    }

    /// Whether it is about the print as an object. A look has folds of its own, but the border, the
    /// number of tears and the dust stay when it changes.
    pub fn mounts(self) -> bool {
        matches!(
            self,
            Tool::Border | Tool::Tears | Tool::FoldThickness | Tool::FoldWear | Tool::Dust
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
    pub ground: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Only values that differ from their default.
    values: BTreeMap<Tool, f32>,
    /// Zero is the generic negative.
    pub stock: usize,
    pub format: usize,
    pub medium: u32,
    /// Its place in [FILTERS]. Only black-and-white films use it.
    pub filter: usize,
    /// Its place in [PAPERS] plus one. Zero is the bare scan.
    pub paper: usize,
    /// The look that it began with, as its place in [LOOKS].
    pub(crate) look: Option<usize>,
    pub balance: [f32; 3],
    /// RGB, red, green and blue, each at five fixed points.
    pub curves: [[f32; 5]; 4],
    pub geometry: Geometry,
    pub mounted: Mounted,
    pub stock_grain_mix: bool,
    pub film_model: u32,
}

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
            medium: 0,
            filter: 0,
            paper: 0,
            look: None,
            balance: [1.0; 3],
            curves: [NEUTRAL_CURVE; 4],
            geometry: Geometry::default(),
            mounted: Mounted::default(),
            stock_grain_mix: true,
            film_model: FILM_MODEL,
        }
    }

    /// Whether the lens is open, and has the weaker faults from before film model 7.
    pub fn has_older_lens(&self) -> bool {
        self.film_model < 7 && self.get(Tool::LensAperture) < Tool::LensAperture.spec().max
    }

    /// Whether it is on cloth from before film model 9, which changed all of it.
    pub fn has_older_cloth(&self) -> bool {
        self.film_model < 9 && matches!(paper_id(self.paper), "linen" | "cotton" | "wool")
    }

    /// Whether it is a print from before film model 10, which put a lamp beside all of them.
    pub fn has_older_light(&self) -> bool {
        self.film_model < 10 && self.paper > 0
    }

    /// The same settings in the current film model.
    pub fn updated(&self) -> Self {
        Self {
            film_model: FILM_MODEL,
            ..self.clone()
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
            Tool::LensGlow => {
                let aperture = self.get(Tool::LensAperture) / Tool::LensAperture.spec().min;
                spec.initial * (1.0 - aperture.log2()).clamp(0.0, 1.0).powi(2)
            }
            _ => spec.initial,
        }
    }

    pub fn get(&self, tool: Tool) -> f32 {
        match self.values.get(&tool) {
            // A strength may have been saved before its stock's range was capped.
            Some(value) if tool == Tool::StockStrength => value.min(self.top(tool)),
            Some(value) => *value,
            None => self.initial(tool),
        }
    }

    pub fn set(&mut self, tool: Tool, value: f32) {
        if value == self.initial(tool) {
            self.values.remove(&tool);
        } else {
            self.values.insert(tool, value);
        }
    }

    /// Without what else changes the tones, which could hide what this tool does.
    pub fn alone(&self, tool: Tool) -> Self {
        const TONES: [Tool; 7] = [
            Tool::CameraExposure,
            Tool::Development,
            Tool::PaperContrast,
            Tool::PaperBrightness,
            Tool::PaperBlack,
            Tool::PaperTone,
            Tool::PaperSilver,
        ];
        let mut edit = self.clone();
        edit.balance = Self::plain().balance;
        edit.curves = [NEUTRAL_CURVE; 4];
        edit.values.retain(|&other, _| {
            // A look is made of tones.
            let tones = tool != Tool::LookStrength && TONES.contains(&other);
            other == tool || !(other.adjusts() || tones)
        });
        edit
    }

    pub fn with(mut self, tool: Tool, value: f32) -> Self {
        self.set(tool, value);
        self
    }

    pub fn with_stock(mut self, stock: usize) -> Self {
        if stock != self.stock {
            // Clean has no grain, but a film that is put in its place brings its own.
            if self.look() == Some(CLEAN) && self.get(Tool::Grain) == 0.0 {
                self.values.remove(&Tool::Grain);
            }
            self.stock = stock;
            self.values.remove(&Tool::StockStrength);
            // The film model of 0.19 has no black-and-white films.
            if self.is_mono() && self.film_model < 2 {
                self.film_model = FILM_MODEL;
            }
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

    pub fn native(&self) -> Native {
        let get = |tool| self.get(tool);
        let wide = |tool| f64::from(self.get(tool));
        let printed = |tool: Tool, direct: f64| if self.medium == 0 { direct } else { wide(tool) };
        let film = Settings {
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
            negative_width: FORMATS[self.format].1.into(),
            exposure: wide(Tool::CameraExposure),
            development: wide(Tool::Development),
            enlargement: printed(Tool::Enlargement, 6.0),
            enlarger_blur: printed(Tool::EnlargerBlur, 0.0),
            print_exposure: printed(Tool::PrintExposure, 0.0),
            print_lights: [
                printed(Tool::Cyan, 0.0),
                printed(Tool::Magenta, 0.0),
                printed(Tool::Yellow, 0.0),
            ],
            print_grain: printed(Tool::PrintGrain, 1.0),
            scan_blur: wide(Tool::ScanBlur),
            scan_aperture: wide(Tool::Aperture),
            // Silver has no colour.
            grain_colour: if self.is_mono() {
                0.0
            } else {
                wide(Tool::GrainColour)
            },
            grain_strength: wide(Tool::GrainStrength),
            grain_tone: wide(Tool::GrainTone),
            stock_strength: wide(Tool::StockStrength),
            print_medium: self.medium,
            negative_stock: self.stock as u32,
            film_model: self.film_model,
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
            filter: self.filter as u32,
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
                ghosts: get(Tool::LensGhosts),
            }
        } else {
            Lens::default()
        };
        let mounted = self.mounted;
        let mount = Mount {
            border: wide(Tool::Border),
            exposed: mounted.exposed,
            folds: mounted.folds,
            folded: mounted.folded,
            tears: self.get(Tool::Tears) as u32,
            torn: mounted.torn,
            thickness: wide(Tool::FoldThickness),
            wear: wide(Tool::FoldWear),
            ground: mounted.ground,
            lit: self.film_model >= 10,
            dust: wide(Tool::Dust),
        };
        Native {
            film,
            adjust,
            lens,
            mount,
        }
    }

    pub fn save(&self) -> Value {
        let values: Map<_, _> = self
            .values
            .iter()
            .map(|(tool, value)| (tool.spec().name.to_owned(), json!(f64::from(*value))))
            .collect();
        json!({
            "values": values,
            "stock": stock_id(self.stock),
            "format": self.format,
            "medium": self.medium,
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
                "ground": self.mounted.ground,
            },
            "useCoarseProfile": self.stock_grain_mix,
            "stockStrengthDefault": f64::from(self.initial(Tool::StockStrength)),
            "filmModel": self.film_model,
        })
    }

    pub fn restore(saved: &Value) -> Option<Self> {
        let numbers = |value: &Value| -> Option<Vec<f32>> {
            let values = value.as_array()?.iter();
            values.map(|v| v.as_f64().map(|v| v as f32)).collect()
        };
        let id = saved["stock"].as_str()?;
        let curves = saved["curves"].as_array()?;
        let mut edit = Self {
            values: Tool::ALL
                .iter()
                .filter_map(|&tool| {
                    let value = saved["values"].get(tool.spec().name)?.as_f64()?;
                    Some((tool, value as f32))
                })
                .collect(),
            stock: (0..=negative_stocks().len()).find(|&stock| stock_id(stock) == id)?,
            format: (saved["format"].as_u64()? as usize).min(FORMATS.len() - 1),
            medium: saved["medium"].as_u64()?.min(2) as u32,
            // Edits from before there were prints have none.
            filter: FILTERS
                .iter()
                .position(|filter| saved["filter"] == filter.id)
                .unwrap_or(0),
            paper: (0..=PAPERS.len())
                .find(|&paper| saved["paper"] == paper_id(paper))
                .unwrap_or(0),
            look: LOOKS.iter().position(|look| saved["look"] == look.name),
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
                    ground: number("ground").min(GROUNDS.len() as u32 - 1),
                }
            },
            stock_grain_mix: saved["useCoarseProfile"].as_bool().unwrap_or(true),
            // Edits from 0.19 and earlier keep the look they were saved with.
            film_model: saved["filmModel"].as_u64().unwrap_or(1) as u32,
        };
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
        // Prints with a border from before there were big tears stay whole.
        if saved["mounted"]["torn"].is_null() && edit.get(Tool::Border) > 0.0 {
            edit.set(Tool::Tears, 0.0);
        }
        // Only an open lens tells model 6 from 7, so the others get the current lens.
        if edit.film_model == 6 && !edit.has_older_lens() {
            edit.film_model = 7;
        }
        // Likewise, only cloth tells models 7 and 8 from 9.
        if matches!(edit.film_model, 7 | 8) && !edit.has_older_cloth() {
            edit.film_model = 9;
        }
        // And only prints tell model 9 from 10.
        if edit.film_model == 9 && !edit.has_older_light() {
            edit.film_model = 10;
        }
        Some(edit)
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
            "stock": "portra-400", "format": 3, "medium": 0, "balance": [1.25, 1, 0.75],
            "curves": [[0, 0.25, 0.5, 0.75, 1], [0, 0.25, 0.625, 0.75, 1], [0, 0.25, 0.5, 0.75, 1], [0, 0.25, 0.5, 0.75, 1]],
            "geometry": {"turns": 1, "flipH": true, "flipV": false, "straighten": 2.5, "horizontal": 0, "vertical": 0,
                "ratio": 3, "constrain": true, "width": 1, "height": 0.5, "x": 0.5, "y": 0.5},
            "useCoarseProfile": true, "retouches": [{
                "patch": "a.png", "left": 1, "top": 2, "width": 3, "height": 4, "model": "migan",
                "useDetail": true, "useGrain": true
            }], "stockStrengthDefault": 1, "filmModel": 2
        });
        let edit = Edit::restore(&saved).expect("a valid edit");
        assert_eq!(stock_name(edit.stock), "Kodak Portra 400");
        // The default strength was 1 when this was saved.
        assert_eq!(edit.get(Tool::StockStrength), 1.0);
        let native = edit.native();
        assert_eq!(native.adjust.light[0], 0.3);
        assert_eq!(native.adjust.curves[2], [0.5, 0.625, 0.5, 0.5]);
        assert_eq!(native.film.negative_width, 56.0);
        assert_eq!(native.film.negative_stock, edit.stock as u32);
        assert_eq!(native.lens.aperture, 2.0);
        assert!(!native.film.prints(), "no print that it was not saved with");
        assert!(edit.save().get("retouches").is_none());
        assert_eq!(Edit::restore(&edit.save()), Some(edit));
    }

    #[test]
    fn edits_without_a_film_model_keep_the_old_one() {
        let mut saved = Edit::default().save();
        saved.as_object_mut().unwrap().remove("filmModel");
        assert_eq!(Edit::restore(&saved).unwrap().film_model, 1);
    }

    #[test]
    fn edits_keep_their_lens_if_it_is_open() {
        for (aperture, model) in [(5.6, FILM_MODEL), (2.0, 6)] {
            let mut saved = Edit::default().with(Tool::LensAperture, aperture).save();
            saved["filmModel"] = json!(6);
            assert_eq!(Edit::restore(&saved).unwrap().film_model, model);
        }
    }

    #[test]
    fn edits_keep_the_cloth_they_were_printed_on() {
        for (id, own) in [
            ("cotton", true),
            ("linen", true),
            ("wool", true),
            ("fibre", false),
        ] {
            for model in [7, 8] {
                let mut edit = Edit::default();
                edit.paper = PAPERS.iter().position(|paper| paper.id == id).unwrap() + 1;
                let mut saved = edit.save();
                saved["filmModel"] = json!(model);
                let opened = Edit::restore(&saved).unwrap();
                let expected = if own { model } else { 9 };
                assert_eq!(opened.film_model, expected, "{id}");
                assert_eq!(opened.has_older_cloth(), own, "{id}");
                assert!(!opened.updated().has_older_cloth());
            }
        }
    }

    #[test]
    fn prints_keep_the_light_they_were_saved_with() {
        for (paper, model) in [(0, FILM_MODEL), (1, 9)] {
            let mut edit = Edit::plain();
            edit.paper = paper;
            assert!(edit.native().mount.lit);
            let mut saved = edit.save();
            saved["filmModel"] = json!(9);
            let opened = Edit::restore(&saved).unwrap();
            assert_eq!(opened.film_model, model);
            assert_eq!(opened.has_older_light(), paper > 0);
            assert_eq!(opened.native().mount.lit, paper == 0);
            assert!(opened.updated().native().mount.lit);
        }
    }

    #[test]
    fn edits_keep_the_paper_they_were_printed_on() {
        let printed = Edit::plain().with_look(1);
        let mut saved = printed.save();
        saved["filmModel"] = json!(2);
        let old = Edit::restore(&saved).unwrap();
        assert!(old.native().film.prints() && !old.native().film.darkroom());
        assert!(printed.native().film.darkroom());
        saved["filmModel"] = json!(3);
        saved["paper"] = json!("platinum");
        let plain = Edit::restore(&saved).unwrap();
        assert_eq!(plain.native().film.iron(), false, "no chemistry yet");
        assert!(plain.updated().native().film.iron());
        let mono = old.with_stock(9);
        assert_eq!(
            mono.film_model, 2,
            "another film is no reason for another paper"
        );
    }

    #[test]
    fn papers_that_are_gone_open_on_the_closest_one() {
        let open = |id: &str, edit: &Edit| {
            let mut saved = edit.save();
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
            assert_eq!(open(id, &old), now, "{name}");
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
        assert_eq!(Edit::default().native().film.making, Making::default());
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
                assert_ne!(edit.native().film.making, Making::default(), "{tool:?}");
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
            .with(Tool::FoldWear, 0.8);
        edit.mounted = Mounted {
            exposed: true,
            folds: 2,
            folded: 7,
            torn: 9,
            ground: 1,
        };
        assert_eq!(Edit::restore(&edit.save()), Some(edit.clone()));
        // The folds are those of the look, and the tears are in other places.
        let other = edit.with_look(2).native().mount;
        let own = edit.native().mount;
        assert_eq!(
            Mount {
                folds: own.folds,
                folded: own.folded,
                torn: own.torn,
                thickness: own.thickness,
                wear: own.wear,
                ..other
            },
            own
        );
        assert_eq!(edit.native().mount.tears, 4);
        // A new border comes with a tear, but an old one does not get any.
        let new = Edit::plain().with(Tool::Border, 12.0);
        assert_eq!(new.native().mount.tears, 1);
        assert_eq!(Edit::restore(&new.save()), Some(new.clone()));
        let mut old = new.save();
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
        assert_eq!(Tool::EnlargerBlur.display(2.25), "2.3 µm");
    }
}
