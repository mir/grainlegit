//! Which sliders each panel has for an edit.

use crate::edit::{Edit, Tool, making, sheet_title};
use crate::state::Panel;

const ADJUST: [Tool; 14] = [
    Tool::Exposure,
    Tool::Brightness,
    Tool::Highlights,
    Tool::Shadows,
    Tool::Contrast,
    Tool::Whites,
    Tool::Blacks,
    Tool::Curves,
    Tool::Vibrance,
    Tool::WhiteBalance,
    Tool::Temperature,
    Tool::Tint,
    Tool::Saturation,
    Tool::Sharpen,
];
const FILM: [Tool; 12] = [
    Tool::CameraExposure,
    Tool::Grain,
    Tool::GrainSize,
    Tool::GrainStrength,
    Tool::GrainTone,
    Tool::GrainColour,
    Tool::GrainLoad,
    Tool::CoarseFraction,
    Tool::RedCloudSize,
    Tool::GreenCloudSize,
    Tool::BlueCloudSize,
    Tool::Development,
];
const PRINT: [Tool; 13] = [
    Tool::PaperPalladium,
    Tool::PaperHumidity,
    Tool::PaperPress,
    Tool::PaperCoating,
    Tool::PaperSilver,
    Tool::PaperContrast,
    Tool::PaperBrightness,
    Tool::PaperBlack,
    Tool::PaperTone,
    Tool::PaperTexture,
    Tool::PaperGloss,
    Tool::PaperGrain,
    Tool::PaperSize,
];
/// The controls of [PRINT] that need a paper.
const SHEET: &[Tool] = PRINT.split_at(9).1;
const LENS: [Tool; 8] = [
    Tool::LensAperture,
    Tool::LensVignette,
    Tool::LensGlow,
    Tool::LensHaze,
    Tool::LensSoftness,
    Tool::LensWarmth,
    Tool::LensSaturation,
    Tool::LensGhosts,
];

/// The sliders of a panel and their titles. Those of the border and the folds are not among them.
pub fn controls(edit: &Edit, panel: Panel) -> Vec<(Tool, &'static str)> {
    let tools: &[Tool] = match panel {
        Panel::Looks => &[],
        Panel::Lens => &LENS,
        Panel::Film => &FILM,
        Panel::Print => &PRINT,
        Panel::Adjust => &ADJUST,
    };
    let coloured = [
        Tool::GrainColour,
        Tool::RedCloudSize,
        Tool::GreenCloudSize,
        Tool::BlueCloudSize,
    ];
    let mono = edit.is_mono();
    let film = edit.native().film;
    let simulated = film.darkroom();
    // Those of the sheet itself come first. Older film models don't have them.
    let own = match panel {
        Panel::Print if simulated && film.milled() => making(edit.paper),
        _ => &[],
    };
    // Cloth has no emulsion, and the ripples and the tooth of baryta, or the felt
    // and the fibres of rag, have a height each. What an edit changed can still be undone.
    let has = |own_tool: Tool| own.is_empty() || own.contains(&own_tool);
    let changed = |tool: Tool| edit.get(tool) != tool.spec().initial;
    let cloth = own.iter().any(|tool| !PRINT.contains(tool)) && !has(Tool::PaperGrain);
    own.iter()
        .chain(tools.iter().filter(|tool| !own.contains(tool)))
        .filter(|tool| !(mono && coloured.contains(tool)))
        .filter(|tool| simulated || !SHEET.contains(tool))
        .filter(|tool| match tool {
            Tool::ClothWrinkles => film.wrinkles(),
            Tool::PaperPalladium | Tool::PaperHumidity => film.iron(),
            Tool::PaperSilver => film.keeps_silver(),
            Tool::PaperPress | Tool::PaperCoating => film.on_rag(),
            Tool::PaperGrain => has(Tool::PaperGrain),
            Tool::PaperTexture => cloth || has(Tool::PaperTexture) || changed(Tool::PaperTexture),
            _ => true,
        })
        .map(|&tool| {
            let named = sheet_title(edit.paper, tool).filter(|_| !own.is_empty());
            (tool, named.unwrap_or_else(|| chip_title(tool)))
        })
        .collect()
}

pub fn chip_title(tool: Tool) -> &'static str {
    match tool {
        Tool::CameraExposure => "Exposure",
        Tool::Grain => "Amount",
        Tool::GrainSize => "Size",
        Tool::GrainTone => "Tone",
        Tool::RedCloudSize => "Red size",
        Tool::GreenCloudSize => "Green size",
        Tool::BlueCloudSize => "Blue size",
        Tool::PaperContrast => "Contrast",
        Tool::PaperBrightness => "Brightness",
        Tool::PaperBlack => "Blacks",
        Tool::PaperTone => "Tone",
        Tool::PaperTexture => "Texture",
        Tool::PaperGloss => "Surface",
        Tool::PaperGrain => "Grain",
        tool => tool.spec().title,
    }
}
