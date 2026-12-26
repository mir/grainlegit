//! Owns the GPU. It develops the photo only when the edit or the view changed.

use crate::geometry::{Geometry, Layout};
use crate::painter::{Painter, SWATCH_EDGE, THUMBNAIL_EDGE, glass};
pub use crate::painter::{SWATCHES, THUMBNAILS};
use crate::photo::{
    Detail, DetailKey, PREVIEW_EDGE, Photo, Read, fit, missing_detail, preview_matrix,
};
use crate::scene::{Explained, Rect, Scene, Thumbnails};
use grainlegit_renderer::trace::{self, span};
use grainlegit_renderer::{
    CloseUp, Developed, Edit, Export, Film, Memo, Pixels, Subject, Tile, View,
};
use std::path::Path;

/// Millimetres of the sheet in a pixel of a swatch.
const SWATCH_PITCH: f64 = 0.0175;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grain {
    Exact,
    /// Approximate, to follow a moving slider.
    Live,
    /// An exact render was interrupted, and the frame before it still shows.
    Stopped,
}

/// What the film has of the photo, which changes with each version of its frame and its detail.
type Seen = [u64; 2];

pub struct Engine {
    film: Film,
    painter: Painter,
    // Each stage below reads the one that its key names the version of. See [Memo].
    /// Size of the open photo and of its preview.
    photo: Memo<(), ([u32; 2], [u32; 2])>,
    framed: Memo<(u64, Geometry), ()>,
    detail: Memo<(u64, DetailKey), ()>,
    developed: Memo<(Seen, Edit, View), (Grain, Option<wgpu::BindGroup>)>,
    /// The glass that the backdrop was blurred for.
    backdrop: Memo<(u64, Vec<Rect>), ()>,
    /// How many thumbnails and swatches are done, which take turns.
    thumbnails: Memo<(u64, Thumbnails, Geometry), usize>,
    close_up: Memo<Explained, ()>,
    /// The upper half of it.
    before: Memo<CloseUp, ()>,
}

impl Engine {
    /// `compiled` is the file for compiled shaders.
    pub fn new(
        adapter: &wgpu::Adapter,
        format: wgpu::TextureFormat,
        compiled: Option<&Path>,
    ) -> Result<Self, String> {
        let film = Film::new(adapter, format, compiled)?;
        let painter = Painter::new(film.device(), format, film.cache(), film.passes().clone());
        // Without the file, the next launch only takes longer.
        let _ = film.save_compiled();
        Ok(Self {
            painter,
            film,
            photo: Memo::default(),
            framed: Memo::default(),
            detail: Memo::default(),
            developed: Memo::default(),
            backdrop: Memo::default(),
            thumbnails: Memo::default(),
            close_up: Memo::default(),
            before: Memo::default(),
        })
    }

    pub fn device(&self) -> &wgpu::Device {
        self.film.device()
    }

    pub fn queue(&self) -> &wgpu::Queue {
        self.film.queue()
    }

    /// Measures the stages of the film from now on, if the GPU can.
    pub fn measure(&self, measures: bool) {
        self.film.measure(measures);
    }

