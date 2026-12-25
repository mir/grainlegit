//! Everything that an edit does to the light of a photo.

use crate::settings::Settings;
use bytemuck::{Pod, Zeroable};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Edit {
    pub film: Settings,
    pub adjust: Adjust,
    pub lens: Lens,
}

impl Edit {
    /// Only what changes the sheet of the print, at the size of an ordinary print.
    pub(crate) fn swatch(&self) -> Self {
        let film = &self.film;
        Self {
            film: Settings {
                film_model: film.film_model,
                grain: 1e-4,
                paper: film.paper,
                paper_tone: film.paper_tone,
                paper_texture: SWATCH_RELIEF * film.paper_texture,
                paper_gloss: film.paper_gloss,
                paper_grain: film.paper_grain,
                paper_palladium: film.paper_palladium,
                paper_press: film.paper_press,
                paper_coating: film.paper_coating,
                making: film.making,
                ..Settings::default()
            },
            ..Self::default()
        }
    }

    pub fn padding(&self, size: [u32; 2]) -> Result<u32, String> {
        let edge = size[0].max(size[1]);
        let film = crate::emulsion::padding(edge, &self.film)?;
        let lens = if self.lens_effects().softness > 0.0 {
            softness_radius(size).ceil() as u32
        } else {
            0
        };
        let print = crate::darkroom::padding(edge, &self.film);
        Ok(film + print + lens + u32::from(self.adjust.tones[3] > 0.0))
    }

    /// Whether the lens needs [crate::lens::LensLight] of the whole frame.
    pub fn needs_light(&self) -> bool {
        let effects = self.lens_effects();
        effects.needs_light() || (!self.film.legacy() && effects.haze > 0.0)
    }

    pub fn lens_effects(&self) -> LensEffects {
        let effects = self.lens.effects();
        if self.film.legacy() {
            return effects;
        }
        LensEffects {
            haze: VEIL * effects.haze,
            centre_softness: CENTRE_SOFTNESS * effects.softness * self.lens.residual(),
            ..effects
        }
    }
}

/// How much stronger the relief of a sheet is in its swatch, which is too small to show it as it is.
const SWATCH_RELIEF: f64 = 2.0;
/// Share of the light that scatters, per unit of the Haze control.
const VEIL: f32 = 0.6;
/// Blur in the middle of the frame wide open, relative to the corners. It clears faster than the
/// corners as the lens stops down.
const CENTRE_SOFTNESS: f32 = 0.12;

/// Corner blur radius at full Softness, in pixels of the frame.
pub fn softness_radius([width, height]: [u32; 2]) -> f32 {
    0.012 * (width as f32).hypot(height as f32)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Pod, Zeroable)]
#[serde(default)]
pub struct Lens {
    pub aperture: f32,
    pub vignette: f32,
    pub glow: f32,
    pub haze: f32,
    pub softness: f32,
    pub warmth: f32,
    pub saturation: f32,
    pub ghosts: f32,
}

impl Default for Lens {
    fn default() -> Self {
        Self {
            aperture: 5.6,
            vignette: 0.0,
            glow: 0.0,
            haze: 0.0,
            softness: 0.0,
            warmth: 0.0,
            saturation: 0.0,
            ghosts: 0.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Pod, Zeroable)]
pub struct LensEffects {
    pub vignette: f32,
    pub glow: f32,
    pub haze: f32,
    pub softness: f32,
    pub warmth: f32,
    pub saturation: f32,
    pub ghosts: f32,
    pub centre_softness: f32,
}

impl LensEffects {
    pub fn needs_light(self) -> bool {
        self.glow > 0.0 || self.ghosts > 0.0
    }
}

impl Lens {
    /// Half stops from f/1.4 to f/5.6.
    fn stops(self) -> f32 {
        (2.0 * (self.aperture.clamp(1.4, 5.6) / 1.4).log2()).clamp(0.0, 4.0)
    }

    /// What is left of the lens's faults at this aperture.
    fn residual(self) -> f32 {
        1.0 - self.stops() / 4.0
    }

    pub fn effects(self) -> LensEffects {
        let wide_open = (1.0 - self.stops() / 2.0).max(0.0);
        let residual = self.residual();
        LensEffects {
            vignette: self.vignette.clamp(-4.0, 0.0) * residual,
            glow: self.glow.clamp(0.0, 1.0),
            haze: self.haze.clamp(0.0, 0.12) * residual.powi(2),
            softness: self.softness.clamp(0.0, 1.0) * residual,
            warmth: self.warmth.clamp(-1.0, 1.0) * residual,
            saturation: self.saturation.clamp(-1.0, 1.0) * residual,
            ghosts: self.ghosts.clamp(0.0, 1.0) * wide_open,
            centre_softness: 0.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Pod, Zeroable)]
#[serde(default)]
pub struct Adjust {
    pub light: [f32; 4],       // exposure, brightness, highlights, shadows
    pub tones: [f32; 4],       // contrast, whites, blacks, sharpening
    pub colour: [f32; 4],      // temperature, tint, saturation, vibrance
    pub balance: [f32; 4],     // RGB white-balance gains and padding
    pub curves: [[f32; 4]; 5], // master and RGB at five fixed abscissae
}

impl Default for Adjust {
    fn default() -> Self {
        Self {
            light: [0.0; 4],
            tones: [0.0; 4],
            colour: [0.0; 4],
            balance: [1.0; 4],
            curves: std::array::from_fn(|i| [i as f32 * 0.25; 4]),
        }
    }
}
