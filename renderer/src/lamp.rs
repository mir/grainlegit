//! The warm lamp beside a print, and what lies on the print and wore it: dust, hairlines and bent
//! corners. `lamp.wgsl` turns them into light for each pixel, which any picture can then use.
//!
//! All of it is random, and stays the same for a photo. The amounts were chosen by eye.

use crate::darkroom;
use crate::mount::Dice;
use bytemuck::{Pod, Zeroable};

/// Colours of the lamp and of the rest of the room.
const KEY: [f32; 3] = [1.054, 0.982, 0.891];
const ROOM: [f32; 3] = [0.978, 0.997, 1.038];
/// Longest side of the print that the place of the lamp is for, in millimetres.
const USUAL_SIZE: f64 = 250.0;

/// How a paper or a cloth takes the light and is worn. Shares are of what is usual for paper.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// How much light from the side brings out its shape.
    relief: f32,
    /// How much its surface mirrors of the window. How sharply, depends on its roughness.
    mirror: f32,
    /// Light that fibres catch as they stand out of it. It also shines a little into the blacks.
    fuzz: f32,
    /// How many hairlines it has, and how much they glint. Only a coating has any.
    hairlines: f64,
    glint: f32,
    /// How much corners bend, and how much the coating then cracks. Cloth is limp and does neither.
    bend: f64,
    crack: f32,
    /// How far it is from flat.
    waves: f32,
    /// How much its sides rub off.
    rubs: f32,
    /// How far it stands off what it lies on.
    lift: f64,
    /// How many specks and hairs stay on it, and how deep they sink in.
    dust: f64,
    lint: f64,
    sinks: f32,
}

/// Plastic between two layers of gelatin: a clear mirror for the window, which shows every wave and
/// hairline, and draws dust.
pub const GLOSS: Material = Material {
    relief: 2.3,
    mirror: 1.0,
    fuzz: 0.0,
    hairlines: 0.75,
    glint: 0.85,
    bend: 1.0,
    crack: 0.3,
    waves: 0.9,
    rubs: 0.9,
    lift: 1.3,
    dust: 0.62,
    lint: 0.8,
    sinks: 0.0,
};

/// The same with a pebbled surface, which breaks up both the window and the hairlines.
pub const CINEMA: Material = Material {
    relief: 2.6,
    hairlines: 0.65,
    glint: 0.6,
    dust: 0.55,
    ..GLOSS
};

/// Too rough for a mirror. What slides over it leaves dull, polished lines.
pub const MATTE: Material = Material {
    mirror: 0.35,
    hairlines: 0.45,
    glint: 0.28,
    crack: 0.2,
    ..CINEMA
};

/// Real paper under baryta and gelatin. It never dries flat, and its brittle coating cracks.
pub const FIBRE: Material = Material {
    relief: 2.7,
    hairlines: 0.6,
    glint: 0.65,
    crack: 0.9,
    waves: 1.6,
    rubs: 1.0,
    lift: 1.6,
    ..CINEMA
};

/// Thick, soft rag without a coating: nothing to scratch or crack, and it lies heavily.
pub const PLATINUM: Material = Material {
    relief: 3.0,
    mirror: 0.1,
    fuzz: 0.004,
    hairlines: 0.0,
    glint: 0.0,
    bend: 0.6,
    crack: 0.0,
    waves: 1.1,
    rubs: 0.6,
    lift: 1.0,
    dust: 0.5,
    lint: 0.8,
    sinks: 0.15,
};

/// Lies flat. Dust falls between its threads, and hairs catch on them.
pub const COTTON: Material = Material {
    relief: 2.5,
    mirror: 0.0,
    fuzz: 0.008,
    bend: 0.0,
    waves: 0.0,
    rubs: 0.0,
    lift: 0.45,
    dust: 0.36,
    lint: 0.85,
    sinks: 0.3,
    ..PLATINUM
};

/// Flax is smoother than cotton, and has a faint lustre.
pub const LINEN: Material = Material {
    relief: 2.8,
    mirror: 0.12,
    fuzz: 0.003,
    lint: 0.8,
    sinks: 0.25,
    ..COTTON
};

