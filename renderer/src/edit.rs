use bytemuck::{Pod, Zeroable};
use grainlegit::Settings;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Edit {
    pub film: Settings,
    pub adjust: Adjust,
    pub lens: Lens,
}

impl Edit {
    pub fn padding(&self, size: [u32; 2]) -> Result<u32, String> {
        let edge = size[0].max(size[1]);
        let film = crate::emulsion::padding(edge, &self.film)?;
        let lens = if self.lens_effects().softness > 0.0 {
            softness_radius(size).ceil() as u32
        } else {
            0
        };
        Ok(film + lens + u32::from(self.adjust.tones[3] > 0.0))
    }

    /// Whether the lens needs [crate::lens::LensLight] of the whole frame.
    pub fn needs_light(&self) -> bool {
        let effects = self.lens_effects();
        effects.needs_light() || (self.film.film_model >= 2 && effects.haze > 0.0)
    }

    pub fn lens_effects(&self) -> LensEffects {
        let effects = self.lens.effects();
        if self.film.film_model < 2 {
            return effects;
        }
        LensEffects {
            haze: VEIL * effects.haze,
            centre_softness: CENTRE_SOFTNESS * effects.softness * self.lens.residual(),
            ..effects
        }
    }
}

// The order is shared with Kotlin's NativeEdit. Film parameters use f32 on the wire
// because Android sliders provide Float values; the renderer still computes with f64.
#[cfg(any(target_os = "android", test))]
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct AndroidFilm {
    grain: f32,
    grain_size: f32,
    grain_load: f32,
    coarse_fraction: f32,
    layer_size: [f32; 3],
    negative_width: f32,
    exposure: f32,
    development: f32,
    enlargement: f32,
    enlarger_blur: f32,
    print_exposure: f32,
    print_lights: [f32; 3],
    print_grain: f32,
    scan_blur: f32,
    scan_aperture: f32,
    grain_colour: f32,
    grain_strength: f32,
    grain_tone: f32,
    stock_strength: f32,
    print_medium: f32,
    negative_stock: f32,
    film_model: f32,
}

#[cfg(any(target_os = "android", test))]
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct AndroidEdit {
    film: AndroidFilm,
    adjust: Adjust,
    lens: Lens,
}

#[cfg(any(target_os = "android", test))]
impl AndroidEdit {
    pub const FLOATS: usize = std::mem::size_of::<Self>() / std::mem::size_of::<f32>();

    pub fn decode(values: &[f32; Self::FLOATS]) -> Result<Edit, String> {
        if !values.iter().all(|value| value.is_finite()) {
            return Err("Non-finite edit settings".into());
        }
        let Self { film, adjust, lens } =
            bytemuck::pod_read_unaligned(bytemuck::cast_slice(values));
        if !matches!(film.print_medium, 0.0 | 1.0 | 2.0)
            || !(0.0..=grainlegit::negative_stocks().len() as f32).contains(&film.negative_stock)
            || film.negative_stock.fract() != 0.0
            || film.film_model.fract() != 0.0
            || film.negative_width <= 0.0
            || film.enlargement <= 0.0
            || film.grain < 0.0
            || film.print_grain < 0.0
        {
            return Err("Invalid film settings".into());
        }
        let film = Settings {
            grain: film.grain.into(),
            grain_size: film.grain_size.into(),
            grain_load: film.grain_load.into(),
            coarse_fraction: film.coarse_fraction.into(),
            layer_size: film.layer_size.map(f64::from),
            negative_width: film.negative_width.into(),
            exposure: film.exposure.into(),
            development: film.development.into(),
            enlargement: film.enlargement.into(),
            enlarger_blur: film.enlarger_blur.into(),
            print_exposure: film.print_exposure.into(),
            print_lights: film.print_lights.map(f64::from),
            print_grain: film.print_grain.into(),
            scan_blur: film.scan_blur.into(),
            scan_aperture: film.scan_aperture.into(),
            grain_colour: film.grain_colour.into(),
            grain_strength: film.grain_strength.into(),
            grain_tone: film.grain_tone.into(),
            stock_strength: film.stock_strength.into(),
            print_medium: film.print_medium as u32,
            negative_stock: film.negative_stock as u32,
            film_model: film.film_model as u32,
        };
        film.validate()?;
        Ok(Edit { film, adjust, lens })
    }
}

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

#[cfg(test)]
mod android_settings_tests {
    use super::{AndroidEdit, Edit};

    #[test]
    fn android_settings_preserve_defaults_and_field_order() {
        let mut values = [
            // Film, adjustment vectors, white balance, curves (by point), lens.
            1.0, 1.0, 1.0, -1.0, 1.0, 1.0, 1.0, 36.0, 0.0, 0.0, 6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            0.0, 1.0, 1.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.25, 0.25, 0.25, 0.25,
            0.5, 0.5, 0.5, 0.5, 0.75, 0.75, 0.75, 0.75, 1.0, 1.0, 1.0, 1.0, 5.6, 0.0, 0.0, 0.0,
            0.0, 0.0, 0.0, 0.0,
        ];
        assert_eq!(AndroidEdit::decode(&values).unwrap(), Edit::default());
        values[23] = 1.0;
        values[24] = 2.0;
        values[14] = 0.5;
        values[29] = 0.75;
        values[47] = 0.625;
        values[64] = 0.125;
        let edit = AndroidEdit::decode(&values).unwrap();
        assert_eq!(edit.film.print_medium, 1);
        assert_eq!(edit.film.negative_stock, 2);
        assert_eq!(edit.film.print_lights, [0.0, 0.5, 0.0]);
        assert_eq!(edit.adjust.light[3], 0.75);
        assert_eq!(edit.adjust.curves[1][1], 0.625);
        assert_eq!(edit.lens.glow, 0.125);
        values[24] = 0.5;
        assert!(AndroidEdit::decode(&values).is_err());
    }
}
