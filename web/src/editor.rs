//! The open photo on the GPU.

use grainlegit_app::edit::Edit;
use grainlegit_app::geometry::{Geometry, Layout};
use grainlegit_app::photo::{
    DetailKey, Memory, PREVIEW_EDGE, fit, load_detail, missing_detail, preview_matrix,
};
use grainlegit_app::state::State;
use grainlegit_renderer::{Developed, Edit as Native, Export, Film, Pixels, Reading, View};
use std::sync::Arc;

/// Longest side of a thumbnail.
const THUMBNAIL_EDGE: u32 = 280;

struct Open {
    source: Arc<Memory>,
    /// Size of the preview.
    small: [u32; 2],
    seed: u64,
}

/// What [Inner::film] shows of the photo.
#[derive(Default)]
struct Shown {
    geometry: Option<Geometry>,
    detail: Option<DetailKey>,
}

pub struct Inner {
    pub film: Film,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pub state: State,
    pub cropping: bool,
    photo: Option<Open>,
    shown: Shown,
}

/// An export that goes on while the edit may change.
pub struct Job {
    pub export: Export,
    pub source: Arc<Memory>,
    pub geometry: Geometry,
    pub edit: Native,
    pub seed: u64,
    /// Size of the picture, and with its border.
    pub picture: [u32; 2],
    pub size: [u32; 2],
    pub inset: u32,
    pub padding: u32,
}

