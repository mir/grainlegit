//! What lies under, on and over a print: its shadow, the light on the sheet, and dust.
//!
//! Every layer is a function of a shader that changes how the light of the picture is scaled, and what
//! is added to it. All of them run in one pass, `shine` in `lamp.wgsl`, whose two plates
//! [Printer](crate::printer::Printer) keeps until a number of a layer changes. So the picture and its
//! sliders don't pay for them. A print gets a shader of only the layers that it has.
//!
//! To add a layer:
//!
//! 1. Write `shaders/NAME.wgsl` with `fn add_NAME(at: Spot, below: Stack) -> Stack`. `lamp.wgsl` has
//!    both structs, the light, and `cell` and `thin` for things that lie around.
//! 2. If it has numbers, add `struct Name`, and a Rust struct with the same order. The shader then
//!    finds them in `NAME`.
//! 3. Put it at its place in [LAYERS]. What the user can change belongs in [Mount].
//!
//! Where no layer covers a pixel, the image is clear, so a layer beside the sheet has to raise `cover`.
//!
//! A layer can't move or blur the picture. What bends or stretches the print is a part of
//! [shifts](crate::shifts), and `at.p` of a layer follows it.

use crate::mount::Mount;
use crate::parts::{self, Chosen, Made, Numbers, Part, Scene, part};

pub struct Layer {
    part: Part,
    /// Millimetres that it needs beside the sheet.
    margin: fn(&Mount) -> f64,
}

macro_rules! layer {
    ($name:literal, $file:literal, $numbers:expr, $margin:expr) => {
        Layer {
            part: part!($name, $file, $numbers),
            margin: $margin,
        }
    };
}

/// For layers that every print has, and whose numbers are those of the lamp.
fn always(_: &Scene) -> Option<Numbers> {
    Some(Numbers::default())
}

/// All layers, from the lowest to the highest.
pub static LAYERS: &[Layer] = &[
    layer!("shadow", "shadow.wgsl", always, |_| 0.0),
    layer!("sheet", "lit-sheet.wgsl", always, |_| 0.0),
    #[cfg(test)]
    layer!(
        "swatch",
        "test-swatch.wgsl",
        tests::swatch,
        |mount| if mount.border > 0.0 {
            mount.swatch
        } else {
            0.0
        }
    ),
    layer!("dust", "dust.wgsl", always, |_| 0.0),
];

/// The layers of a print.
pub fn of(scene: &Scene) -> Chosen {
    Chosen::new(LAYERS.iter().map(|layer| &layer.part), scene)
}

/// The layers of an ordinary print.
pub fn usual() -> Made {
    let layers = LAYERS.iter().enumerate();
    let usual = layers
        .filter(|(_, layer)| std::ptr::fn_addr_eq(layer.part.numbers, always as fn(&Scene) -> _));
    usual.map(|(place, _)| (place, 0)).collect()
}

/// Millimetres beside the sheet that some layer needs.
pub fn margin(mount: &Mount) -> f64 {
    LAYERS
        .iter()
        .map(|layer| (layer.margin)(mount))
        .fold(0.0, f64::max)
}

/// The files of these layers, and code that lays one over the other.
pub fn shaders(made: &Made) -> Vec<(&'static str, &'static str)> {
    let part = |place: usize| &LAYERS[place].part;
    let mut files: Vec<_> = made.iter().map(|(place, _)| part(*place).shader).collect();
    let calls: String = made
        .iter()
        .map(|(place, _)| format!("    stack = add_{}(at, stack);\n", part(*place).name))
        .collect();
    let text = format!(
        "{}fn stacked(at: Spot) -> Stack {{\n    var stack = Stack(vec3(0.0), vec3(0.0), 0.0, 0.0);\n{calls}    return stack;\n}}\n",
        parts::bound(made, part)
    );
    // Each set of layers is compiled once.
    files.push(("layers", text.leak()));
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::{Pod, Zeroable};

    /// A layer as small as one can be: something red and half clear over a corner.
    #[repr(C)]
    #[derive(Clone, Copy, Pod, Zeroable)]
    struct Swatch {
        wide: f32,
        clear: f32,
        unused: [f32; 2],
        colour: [f32; 4],
    }

    pub fn swatch(scene: &Scene) -> Option<Numbers> {
        let wide = scene.edit.mount.swatch;
        (wide > 0.0).then(|| {
            Numbers::of(&Swatch {
                wide: wide as f32,
                clear: 0.5,
                unused: [0.0; 2],
                colour: [0.6, 0.02, 0.02, 0.0],
            })
        })
    }

    #[test]
    fn a_shader_has_only_the_layers_of_its_print() {
        let names = |made: &Made| {
            shaders(made)
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>()
        };
        let usual = usual();
        assert_eq!(
            names(&usual),
            ["shadow.wgsl", "lit-sheet.wgsl", "dust.wgsl", "layers"]
        );
        assert_eq!(parts::bindings(&usual).count(), 0);
        let all: Made = (0..LAYERS.len())
            .map(|place| (place, if place == 2 { 32 } else { 0 }))
            .collect();
        assert_eq!(names(&all)[2], "test-swatch.wgsl");
        assert_eq!(parts::bindings(&all).collect::<Vec<_>>(), [(22, 32)]);
    }
}