    /// Milliseconds that the GPU worked on each stage of the last frame.
    pub fn stages(&self) -> &[(&'static str, f64)] {
        self.film.stages()
    }

    pub fn has_clock(&self) -> bool {
        self.film.has_clock()
    }

    /// The next scene shows this photo.
    pub fn open(&mut self, photo: &Photo) -> Result<(), String> {
        self.photo.forget();
        self.film
            .open(photo.pixels(), photo.gain.as_deref(), photo.seed)?;
        self.photo.keep((), (photo.source.size(), photo.extent));
        Ok(())
    }

    /// Crops and turns the photo as the scene needs it.
    fn frame(&mut self, geometry: Geometry) -> Result<(), String> {
        let Some(&(size, base)) = self.photo.value() else {
            return Ok(());
        };
        let key = (self.photo.version(), geometry);
        if self.framed.find(&key).is_some() {
            return Ok(());
        }
        let layout = Layout::new(size, &geometry);
        let extent = fit(layout.output, PREVIEW_EDGE);
        let matrix = preview_matrix(&layout, extent, base).floats();
        self.film.frame(layout.output, extent, matrix)?;
        self.framed.keep(key, ());
        Ok(())
    }

    /// The part of the frame that a full-size view still needs.
    pub fn missing_detail(&self, scene: &Scene) -> Option<DetailKey> {
        let &(size, _) = self.photo.value()?;
        if scene.page.is_some() {
            return None;
        }
        let shown = self
            .detail
            .key()
            .filter(|(frame, _)| *frame == self.framed.version());
        let shown = shown.map(|(_, detail)| detail);
        missing_detail(size, &scene.edit, scene.geometry, &scene.view, shown)
    }

    pub fn set_detail(&mut self, detail: &Detail) -> Result<(), String> {
        let framed = self.framed.key().map(|(_, geometry)| *geometry);
        if framed != Some(detail.key.geometry) {
            return Ok(());
        }
        let [left, top, right, bottom] = detail.key.area;
        self.detail.forget();
        // Beside the photo a crop is empty, like a single clear pixel.
        let (extent, rgba): (_, &[u8]) = if detail.rgba.is_empty() {
            ([1, 1], &[0; 4])
        } else {
            (detail.extent, &detail.rgba)
        };
        let region = detail.region;
        let pixels = Pixels {
            extent,
            rgba,
            region,
        };
        self.film.detail(
            pixels,
            [left, top],
            [right - left, bottom - top],
            detail.matrix.floats(),
        )?;
        self.detail.keep((self.framed.version(), detail.key), ());
        Ok(())
    }

    /// Develops the photo for a scene. Do it before taking a buffer from the screen, which would
    /// otherwise wait for the film too. After a live frame the GPU may still work on it.
    pub fn develop(&mut self, scene: &Scene, live: bool) -> Result<Grain, String> {
        if scene.page.is_some() {
            return Ok(Grain::Exact);
        }
        self.close_up(scene)?;
        self.frame(scene.geometry)?;
        let seen = [self.framed.version(), self.detail.version()];
        let key = (seen, scene.edit, scene.view);
        if let (Some(last), Some((grain, _))) = (self.developed.key(), self.developed.value())
            && *last == key
            && (live || *grain == Grain::Exact)
        {
            self.film.send();
            return Ok(*grain);
        }
        let (grain, photo) = match self.film.develop(scene.edit, &scene.view, live)? {
            Developed::Exact(photo) => (Grain::Exact, photo),
            Developed::Live(photo) => (Grain::Live, photo),
            Developed::Stopped => return Ok(Grain::Stopped),
        };
        self.developed.keep(key, (grain, photo));
        Ok(grain)
    }

    /// Renders the close-up of a scene, which has to follow a slider.
    fn close_up(&mut self, scene: &Scene) -> Result<(), String> {
        let Some(wanted) = &scene.close_up else {
            return Ok(());
        };
        // A thumbnail was or will be in the same place.
        if self.thumbnails.value().is_some() {
            self.thumbnails.forget();
            self.painter.forget_thumbnails();
            self.close_up.forget();
            self.before.forget();
        }
        let side = THUMBNAIL_EDGE;
        let Some(before) = &wanted.before else {
            self.before.forget();
            if self.close_up.find(wanted).is_none() {
                let target = self.painter.close_up(0);
                self.film.chart(target, &wanted.now, [side; 2])?;
                self.close_up.keep(wanted.clone(), ());
            }
            return Ok(());
        };
        let half = [side, side / 2];
        if self.before.find(before).is_none() {
            self.film.chart(self.painter.close_up(0), before, half)?;
            self.before.keep(before.clone(), ());
        }
        if self.close_up.find(wanted).is_none() {
            let target = self.painter.close_up(half[1]);
            self.film.chart(target, &wanted.now, half)?;
            self.close_up.keep(wanted.clone(), ());
        }
        Ok(())
    }

    /// Renders one more thumbnail, and returns whether there was one to render.
    pub fn thumbnail(&mut self, scene: &Scene) -> Result<bool, String> {
        let (Some(wanted), Some(&(size, base))) = (&scene.thumbnails, self.photo.value()) else {
            self.thumbnails.forget();
            return Ok(false);
        };
        let geometry = &scene.geometry;
        let key = (self.photo.version(), wanted.clone(), *geometry);
        if self.thumbnails.find(&key).is_none() {
            self.painter.forget_thumbnails();
            self.close_up.forget();
            self.before.forget();
            self.thumbnails.keep(key, 0);
        }
        let Some(done) = self.thumbnails.value_mut() else {
            return Ok(false);
        };
        let kinds = if wanted.swatches { 2 } else { 1 };
        let Some((layer, edit)) = wanted.edits.get(*done / kinds) else {
            return Ok(false);
        };
        let swatch = *done % kinds == 1;
        *done += 1;
        if swatch {
            let paper = edit.film.paper;
            if paper > 0 {
                let target = self.painter.swatch(paper);
                let close_up = CloseUp {
                    edit: *edit,
                    subject: Subject::Sheet {
                        pitch: SWATCH_PITCH,
                        outline: false,
                    },
                };
                self.film.close_up(target, &close_up, [SWATCH_EDGE; 2])?;
                self.painter.show_swatch(paper);
            }
            return Ok(true);
        }
        let layout = Layout::new(size, geometry);
        let extent = fit(layout.output, THUMBNAIL_EDGE);
        let matrix = preview_matrix(&layout, extent, base).floats();
        let target = self.painter.thumbnail(*layer);
        self.film.thumbnail(target, edit, extent, matrix)?;
        self.painter.show_thumbnail(*layer);
        Ok(true)
    }

    /// Renders a photo into a layer of the pages, to show it beside the open one.
    pub fn page(
        &mut self,
        layer: u32,
        photo: &Photo,
        edit: &Edit,
        geometry: &Geometry,
    ) -> Result<(), String> {
        let layout = Layout::new(photo.source.size(), geometry);
        // As large as the layer has room for with a border.
        let room = fit(edit.framed(layout.output), PREVIEW_EDGE);
        let edge = (1..=PREVIEW_EDGE)
            .rev()
            .find(|&edge| {
                let framed = edit.framed(fit(layout.output, edge));
                framed[0].max(framed[1]) <= room[0].max(room[1])
            })
            .unwrap_or(PREVIEW_EDGE);
        let extent = fit(layout.output, edge);
        let matrix = preview_matrix(&layout, extent, photo.extent).floats();
        let (pixels, gain) = (photo.pixels(), photo.gain.as_deref());
        let target = self.painter.page(layer);
        self.film
            .page(target, pixels, gain, photo.seed, edit, extent, matrix)
    }

    /// Fills a layer of the gallery.
    pub fn set_picture(&mut self, layer: u32, rgba: &[u8]) {
        self.painter.set_picture(self.film.queue(), layer, rgba);
    }

    /// Starts an export of the open photo at full size.
    pub fn export(&self, edit: Edit, geometry: &Geometry) -> Result<Export, String> {
        let &(size, base) = self.photo.value().ok_or("No photo is open")?;
        let layout = Layout::new(size, geometry);
        let extent = fit(layout.output, PREVIEW_EDGE);
        let matrix = preview_matrix(&layout, extent, base).floats();
        self.film.export(edit, layout.output, extent, matrix)
    }

    /// Resamples pixels for a measurement, as RGB.
    pub fn read(&self, read: &Read) -> Result<Vec<u8>, String> {
        let pixels = Pixels {
            extent: read.extent,
            rgba: &read.rgba,
            region: read.region,
        };
        self.film.source(&pixels, read.size, read.matrix.floats())
    }

    /// Renders the `inner` part (left, top, right, bottom) of an export, which counts its border,
    /// from the pixels around it.
    pub fn tile(
        &self,
        export: &Export,
        inner: [u32; 4],
        detail: &Detail,
    ) -> Result<Vec<u8>, String> {
        let size = |[left, top, right, bottom]: [u32; 4]| [left, top, right - left, bottom - top];
        self.film.tile(
            export,
            &Tile {
                pixels: (!detail.rgba.is_empty()).then_some(Pixels {
                    extent: detail.extent,
                    rgba: &detail.rgba,
                    region: detail.region,
                }),
                area: size(inner),
                outer: size(detail.key.area),
                matrix: detail.matrix.floats(),
            },
        )
    }

    /// Waits until the GPU has done all live frames, and returns whether there were any.
    pub fn settle(&mut self) -> Result<bool, String> {
        self.film.settle()
    }

    /// Runs the captured pass alone; see [grainlegit_renderer::tune].
    #[cfg(feature = "tune")]
    pub fn replay(&self, count: u32) -> Result<(), String> {
        self.film.replay(count)
    }

    /// Adds what was recorded to a file, which waits for the GPU.
    pub fn save_trace(&self, path: &Path) -> std::io::Result<()> {
        self.film.passes().collect();
        trace::save(path)
    }

    /// Lets the GPU save power until the next render.
    pub fn lower_clock(&self) {
        self.film.lower_clock();
    }

    pub fn paint(&mut self, scene: &Scene, target: &wgpu::TextureView) {
        let _span = span("paint");
        let mut encoder = self
            .film
            .device()
            .create_command_encoder(&Default::default());
        let glass = glass(scene);
        let moves = scene.page.is_some() || !scene.beside.is_empty();
        let key = (self.developed.version(), glass);
        if moves || self.backdrop.find(&key).is_none() {
            let photo = self.developed.value().and_then(|(_, photo)| photo.as_ref());
            let film = &self.film;
            self.painter.backdrop(
                film.device(),
                film.queue(),
                &mut encoder,
                scene,
                |encoder, target| {
                    film.draw(encoder, target, photo);
                },
            );
            if moves {
                self.backdrop.forget();
            } else {
                self.backdrop.keep(key, ());
            }
        }
        self.painter.paint(
            self.film.device(),
            self.film.queue(),
            &mut encoder,
            scene,
            target,
        );
        self.film.submit(encoder);
    }
}
