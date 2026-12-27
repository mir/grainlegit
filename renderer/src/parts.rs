//! Steps that are put together from parts, each with a shader file and numbers of its own.
//!
//! [layers](crate::layers) and [shifts](crate::shifts) are lists of them. A print only gets the code of
//! those that it has, so what it lacks costs nothing.

use crate::edit::Edit;
use crate::lamp::Material;
use crate::mount::Dice;
use bytemuck::Pod;

/// The first binding of the numbers of parts. Those of the step itself are below.
const NUMBERS: u32 = 20;

/// A print, for the numbers of its parts. Lengths are in millimetres.
pub struct Scene<'a> {
    pub edit: &'a Edit,
    /// Size of the picture, and the width of its border.
    pub size: [f64; 2],
    #[allow(dead_code, reason = "layers to come need it")]
    pub wide: f64,
    #[allow(dead_code, reason = "layers to come need it")]
    pub material: &'a Material,
    pub seed: u64,
}

impl Scene<'_> {
    /// Random numbers for a part, which stay the same for a photo until `turn` changes.
    #[allow(dead_code, reason = "for parts to come")]
    pub fn dice(&self, part: &str, turn: u32) -> Dice {
        // Far from the small numbers of mount.rs.
        let own = part.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        Dice::new(self.seed, turn, own)
    }
}

/// The numbers of a part, as its shader reads them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Numbers(Vec<u8>);

impl Numbers {
    pub fn of(numbers: &impl Pod) -> Self {
        Self(bytemuck::bytes_of(numbers).to_vec())
    }
}

pub struct Part {
    pub name: &'static str,
    /// The file of its shader, and its text.
    pub shader: (&'static str, &'static str),
    /// What it is like on a print. None if the print does not have it.
    pub numbers: fn(&Scene) -> Option<Numbers>,
}

macro_rules! part {
    ($name:literal, $file:literal, $numbers:expr) => {
        $crate::parts::Part {
            name: $name,
            shader: ($file, include_str!(concat!("shaders/", $file))),
            numbers: $numbers,
        }
    };
}
pub(crate) use part;

/// The parts that a print has, by their places in their list, with their numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen(Vec<(usize, Numbers)>);

/// Which parts a shader has, and how many bytes of numbers each reads.
pub type Made = Vec<(usize, usize)>;

impl Chosen {
    pub fn new<'a>(parts: impl Iterator<Item = &'a Part>, scene: &Scene) -> Self {
        let chosen = parts.enumerate();
        Self(
            chosen
                .filter_map(|(place, part)| Some((place, (part.numbers)(scene)?)))
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn made(&self) -> Made {
        let parts = self.0.iter();
        parts
            .map(|(place, numbers)| (*place, numbers.0.len()))
            .collect()
    }

    /// The bindings and bytes of their numbers.
    pub fn numbers(&self) -> impl Iterator<Item = (u32, &[u8])> {
        let parts = self.0.iter().filter(|(_, numbers)| !numbers.0.is_empty());
        parts.map(|(place, numbers)| (NUMBERS + *place as u32, &numbers.0[..]))
    }
}

/// The bindings of a shader with these parts, and their sizes.
pub fn bindings(made: &Made) -> impl Iterator<Item = (u32, usize)> {
    let parts = made.iter().filter(|(_, size)| *size > 0);
    parts.map(|(place, size)| (NUMBERS + *place as u32, *size))
}

/// Code that binds the numbers of these parts. Those of `folds` are a `Folds` that is called `folds`.
pub fn bound<'a>(made: &Made, part: impl Fn(usize) -> &'a Part) -> String {
    let parts = made.iter().filter(|(_, size)| *size > 0);
    parts
        .map(|(place, _)| {
            let name = part(*place).name;
            let kind = name[..1].to_uppercase() + &name[1..];
            let binding = NUMBERS + *place as u32;
            format!("@group(0) @binding({binding}) var<uniform> {name}: {kind};\n")
        })
        .collect()
}
