//! Compiled shaders, kept in a file between launches. Compiling them takes most of a launch.

use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub struct Compiled {
    cache: wgpu::PipelineCache,
    path: PathBuf,
    /// What the file had when it was opened.
    saved: Arc<Vec<u8>>,
}

impl Compiled {
    /// None where the driver keeps them itself, or cannot.
    pub fn open(device: &wgpu::Device, path: &Path) -> Option<Self> {
        if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            return None;
        }
        let saved = std::fs::read(path).unwrap_or_default();
        // The file is private to the app and only [Self::save] writes it, always whole. If it is
        // of another driver or version of wgpu, the cache starts empty.
        let cache = unsafe {
            device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some("compiled shaders"),
                data: (!saved.is_empty()).then_some(&saved),
                fallback: true,
            })
        };
        Some(Self {
            cache,
            path: path.into(),
            saved: saved.into(),
        })
    }

    pub fn cache(&self) -> &wgpu::PipelineCache {
        &self.cache
    }

    /// Writes the file, if there is anything new for it.
    pub fn save(&self) -> std::io::Result<()> {
        let Some(data) = self.cache.get_data().filter(|data| *data != *self.saved) else {
            return Ok(());
        };
        // A launch that ends in the middle leaves the old file.
        let new = self.path.with_extension("new");
        std::fs::write(&new, data)?;
        std::fs::rename(&new, &self.path)
    }
}
