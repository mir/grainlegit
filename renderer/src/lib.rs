// Export and Erase are only connected on Android so far.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

#[cfg(any(target_os = "android", target_os = "macos"))]
mod edit;
#[cfg(any(target_os = "android", target_os = "macos"))]
mod emulsion;
#[cfg(any(target_os = "android", target_os = "macos"))]
mod gain;
#[cfg(any(target_os = "android", target_os = "macos"))]
mod gpu;
#[cfg(any(target_os = "android", target_os = "macos"))]
mod lens;
#[cfg(any(target_os = "android", target_os = "macos"))]
mod preview;

#[cfg(any(target_os = "android", target_os = "macos"))]
pub mod embed;
#[cfg(any(target_os = "android", target_os = "macos"))]
pub use edit::{Adjust, Edit, Lens};

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
mod clock;
#[cfg(any(target_os = "android", target_os = "macos"))]
mod detail;
#[cfg(all(test, target_os = "macos"))]
mod gpu_test;
#[cfg(any(target_os = "android", target_os = "macos"))]
pub mod jpeg;
#[cfg(any(target_os = "android", target_os = "macos"))]
mod source;