/// Thick and soft. Its nap glows in light from the side, and holds on to every hair.
pub const WOOL: Material = Material {
    relief: 2.0,
    mirror: 0.0,
    fuzz: 0.02,
    lift: 0.7,
    dust: 0.3,
    lint: 0.95,
    sinks: 0.45,
    ..COTTON
};

// The order is shared with lamp.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Params {
    core: [f32; 4],
    key: [f32; 4],
    room: [f32; 4],
    /// Roughness, sheen and mirrored room of the print, and the mirror of the material.
    optics: [f32; 4],
    /// Relief, fuzz, glint and how deep dust sinks in.
    touch: [f32; 4],
    /// Cracks, waves and rubbed sides, and whether the sheet is stiff.
    wear: [f32; 4],
    /// For each corner: how far from it the bend is, its direction, its strength, and how high the
    /// sheet stands there.
    corners: [[f32; 4]; 4],
    to_lamp: [f32; 2],
    /// Its place from the corner of the picture, and its height.
    lamp: [f32; 2],
    high: f32,
    /// The square of its distance from the side of the image beside it.
    closest: f32,
    lift: f32,
    dust: f32,
    lint: f32,
    hairlines: f32,
    scale: f32,
    /// How the cells of the dust and the hairlines lie, and their place in the noise.
    turn: f32,
    salt: u32,
    /// How much of this light there is.
    pub share: f32,
    /// How far the image goes on beside the sheet, in millimetres.
    margin: f32,
    unused: f32,
}

/// How much there is of what happened to a print, 1 for the usual, and of the light on it.
#[derive(Clone, Copy)]
pub struct Amounts {
    /// Dust, hairs and hairlines.
    pub dust: f64,
    /// Bent corners and rubbed sides.
    pub handling: f64,
    /// How far the corners are bent, on top of that.
    pub corners: f64,
    pub light: f64,
}

/// More handling than this bends no corner further.
const BENT: f64 = 1.5;

impl Params {
    /// `size` is that of the picture, and `wide` its border.
    pub fn new(
        dice: &mut Dice,
        size: [f64; 2],
        wide: f64,
        material: &Material,
        amounts: Amounts,
        core: [f32; 4],
        margin: f64,
    ) -> Self {
        // More than 1 fills the places of a grid more than once.
        let often = |usual: f64| (usual.min(1.0) * amounts.dust) as f32;
        let scale = size[0].max(size[1]) / USUAL_SIZE;
        // Beside the print on the left, a little above its middle.
        let (sin, cos) = (212.0 + dice.between(-9.0, 9.0)).to_radians().sin_cos();
        let far = 225.0 * scale;
        let high = 229.0 * scale;
        let stiff = material.bend > 0.0;
        // Without a border, the sheet ends beyond what is seen.
        let shown = (wide / 3.0).min(1.0);
        let handling = amounts.handling.clamp(0.0, BENT);
        let always = (dice.unit() * 4.0) as usize;
        let corners = std::array::from_fn(|corner| {
            let bent = dice.unit() < 0.45 || corner == always;
            let strength = amounts.corners * handling * material.bend * dice.between(0.55, 1.0);
            [
                dice.between(4.5, 12.0),
                dice.between(0.55, 1.05),
                if bent { shown * strength } else { 0.0 },
                dice.between(0.6, 1.4),
            ]
            .map(|value| value as f32)
        });
        let [red, green, blue] = KEY;
        let [sky_red, sky_green, sky_blue] = ROOM;
        Self {
            core,
            key: [red, green, blue, 0.0],
            room: [sky_red, sky_green, sky_blue, 0.0],
            optics: [1.0, 0.0, 0.0, material.mirror],
            touch: [
                material.relief,
                material.fuzz,
                material.glint,
                material.sinks,
            ],
            wear: [
                material.crack,
                material.waves,
                (material.rubs * (handling * shown) as f32).min(1.0),
                f32::from(stiff),
            ],
            corners,
            to_lamp: [cos as f32, sin as f32],
            lamp: [
                (size[0] / 2.0 + far * cos) as f32,
                (size[1] / 2.0 + far * sin) as f32,
            ],
            high: high as f32,
            closest: ((85.0 * scale).powi(2) + high * high) as f32,
            lift: (material.lift * dice.between(0.8, 1.2)) as f32,
            dust: often(material.dust * dice.between(0.7, 1.3)),
            lint: often(material.lint * dice.between(0.7, 1.2)),
            hairlines: often(material.hairlines * dice.between(0.7, 1.3)),
            scale: scale as f32,
            turn: dice.between(0.0, std::f64::consts::TAU) as f32,
            salt: dice.bits() as u32,
            share: amounts.light.clamp(0.0, 1.0) as f32,
            margin: margin as f32,
            unused: 0.0,
        }
    }