impl Inner {
    pub async fn new(canvas: web_sys::HtmlCanvasElement) -> Result<Self, String> {
        let size = [canvas.width().max(1), canvas.height().max(1)];
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|error| error.to_string())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|error| error.to_string())?;
        let mut config = surface
            .get_default_config(&adapter, size[0], size[1])
            .ok_or("The GPU cannot draw on this page")?;
        // The film writes sRGB code values itself.
        config.format = config.format.remove_srgb_suffix();
        config.view_formats.clear();
        let film = Film::opened(&adapter, config.format, None).await?;
        surface.configure(film.device(), &config);
        Ok(Self {
            film,
            surface,
            config,
            state: State::new(Edit::default()),
            cropping: false,
            photo: None,
            shown: Shown::default(),
        })
    }

    pub fn open(
        &mut self,
        size: [u32; 2],
        rgba: Vec<u8>,
        small: [u32; 2],
        preview: &[u8],
        seed: u64,
    ) -> Result<(), String> {
        let bytes = |[width, height]: [u32; 2]| width as usize * height as usize * 4;
        if rgba.len() != bytes(size) || preview.len() != bytes(small) {
            return Err("The photo is incomplete".into());
        }
        self.photo = None;
        self.shown = Shown::default();
        let pixels = Pixels {
            extent: small,
            rgba: preview,
            region: [0, 0, size[0], size[1]],
        };
        self.film.open(pixels, None, seed)?;
        self.state = State::new(Edit::default());
        self.cropping = false;
        self.photo = Some(Open {
            source: Arc::new(Memory { size, rgba }),
            small,
            seed,
        });
        Ok(())
    }

    /// Size of the photo, once one is open.
    pub fn size(&self) -> Option<[u32; 2]> {
        self.photo.as_ref().map(|photo| photo.source.size)
    }

    /// The whole turned photo, and the crop in it.
    pub fn layouts(&self) -> Option<(Layout, Layout)> {
        let geometry = self.state.edit.geometry;
        let size = self.size()?;
        let whole = Layout::new(size, &geometry.without_crop());
        Some((whole, Layout::new(size, &geometry)))
    }

    /// Size of what [Self::render] shows.
    pub fn frame(&self) -> [u32; 2] {
        match self.layouts() {
            None => [1, 1],
            Some((whole, _)) if self.cropping => whole.output,
            Some((_, crop)) => self.state.edit.framed(crop.output),
        }
    }

    pub fn crop(&mut self, [left, top, width, height]: [f64; 4]) {
        let Some((whole, _)) = self.layouts() else {
            return;
        };
        let bounds = whole.output.map(f64::from);
        let geometry = &mut self.state.edit.geometry;
        geometry.size = [width / bounds[0], height / bounds[1]].map(|v| v.clamp(0.02, 1.0) as f32);
        let center = [left + width / 2.0, top + height / 2.0];
        geometry.center = [center[0] / bounds[0], center[1] / bounds[1]].map(|v| v as f32);
    }

    pub fn render(
        &mut self,
        viewport: [u32; 2],
        center: [f32; 2],
        scale: f32,
        compare: bool,
        live: bool,
    ) -> Result<bool, String> {
        let Some(photo) = &self.photo else {
            return Ok(false);
        };
        if [self.config.width, self.config.height] != viewport {
            [self.config.width, self.config.height] = viewport.map(|side| side.max(1));
            self.surface.configure(self.film.device(), &self.config);
        }
        let mut edit = self.state.edit.native();
        let mut geometry = self.state.edit.geometry;
        if self.cropping {
            edit = edit.unmounted();
            geometry = geometry.without_crop();
        }
        let size = photo.source.size;
        if self.shown.geometry != Some(geometry) {
            let layout = Layout::new(size, &geometry);
            let extent = fit(layout.output, PREVIEW_EDGE);
            let matrix = preview_matrix(&layout, extent, photo.small).floats();
            self.film.frame(layout.output, extent, matrix)?;
            self.shown = Shown {
                geometry: Some(geometry),
                detail: None,
            };
        }
        let view = View {
            viewport,
            center,
            scale,
            compare,
            warp: None,
        };
        let shown = self.shown.detail.as_ref();
        if let Some(key) = missing_detail(size, &edit, geometry, &view, shown) {
            let detail = load_detail(&*photo.source, key)?;
            let [left, top, right, bottom] = key.area;
            // Beside the photo a crop is empty, like a single clear pixel.
            let (extent, rgba): (_, &[u8]) = if detail.rgba.is_empty() {
                ([1, 1], &[0; 4])
            } else {
                (detail.extent, &detail.rgba)
            };
            let pixels = Pixels {
                extent,
                rgba,
                region: detail.region,
            };
            let extent = [right - left, bottom - top];
            let matrix = detail.matrix.floats();
            self.film.detail(pixels, [left, top], extent, matrix)?;
            self.shown.detail = Some(key);
        }
        let (bindings, approximate) = match self.film.develop(edit, &view, live)? {
            Developed::Exact(bindings) => (bindings, false),
            Developed::Live(bindings) => (bindings, true),
            Developed::Stopped => return Ok(true),
        };
        use wgpu::CurrentSurfaceTexture::{Suboptimal, Success};
        let (Success(texture) | Suboptimal(texture)) = self.surface.get_current_texture() else {
            return Err("The browser gave no canvas to draw on".into());
        };
        let target = texture.texture.create_view(&Default::default());
        let mut encoder = self
            .film
            .device()
            .create_command_encoder(&Default::default());
        self.film.draw(&mut encoder, &target, bindings.as_ref());
        self.film.submit(encoder);
        self.film.queue().present(texture);
        Ok(approximate)
    }

    /// Renders the photo with another choice, and returns its size too.
    pub fn start_thumbnail(&self, kind: &str, index: usize) -> Result<(Reading, [u32; 2]), String> {
        let photo = self.photo.as_ref().ok_or("No photo is open")?;
        let edit = crate::controls::choice(&self.state.edit, kind, index);
        let layout = Layout::new(photo.source.size, &edit.geometry);
        let extent = fit(layout.output, THUMBNAIL_EDGE);
        let matrix = preview_matrix(&layout, extent, photo.small).floats();
        let texture = self.film.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("thumbnail"),
            size: wgpu::Extent3d {
                width: extent[0],
                height: extent[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let native = edit.native().unmounted();
        self.film
            .thumbnail(texture.as_image_copy(), &native, extent, matrix)?;
        let area = [0, 0, extent[0], extent[1]];
        Ok((self.film.start_reading(&texture, area)?, extent))
    }

    pub fn start_export(&self) -> Result<Job, String> {
        let photo = self.photo.as_ref().ok_or("No photo is open")?;
        let geometry = self.state.edit.geometry;
        let edit = self.state.edit.native();
        let layout = Layout::new(photo.source.size, &geometry);
        let picture = layout.output;
        let extent = fit(picture, PREVIEW_EDGE);
        let matrix = preview_matrix(&layout, extent, photo.small).floats();
        Ok(Job {
            export: self.film.export(edit, picture, extent, matrix)?,
            source: photo.source.clone(),
            geometry,
            seed: photo.seed,
            picture,
            size: edit.framed(picture),
            inset: edit.inset(picture),
            padding: edit.padding(picture)?,
            edit,
        })
    }
}
