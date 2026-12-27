//! What lies under, on and over a print: the table, the light on the sheet, and dust.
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
//! A layer can't move or blur the picture. That takes a pass of its own after the print.

use crate::edit::Edit;
use crate::lamp::Material;
use crate::mount::{Dice, Mount};
use bytemuck::Pod;

/// The first binding of the numbers of layers. Those of the lamp are below.
const NUMBERS: u32 = 20;

/// A print, for the numbers of its layers. Lengths are in millimetres.
#[allow(dead_code, reason = "layers to come need more of it")]
pub struct Scene<'a> {
    pub edit: &'a Edit,
    /// Size of the picture, and the width of its border.
    pub size: [f64; 2],
    pub wide: f64,
    pub material: &'a Material,
    pub seed: u64,
}

impl Scene<'_> {
    /// Random numbers for a layer, which stay the same for a photo until `turn` changes.
    #[allow(dead_code, reason = "for layers to come")]
    pub fn dice(&self, layer: &str, turn: u32) -> Dice {
        // Far from the small numbers of mount.rs.
        let own = layer.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        Dice::new(self.seed, turn, own)
    }
}

/// The numbers of a layer, as its shader reads them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Numbers(Vec<u8>);

impl Numbers {
    #[allow(dead_code, reason = "for layers to come")]
    pub fn of(numbers: &impl Pod) -> Self {
        Self(bytemuck::bytes_of(numbers).to_vec())
    }
}

pub struct Layer {
    pub name: &'static str,
    /// The file of its shader, and its text.
    shader: (&'static str, &'static str),
    /// What it is like on a print. None if the print does not have it.
    numbers: fn(&Scene) -> Option<Numbers>,
    /// Millimetres that it needs beside the sheet.
    margin: fn(&Mount) -> f64,
}

macro_rules! layer {
    ($name:literal, $file:literal, $numbers:expr, $margin:expr) => {
        Layer {
            name: $name,
            shader: ($file, include_str!(concat!("shaders/", $file))),
            numbers: $numbers,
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
    layer!("table", "table.wgsl", always, |_| 0.0),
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

/// The layers that a print has, by their places in [LAYERS], with their numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Layers(Vec<(usize, Numbers)>);

/// Which layers a shader has, and how many bytes of numbers each reads.
pub type Made = Vec<(usize, usize)>;

impl Layers {
    pub fn new(scene: &Scene) -> Self {
        let layers = LAYERS.iter().enumerate();
        Self(
            layers
                .filter_map(|(place, layer)| Some((place, (layer.numbers)(scene)?)))
                .collect(),
        )
    }

    pub fn made(&self) -> Made {
        let layers = self.0.iter();
        layers
            .map(|(place, numbers)| (*place, numbers.0.len()))
            .collect()
    }

    /// The bindings and bytes of their numbers.
    pub fn numbers(&self) -> impl Iterator<Item = (u32, &[u8])> {
        let layers = self.0.iter().filter(|(_, numbers)| !numbers.0.is_empty());
        layers.map(|(place, numbers)| (NUMBERS + *place as u32, &numbers.0[..]))
    }
}

/// The layers of an ordinary print.
pub fn usual() -> Made {
    let layers = LAYERS.iter().enumerate();
    let usual =
        layers.filter(|(_, layer)| std::ptr::fn_addr_eq(layer.numbers, always as fn(&Scene) -> _));
    usual.map(|(place, _)| (place, 0)).collect()
}

/// Millimetres beside the sheet that some layer needs.
pub fn margin(mount: &Mount) -> f64 {
    LAYERS
        .iter()
        .map(|layer| (layer.margin)(mount))
        .fold(0.0, f64::max)
}

/// The bindings of a shader with these layers, and their sizes.
pub fn bindings(made: &Made) -> impl Iterator<Item = (u32, usize)> {
    let layers = made.iter().filter(|(_, size)| *size > 0);
    layers.map(|(place, size)| (NUMBERS + *place as u32, *size))
}

/// The files of these layers, and code that lays one over the other.
pub fn shaders(made: &Made) -> Vec<(&'static str, &'static str)> {
    let mut parts: Vec<_> = made
        .iter()
        .map(|(place, _)| LAYERS[*place].shader)
        .collect();
    let mut bound = String::new();
    let mut calls = String::new();
    for (place, size) in made {
        let name = LAYERS[*place].name;
        if *size > 0 {
            let kind = name[..1].to_uppercase() + &name[1..];
            let binding = NUMBERS + *place as u32;
            bound += &format!("@group(0) @binding({binding}) var<uniform> {name}: {kind};\n");
        }
        calls += &format!("    stack = add_{name}(at, stack);\n");
    }
    let text = format!(
        "{bound}fn stacked(at: Spot) -> Stack {{\n    var stack = Stack(vec3(0.0), vec3(0.0));\n{calls}    return stack;\n}}\n"
    );
    // Each set of layers is compiled once.
    parts.push(("layers", text.leak()));
    parts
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
            ["table.wgsl", "lit-sheet.wgsl", "dust.wgsl", "layers"]
        );
        assert_eq!(bindings(&usual).count(), 0);
        let all: Made = (0..LAYERS.len())
            .map(|place| (place, if place == 2 { 32 } else { 0 }))
            .collect();
        assert_eq!(names(&all)[2], "test-swatch.wgsl");
        assert_eq!(bindings(&all).collect::<Vec<_>>(), [(NUMBERS + 2, 32)]);
    }
}
