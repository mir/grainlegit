//! How the menu is composed: the tabs, their sections, and the controls of each for an edit.

use crate::edit::{Edit, FORMATS, Tool, making, paper_name, sheet_title, stock_name};
use crate::state::Sheet;
use grainlegit_renderer::{AGING, BorderStyle, FILTERS, FOLDS};

/// The tabs, in the order in which a photo passes them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Panel {
    Looks,
    Adjust,
    Lens,
    Film,
    Print,
    Table,
}

/// A row of controls about one thing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Section {
    Looks,
    Light,
    Colour,
    Glass,
    Edges,
    Stock,
    Grain,
    Clouds,
    Paper,
    Tones,
    Texture,
    Border,
    Behind,
    Folds,
    Age,
}

impl Panel {
    pub const ALL: [Self; 6] = [
        Self::Looks,
        Self::Adjust,
        Self::Lens,
        Self::Film,
        Self::Print,
        Self::Table,
    ];

    pub fn sections(self) -> &'static [Section] {
        match self {
            Self::Looks => &[Section::Looks],
            Self::Adjust => &[Section::Light, Section::Colour],
            Self::Lens => &[Section::Glass, Section::Edges],
            Self::Film => &[Section::Stock, Section::Grain, Section::Clouds],
            Self::Print => &[Section::Paper, Section::Tones, Section::Texture],
            Self::Table => &[
                Section::Border,
                Section::Behind,
                Section::Folds,
                Section::Age,
            ],
        }
    }
}

/// A control in the row of a section.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub kind: Kind,
    pub title: &'static str,
    /// What it is set to, if that can be said.
    pub value: Option<String>,
    /// Whether it does something now. One that waits for another control keeps its place in the row,
    /// but one that the film or the paper does not have is not there.
    pub ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Slider(Tool),
    /// Opens a tool of its own.
    Mode(Tool),
    /// Opens a list.
    List(Sheet),
    AutoGrain,
    BorderStyle,
}

impl Control {
    fn when(self, ready: bool) -> Self {
        Self { ready, ..self }
    }

    /// The slider that it is, if that can be moved.
    pub fn slider(&self) -> Option<Tool> {
        match self.kind {
            Kind::Slider(tool) if self.ready => Some(tool),
            _ => None,
        }
    }
}

fn slider(edit: &Edit, tool: Tool) -> Control {
    let own = edit.native().film.print.darkroom();
    let named = sheet_title(edit.paper, tool).filter(|_| own);
    let stock = tool == Tool::CoarseFraction && edit.stock_grain_mix;
    Control {
        kind: Kind::Slider(tool),
        title: named.unwrap_or(tool.spec().chip),
        value: Some(if stock {
            "Stock".into()
        } else {
            tool.display(edit.get(tool))
        }),
        ready: true,
    }
}

fn mode(tool: Tool) -> Control {
    Control {
        kind: Kind::Mode(tool),
        title: tool.spec().chip,
        value: None,
        ready: true,
    }
}

fn list(sheet: Sheet, title: &'static str, value: &str) -> Control {
    Control {
        kind: Kind::List(sheet),
        title,
        value: Some(value.into()),
        ready: true,
    }
}

impl Section {
    pub const COUNT: usize = Self::Age as usize + 1;

    pub fn panel(self) -> Panel {
        match self {
            Self::Looks => Panel::Looks,
            Self::Light | Self::Colour => Panel::Adjust,
            Self::Glass | Self::Edges => Panel::Lens,
            Self::Stock | Self::Grain | Self::Clouds => Panel::Film,
            Self::Paper | Self::Tones | Self::Texture => Panel::Print,
            Self::Border | Self::Behind | Self::Folds | Self::Age => Panel::Table,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Looks => "Looks",
            Self::Light => "Light",
            Self::Colour => "Colour",
            Self::Glass => "Glass",
            Self::Edges => "Edges",
            Self::Stock => "Stock",
            Self::Grain => "Grain",
            Self::Clouds => "Dye clouds",
            Self::Paper => "Material",
            Self::Tones => "Tones",
            Self::Texture => "Texture",
            Self::Border => "Border",
            Self::Behind => "Behind",
            Self::Folds => "Tears & folds",
            Self::Age => "Dust & age",
        }
    }

