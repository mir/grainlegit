//! The Grainlegit editor.
//!
//! [ui::Ui] turns touches into a [scene::Scene], which is plain data. [engine::Engine] develops
//! the photo and draws the scene. Android runs them on two threads; the tests run them in turn.

mod canvas;
pub mod capture;
pub mod colour;
pub mod controls;
pub mod edit;
pub mod engine;
pub mod export;
pub mod gallery;
pub mod geometry;
pub mod haptics;
mod icons;
pub mod import;
pub mod looks;
mod motion;
mod painter;
pub mod photo;
pub mod saved;
pub mod scene;
pub mod state;
mod text;
pub mod ui;

#[cfg(target_os = "android")]
mod android;
