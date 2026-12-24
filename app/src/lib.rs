//! The Grainlegit editor in Rust alone. It will replace the Kotlin app once it can do the same.
//!
//! [ui::Ui] turns touches into a [scene::Scene], which is plain data. [engine::Engine] develops
//! the photo and draws the scene. Android runs them on two threads; the tests run them in turn.

mod canvas;
pub mod capture;
pub mod colour;
pub mod edit;
pub mod engine;
pub mod export;
pub mod gallery;
pub mod geometry;
pub mod haptics;
mod icons;
mod motion;
mod painter;
pub mod photo;
pub mod removal;
pub mod retouch;
pub mod saved;
pub mod scene;
pub mod selection;
pub mod state;
mod text;
pub mod ui;

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
mod erase;
#[cfg(target_os = "android")]
mod media;
#[cfg(target_os = "android")]
mod models;
#[cfg(target_os = "android")]
mod ort;