    /// Its controls for an edit, in their order.
    pub fn controls(self, edit: &Edit) -> Vec<Control> {
        use Tool::*;
        let sliders = |tools: &[Tool]| -> Vec<Control> {
            tools.iter().map(|&tool| slider(edit, tool)).collect()
        };
        let mono = edit.is_mono();
        let print = edit.native().film.print;
        // Without a sheet, there is nothing to choose but one.
        let needs_sheet = matches!(
            self,
            Self::Texture | Self::Border | Self::Behind | Self::Folds | Self::Age
        );
        if needs_sheet && !print.mounts() {
            return vec![list(Sheet::Paper, "Material", paper_name(edit.paper))];
        }
        let mounted = edit.mounted;
        let border = edit.get(Border) > 0.0;
        let folded = print.creases() && mounted.folds > 0;
        match self {
            Self::Looks => Vec::new(),
            Self::Light => {
                let mut row = sliders(&[
                    Exposure, Brightness, Highlights, Shadows, Contrast, Whites, Blacks,
                ]);
                row.push(mode(Curves));
                row.push(slider(edit, Sharpen));
                row
            }
            Self::Colour => {
                let mut row = vec![mode(WhiteBalance)];
                row.extend(sliders(&[Temperature, Tint, Vibrance, Saturation]));
                row
            }
            // The usual glow depends on the aperture, so that comes first.
            Self::Glass => sliders(&[LensAperture, LensGlow, LensHaze]),
            Self::Edges => sliders(&[LensVignette, LensSoftness, LensWarmth, LensSaturation]),
            Self::Stock => {
                let mut row = vec![
                    list(Sheet::Stock, "Film", stock_name(edit.stock)),
                    slider(edit, StockStrength).when(edit.stock > 0),
                    list(Sheet::Format, "Format", FORMATS[edit.format].0),
                ];
                if mono {
                    row.push(list(Sheet::Filter, "Filter", FILTERS[edit.filter].name));
                }
                row.extend(sliders(&[CameraExposure, Development]));
                row
            }
            Self::Grain => {
                let mut row = vec![Control {
                    kind: Kind::AutoGrain,
                    title: "",
                    value: None,
                    ready: true,
                }];
                row.extend(sliders(&[Grain, GrainSize, GrainStrength, GrainTone]));
                if !mono {
                    row.push(slider(edit, GrainColour));
                }
                row
            }
            Self::Clouds => {
                let mut row = sliders(&[GrainLoad, CoarseFraction]);
                if !mono {
                    row.extend(sliders(&[RedCloudSize, GreenCloudSize, BlueCloudSize]));
                }
                row
            }
            Self::Paper => vec![
                list(Sheet::Paper, "Material", paper_name(edit.paper)),
                slider(edit, PaperStrength).when(edit.paper > 0),
                slider(edit, PaperSize).when(print.darkroom()),
            ],
            Self::Tones => {
                let mut row = sliders(&[PaperContrast, PaperBrightness, PaperBlack, PaperTone]);
                if print.iron() {
                    row.extend(sliders(&[PaperPalladium, PaperHumidity]));
                }
                row
            }
            Self::Texture => {
                let own = making(edit.paper);
                let mut tools: Vec<Tool> = own
                    .iter()
                    .copied()
                    .filter(|tool| !matches!(tool, PaperPalladium | PaperHumidity))
                    .collect();
                // The sheets of cloth have a relief as a whole. The ripples and the tooth of baryta,
                // or the felt and the fibres of rag, have a height each. What an edit changed can
                // still be undone.
                let changed = edit.own(PaperTexture).is_some();
                if print.wrinkles() || changed {
                    tools.push(PaperTexture);
                }
                tools.push(PaperGloss);
                let mut row: Vec<Tool> = Vec::new();
                for tool in tools {
                    if !row.contains(&tool) {
                        row.push(tool);
                    }
                }
                sliders(&row)
            }
            Self::Border => {
                let mut row = vec![slider(edit, Border)];
                if let Some(style) = print.border_style() {
                    let shown = match (mounted.exposed, style) {
                        (false, _) => "Plain",
                        (true, BorderStyle::Carrier) => "Black",
                        (true, BorderStyle::Brushed) => "Brushed",
                    };
                    row.push(Control {
                        kind: Kind::BorderStyle,
                        title: "Border style",
                        value: Some(shown.into()),
                        ready: border,
                    });
                }
                row
            }
            Self::Behind => {
                let shows = border || folded;
                let mut row: Vec<Control> = [TableLight, TableWarmth, TableColour]
                    .map(|tool| slider(edit, tool).when(shows))
                    .into();
                let coloured = edit.get(TableColour) > 0.0;
                row.push(slider(edit, TableHue).when(shows && coloured));
                row
            }
            Self::Folds => {
                let torn = border && edit.get(Tears) > 0.0;
                let reaches = torn && edit.get(TearLength) > 0.0;
                // The marks and the bent corners come from the same hands.
                let handled = border && edit.get(WearMarks) > 0.0;
                let mut row = vec![
                    slider(edit, Tears).when(border),
                    slider(edit, TearLength).when(torn),
                    slider(edit, TearWidth).when(reaches),
                ];
                if print.stiff() {
                    row.push(slider(edit, TornEdge).when(reaches));
                }
                row.push(slider(edit, WearMarks).when(border));
                if print.stiff() {
                    row.push(slider(edit, BentCorners).when(handled));
                }
                if print.creases() {
                    row.push(list(Sheet::Folds, "Folds", FOLDS[mounted.folds as usize]));
                    row.push(slider(edit, FoldThickness).when(folded));
                    row.push(slider(edit, FoldWear).when(folded));
                }
                row
            }
            Self::Age => {
                let mut row = vec![slider(edit, Dust)];
                match print.agings() {
                    [] => {}
                    [_] => {
                        row.push(slider(edit, ClothAge));
                        row.push(slider(edit, Yellowing).when(edit.get(ClothAge) > 0.0));
                    }
                    agings => {
                        // One that is for other sheets does nothing to this one.
                        let aging = if agings.contains(&mounted.aging) {
                            mounted.aging
                        } else {
                            0
                        };
                        let name = AGING[aging as usize];
                        row.push(list(Sheet::Aging, "Aging", name));
                        row.push(slider(edit, Tool::Age).when(aging > 0));
                        // Glass keeps the air out.
                        row.push(slider(edit, Yellowing).when(name == "Old album"));
                    }
                }
                row
            }
        }
    }

