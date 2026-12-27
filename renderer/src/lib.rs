//! Develops photos on the GPU.
//!
//! [Film] holds a photo and renders it. It takes an image through the stages of `pipeline`, each of
//! which has a module of its own and knows only `gpu`, not the others.

mod age;
mod compiled;
mod darkroom;
mod develop;
mod edit;
mod emulsion;
mod enlarger;
mod film;
mod gain;
mod gpu;
mod iron;
pub mod jpeg;
mod lamp;
mod layers;
mod lens;
mod memo;
mod mill;
mod mount;
mod paper;
mod parts;
mod pipeline;
mod plate;
mod present;
mod printer;
mod settings;
mod shifts;
mod source;
mod table;
mod timer;
pub mod trace;
pub mod tune;
mod white_balance;

#[cfg(target_os = "android")]
mod clock;
mod cloth;
#[cfg(all(test, target_os = "macos"))]
mod pipeline_test;

pub use age::AGING;
pub use edit::{Adjust, Edit, Lens};
pub use emulsion::auto_grain_size;
pub use film::{CloseUp, Developed, Export, Film, Pixels, Subject, Tile};
pub use gain::Gain;
pub use gpu::interrupt;
pub use memo::Memo;
pub use mount::{BorderStyle, FOLDS, Mount, Region};
pub use paper::{PAPERS, Paper};
pub use present::View;
pub use settings::{
    Clouds, FILTERS, Filter, Making, Negative, Printing, Scan, Settings, Stock, negative_stocks,
};
pub use table::Table;
pub use white_balance::{Sample, white_balance};
