//! How leather is made, as numbers for `hide.wgsl`. Since film model 6.
//!
//! What was the outside of a skin becomes the grain of the leather. The hair leaves its pores there.
//! The skin shrinks as it is tanned and dried, which draws fine creases between small plates, and
//! where it was bent it folds into longer wrinkles, more in one direction than in the other. Veins
//! show through faintly, and healed scratches have no pores. Pressed and polished, the grain stays a
//! little glossy, and the picture lies on it.
//!
//! The number and the size of the pores are those of calf (JALCA 111, 2016): 2260 on a square
//! centimetre, 50 µm wide. The other sizes were chosen by eye next to scans of leather.

use crate::mill::{Recipe, Sheet, shading};
use crate::settings::Making;
use bytemuck::{Pod, Zeroable};
use std::f64::consts::PI;

/// Creases between plates, in millimetres and micrometres.
#[derive(Clone, Copy)]
pub struct Net {
    pub size: [f64; 2],
    pub angle: f64,
    pub width: f64,
    pub depth: f64,
    /// How many of the borders between plates have no crease.
    pub gaps: f64,
}

#[derive(Clone, Copy)]
pub struct Hide {
    /// The grain, the wrinkles and the veins.
    pub nets: [Net; 3],
    /// Millimetres between pores, their deviation, and their depth in micrometres.
    pub pores: f64,
    pub pore: f64,
    pub pore_depth: f64,
    /// Light and dye that are lost in a hollow, for each millimetre of its depth.
    pub dark: f64,
    pub coat: f64,
    /// Patches that take the dye unevenly.
    pub patches: f64,
    /// Deviation of the density of clouds in the tan, and of how loose the grain is.
    pub tan: f64,
    pub loose: f64,
    /// How many places for a scratch have one. They are 5.5 cm apart.
    pub scars: f64,
    /// Their depth in millimetres.
    pub scar_depth: f64,
    /// How much more some parts were stretched, as a share, and the slope of shallow waves.
    pub strain: f64,
    pub pucker: f64,
}

// The order is shared with hide.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Creases {
    size: [f32; 2],
    angle: f32,
    width: f32,
    seen: f32,
    depth: f32,
    gaps: f32,
    shade: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Params {
    nets: [Creases; 3],
    pitch: f32,
    pores: f32,
    pore: f32,
    pore_seen: f32,
    pore_depth: f32,
    pore_shade: f32,
    dark: f32,
    coat: f32,
    patches: f32,
    scars: f32,
    scar_depth: f32,
    coat_mean: f32,
    strain: f32,
    pucker: f32,
    pub origin: [u32; 2],
    pub seed: [u32; 2],
    tan: f32,
    loose: f32,
}

/// Mean over random numbers from 0 to 1.
fn mean(of: impl Fn(f64) -> f64) -> f64 {
    (0..64)
        .map(|i| of((f64::from(i) + 0.5) / 64.0))
        .sum::<f64>()
        / 64.0
}

impl Hide {
    /// This leather, made as someone asked.
    pub fn made(mut self, making: &Making) -> Self {
        let size = making.pebble.clamp(0.25, 4.0);
        for net in &mut self.nets[..2] {
            net.size = net.size.map(|side| side * size);
            net.width *= size;
            net.depth *= size;
        }
        self.nets[0].depth *= making.creases.max(0.0);
        self.nets[1].depth *= making.wrinkles.max(0.0);
        self.pores *= size;
        self.pore *= size;
        self.pore_depth *= size * making.pores.max(0.0);
        self.scars *= making.scars.max(0.0);
        // More of them also come from deeper wounds.
        self.scar_depth *= making.scars.clamp(1.0, 5.0).sqrt();
        let patina = making.patina.max(0.0);
        self.patches *= patina;
        self.tan *= patina;
        self
    }

    /// The leather with `pitch` millimetres to a pixel, whose fibres spread light by `scatter`.
    pub fn sheet(&self, pitch: f64, scatter: f64) -> Sheet {
        let pixel = 0.2887 * pitch;
        let [mut slope, mut shown] = [0.0; 2];
        let nets = self.nets.map(|net| {
            let size = (net.size[0] * net.size[1]).sqrt();
            let width = net.width / size;
            let seen = width.hypot(pixel / size);
            let fade = 1.0 - ((seen - 0.3) / 0.15).clamp(0.0, 1.0);
            let depth = net.depth / 1000.0;
            // Cells around random points have borders of twice their number, times their side.
            let deep = mean(|at| {
                let t = ((at - net.gaps + 0.25) / 0.5).clamp(0.0, 1.0);
                (t * t * (3.0 - 2.0 * t)).powi(2)
            }) * (1.0 + 1.0 / 12.0);
            let steep = |seen: f64, depth: f64| {
                let axes = net.size.map(|side| side.powi(-2)).iter().sum::<f64>() / 2.0;
                deep * (depth * width / seen).powi(2) * PI.sqrt() / 2.0 / seen * axes
            };
            slope += steep(width, depth);
            shown += steep(seen, depth * fade);
            Creases {
                size: net.size.map(|side| side as f32),
                angle: net.angle as f32,
                width: width as f32,
                seen: seen as f32,
                depth: (depth * fade) as f32,
                gaps: net.gaps as f32,
                shade: shading(false, scatter, net.width) as f32,
            }
        });

        let depth = self.pore_depth / 1000.0;
        let steep = |pixel: f64| {
            let each = mean(|at| {
                let size = 0.6 + 1.6 * at.powi(3);
                let own = (self.pore * size).powi(2);
                (depth * size * own / (own + pixel * pixel)).powi(2)
            });
            each * PI / 2.0 / (self.pores * self.pores)
        };
        // Pores reach no further than the next cell.
        let pore_fade = 1.0 - ((pixel / self.pores - 0.3) / 0.15).clamp(0.0, 1.0);
        slope += steep(0.0);
        shown += steep(pixel) * pore_fade * pore_fade;
        for square in [&mut slope, &mut shown] {
            *square += self.pucker * self.pucker;
        }
        // A field of patches has 1.36 times the mean square of the first one.
        let coats = 1.36 * self.patches * self.patches;
        Sheet {
            recipe: Recipe::Hide(Params {
                nets,
                pitch: pitch as f32,
                pores: self.pores as f32,
                pore: self.pore as f32,
                pore_seen: self.pore.hypot(pixel) as f32,
                pore_depth: (depth * pore_fade) as f32,
                pore_shade: shading(false, scatter, self.pore) as f32,
                dark: self.dark as f32,
                coat: self.coat as f32,
                patches: self.patches as f32,
                scars: self.scars as f32,
                scar_depth: self.scar_depth as f32,
                coat_mean: (0.5 * coats) as f32,
                strain: self.strain as f32,
                pucker: self.pucker as f32,
                origin: [0; 2],
                seed: [0; 2],
                tan: self.tan as f32,
                loose: self.loose as f32,
            }),
            slope,
            shown,
            uneven: 0.0,
        }
    }
}