    /// The same for the surface of a print.
    pub fn on(mut self, print: &darkroom::Params) -> Self {
        self.optics[..3].copy_from_slice(&[print.roughness, print.sheen, print.room]);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rolled(seed: u64, wide: f64, material: &Material) -> Params {
        dusted(seed, wide, material, 1.0)
    }

    fn dusted(seed: u64, wide: f64, material: &Material, amount: f64) -> Params {
        let mut dice = Dice::new(seed, 0, 20);
        Params::new(
            &mut dice,
            [250.0, 167.0],
            wide,
            material,
            Amounts {
                dust: amount,
                handling: 1.0,
                corners: 1.0,
                light: 1.0,
            },
            [0.0; 4],
            7.0,
        )
    }

    fn bent(params: &Params) -> usize {
        params
            .corners
            .iter()
            .filter(|corner| corner[2] > 0.0)
            .count()
    }

    #[test]
    fn every_print_is_worn_in_its_own_way() {
        let mut counts = [0; 5];
        for seed in 0..500 {
            let print = rolled(seed, 10.0, &CINEMA);
            assert_eq!(print, rolled(seed, 10.0, &CINEMA));
            assert_ne!(print, rolled(seed + 1, 10.0, &CINEMA));
            assert!(print.dust > 0.3 && print.lint > 0.5 && print.hairlines > 0.4);
            // The lamp is always on the left, and above the middle.
            assert!(print.to_lamp[0] < -0.7 && print.to_lamp[1] < -0.3);
            counts[bent(&print)] += 1;
        }
        assert_eq!(counts[0], 0);
        assert!(counts[1..].iter().all(|&count| count > 20), "{counts:?}");
    }

    #[test]
    fn a_material_only_wears_as_it_can() {
        for seed in 0..50 {
            let rag = rolled(seed, 10.0, &PLATINUM);
            assert!(rag.hairlines == 0.0 && bent(&rag) > 0);
            for cloth in [COTTON, LINEN, WOOL] {
                let cloth = rolled(seed, 10.0, &cloth);
                assert!(cloth.hairlines == 0.0 && bent(&cloth) == 0);
                assert_eq!(cloth.wear, [0.0; 4]);
                assert!(cloth.dust > 0.0 && cloth.lint > 0.0);
            }
            assert_eq!(bent(&rolled(seed, 0.0, &GLOSS)), 0, "no corner is seen");
        }
    }
    #[test]
    fn the_amount_of_dust_changes_nothing_else() {
        let usual = rolled(3, 10.0, &GLOSS);
        let none = dusted(3, 10.0, &GLOSS, 0.0);
        let more = dusted(3, 10.0, &GLOSS, 3.0);
        assert_eq!([none.dust, none.lint, none.hairlines], [0.0; 3]);
        assert!(more.dust > 2.9 * usual.dust && more.hairlines > 2.9 * usual.hairlines);
        for other in [none, more] {
            let same = Params {
                dust: usual.dust,
                lint: usual.lint,
                hairlines: usual.hairlines,
                ..other
            };
            assert_eq!(same, usual);
        }
    }
}