    /// The slider to show: this one if it is here and does something, or else the first that does.
    pub fn slider(self, edit: &Edit, wanted: Tool) -> Option<Tool> {
        if self == Self::Looks {
            return Some(Tool::LookStrength);
        }
        let row = self.controls(edit);
        let mut sliders = row.iter().filter_map(Control::slider);
        let first = sliders.clone().next();
        sliders.find(|&tool| tool == wanted).or(first)
    }

    /// What to say when there is no slider to move.
    pub fn hint(self, edit: &Edit) -> &'static str {
        if edit.native().film.print.mounts() {
            match self {
                Self::Behind => "Add a border to see the table",
                _ => "Choose a fold, or add a border to tear it",
            }
        } else if edit.paper > 0 {
            "The material has no strength"
        } else {
            "Choose a material to make a print"
        }
    }

    /// The edit with everything in this section as in `base`.
    pub fn reset(self, edit: &Edit, base: &Edit) -> Edit {
        let mut reset = edit.clone();
        // Before the sliders, since what is usual for some depends on the film.
        match self {
            Self::Light => reset.curves = base.curves,
            Self::Colour => reset.balance = base.balance,
            Self::Stock => {
                reset.stock = base.stock;
                reset.format = base.format;
                reset.filter = base.filter;
            }
            Self::Clouds => reset.stock_grain_mix = base.stock_grain_mix,
            Self::Paper => reset.paper = base.paper,
            Self::Border => reset.mounted.exposed = base.mounted.exposed,
            Self::Folds => reset.mounted.folds = base.mounted.folds,
            Self::Age => reset.mounted.aging = base.mounted.aging,
            Self::Looks
            | Self::Glass
            | Self::Edges
            | Self::Grain
            | Self::Tones
            | Self::Texture
            | Self::Behind => {}
        }
        for control in self.controls(edit) {
            if let Kind::Slider(tool) = control.kind {
                reset.forget(tool);
            }
        }
        reset
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::looks::LOOKS;
    use grainlegit_renderer::PAPERS;

    fn all() -> impl Iterator<Item = Section> {
        Panel::ALL.into_iter().flat_map(Panel::sections).copied()
    }

    #[test]
    fn every_section_is_in_its_tab_once() {
        let places: Vec<usize> = all().map(|section| section as usize).collect();
        assert_eq!(places, (0..Section::COUNT).collect::<Vec<_>>());
        for panel in Panel::ALL {
            assert!(panel.sections().iter().all(|s| s.panel() == panel));
        }
    }

    /// The controls of all sections for an edit.
    fn offered(edit: &Edit) -> Vec<Kind> {
        let controls = all().flat_map(|section| section.controls(edit));
        controls.map(|control| control.kind).collect()
    }

    #[test]
    fn every_tool_has_one_place() {
        use Tool::*;
        let mut seen = Vec::new();
        for paper in 1..=PAPERS.len() {
            let mut edit = Edit::plain();
            edit.paper = paper;
            let kinds = offered(&edit);
            for (index, kind) in kinds.iter().enumerate() {
                assert!(!kinds[..index].contains(kind), "{paper}: {kind:?} twice");
            }
            seen.extend(kinds);
        }
        // Those of the looks and the crop, and those that only older edits have.
        let elsewhere = [
            LookStrength,
            Straighten,
            Horizontal,
            Vertical,
            Stock,
            Format,
            ScanBlur,
            Aperture,
            PaperSilver,
            LampLight,
        ];
        for &tool in Tool::ALL {
            let here = seen.contains(&Kind::Slider(tool)) || seen.contains(&Kind::Mode(tool));
            assert_eq!(here, !elsewhere.contains(&tool), "{tool:?}");
        }
    }

    #[test]
    fn choices_wake_controls_without_moving_them() {
        for paper in 1..=PAPERS.len() {
            let mut plain = Edit::plain();
            plain.paper = paper;
            let mut worn = plain.clone().with(Tool::Border, 10.0);
            worn.set(Tool::ClothAge, 0.5);
            worn.set(Tool::TableColour, 0.5);
            worn.mounted.folds = 1;
            worn.mounted.aging = 2;
            assert_eq!(offered(&plain), offered(&worn), "{paper}");
            for section in all() {
                let row = section.controls(&worn);
                // The strength of a film needs a film.
                let asleep = row.iter().filter(|control| !control.ready).count();
                assert_eq!(asleep, usize::from(section == Section::Stock), "{paper}");
            }
        }
    }

    #[test]
    fn a_section_goes_back_to_its_look_alone() {
        for look in 0..LOOKS.len() {
            let edit = Edit::plain().with_look(look).with(Tool::LookStrength, 0.6);
            let base = edit.untouched();
            for section in all() {
                assert_eq!(section.reset(&edit, &base), edit, "{look} {section:?}");
            }
            let mut changed = edit
                .clone()
                .with(Tool::Exposure, 1.0)
                .with(Tool::PaperContrast, 0.45);
            changed.curves[0][2] = 0.7;
            let base = changed.untouched();
            let light = Section::Light.reset(&changed, &base);
            assert_eq!(light, edit.clone().with(Tool::PaperContrast, 0.45));
            assert_eq!(Section::Tones.reset(&light, &base), edit);
            assert_eq!(Section::Grain.reset(&changed, &base), changed);
        }
    }
}
