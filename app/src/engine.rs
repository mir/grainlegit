//! Owns the GPU. It develops the photo only when the edit or the view changed.

use crate::geometry::{Geometry, Layout, Matrix};
use crate::painter::{Painter, THUMBNAIL_EDGE, glass};
use crate::photo::{Detail, DetailKey, PREVIEW_EDGE, Photo, fit};
use crate::removal::{Read, SIDE};
use crate::retouch::{Retouch, Store, fill_gain};
use crate::scene::{Rect, Scene, Thumbnails};
use grainlegit_renderer::{Developed, Edit, Export, Film, Gain, Memo, Patch, Pixels, Tile, View};
use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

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
    store: Arc<Store>,
    // Each stage below reads the one that its key names the version of. See [Memo].
    photo: Memo<(), Photo>,
    /// What was removed from the photo that the film has, and how to draw it.
    patches: Memo<(u64, Vec<Retouch>), Arc<Vec<Patch>>>,
    framed: Memo<(u64, Geometry), ()>,
    detail: Memo<(u64, DetailKey), ()>,
    developed: Memo<(Seen, Edit, View), (Grain, Option<wgpu::BindGroup>)>,
    /// The masks that took another size, and the glass that the backdrop was blurred for.
    backdrop: Memo<(u64, u64, Vec<Rect>), ()>,
    resized: u64,
    /// How many thumbnails are done.
    thumbnails: Memo<(u64, Thumbnails, Geometry), usize>,
}

/// From pixels of a scaled-down frame to those of the scaled-down photo.
fn preview_matrix(layout: &Layout, extent: [u32; 2], base: [u32; 2]) -> Matrix {
    let ratio = |a: [u32; 2], b: [u32; 2]| {
        Matrix::scale(
            f64::from(a[0]) / f64::from(b[0]),
            f64::from(a[1]) / f64::from(b[1]),
        )
    };
    ratio(layout.output, extent)
        .then(layout.to_photo)
        .then(ratio(base, layout.photo))
}

/// The gain map of a photo without what was removed from it.
fn filled_gain<'a>(photo: &'a Photo, patches: &[Patch]) -> Option<Cow<'a, Gain>> {
    let gain = photo.gain.as_deref()?;
    if patches.is_empty() {
        return Some(Cow::Borrowed(gain));
    }
    let mut filled = gain.clone();
    fill_gain(&mut filled.rgba, gain.extent, photo.source.size(), patches);
    Some(Cow::Owned(filled))
}

impl Engine {
    /// `store` has the patches that scenes name, and `compiled` is the file for compiled shaders.
    pub fn new(
        adapter: &wgpu::Adapter,
        format: wgpu::TextureFormat,
        store: Arc<Store>,
        compiled: Option<&Path>,
    ) -> Result<Self, String> {
        let film = Film::new(adapter, format, compiled)?;
        let painter = Painter::new(film.device(), format, film.cache());
        // Without the file, the next launch only takes longer.
        let _ = film.save_compiled();
        Ok(Self {
            painter,
            film,
            store,
            photo: Memo::default(),
            patches: Memo::default(),
            framed: Memo::default(),
            detail: Memo::default(),
            developed: Memo::default(),
            backdrop: Memo::default(),
            resized: 0,
            thumbnails: Memo::default(),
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
    pub fn open(&mut self, photo: &Photo) {
        self.photo.keep((), photo.clone());
    }

    /// Size of the open photo and of its preview.
    fn sizes(&self) -> Option<([u32; 2], [u32; 2])> {
        let photo = self.photo.value()?;
        Some((photo.source.size(), photo.extent))
    }

    /// Gives the film the open photo without what was removed from it.
    fn retouch(&mut self, retouches: &[Retouch]) -> Result<(), String> {
        let Some(photo) = self.photo.value() else {
            return Ok(());
        };
        let key = (self.photo.version(), retouches.to_vec());
        if self.patches.find(&key).is_some() {
            return Ok(());
        }
        let patches = Arc::new(self.store.patches(retouches)?);
        let gain = filled_gain(photo, &patches);
        self.film
            .open(photo.pixels(&patches), gain.as_deref(), photo.seed)?;
        self.patches.keep(key, patches);
        Ok(())
    }

    /// Crops and turns the photo as the scene needs it.
    fn frame(&mut self, geometry: Geometry, retouches: &[Retouch]) -> Result<(), String> {
        self.retouch(retouches)?;
        let Some((size, base)) = self.sizes() else {
            return Ok(());
        };
        let key = (self.patches.version(), geometry);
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
        const SPARE: u32 = 48;
        let (size, _) = self.sizes()?;
        let view = &scene.view;
        if scene.page.is_some() || view.scale != 1.0 || view.warp.is_some() || view.compare {
            return None;
        }
        let frame = Layout::new(size, &scene.geometry).output;
        // A photo no larger than its preview has no more detail.
        if frame == fit(frame, PREVIEW_EDGE) {
            return None;
        }
        let padding = scene.edit.padding(frame).ok()?;
        let area = |margin: u32| {
            let edge = |axis: usize, side: f32| {
                let at = view.center[axis] + side * view.viewport[axis] as f32 / 2.0;
                let at = if side < 0.0 {
                    at.floor() - margin as f32
                } else {
                    at.ceil() + margin as f32
                };
                at.clamp(0.0, frame[axis] as f32) as u32
            };
            [edge(0, -1.0), edge(1, -1.0), edge(0, 1.0), edge(1, 1.0)]
        };
        let needed = area(padding);
        let covered = self.detail.key().is_some_and(|(frame, detail)| {
            let area = detail.area;
            *frame == self.framed.version()
                && detail.geometry == scene.geometry
                && (0..2).all(|i| area[i] <= needed[i] && area[i + 2] >= needed[i + 2])
        });
        let area = area(padding + SPARE);
        (!covered && area[0] < area[2] && area[1] < area[3]).then_some(DetailKey {
            geometry: scene.geometry,
            area,
        })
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
            patches: match self.patches.value() {
                Some(patches) if !detail.rgba.is_empty() => patches,
                _ => &[],
            },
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

    /// Develops the photo for a scene and waits for the GPU. Do it before taking a buffer from
    /// the screen, which would otherwise wait for the film too.
    pub fn develop(&mut self, scene: &Scene, live: bool) -> Result<Grain, String> {
        if scene.page.is_some() {
            return Ok(Grain::Exact);
        }
        self.frame(scene.geometry, &scene.retouches)?;
        let seen = [self.framed.version(), self.detail.version()];
        let key = (seen, scene.edit, scene.view);
        if let (Some(last), Some((grain, _))) = (self.developed.key(), self.developed.value())
            && *last == key
            && (live || *grain == Grain::Exact)
        {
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

    /// Renders one more thumbnail, and returns whether there was one to render.
    pub fn thumbnail(&mut self, scene: &Scene) -> Result<bool, String> {
        let (Some(wanted), Some((size, base))) = (&scene.thumbnails, self.sizes()) else {
            self.thumbnails.forget();
            return Ok(false);
        };
        let geometry = &scene.geometry;
        let key = (self.patches.version(), wanted.clone(), *geometry);
        if self.thumbnails.find(&key).is_none() {
            self.painter.forget_thumbnails();
            self.thumbnails.keep(key, 0);
        }
        let Some(done) = self.thumbnails.value_mut() else {
            return Ok(false);
        };
        let Some((layer, edit)) = wanted.edits.get(*done) else {
            return Ok(false);
        };
        *done += 1;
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
        retouches: &[Retouch],
    ) -> Result<(), String> {
        let patches = self.store.patches(retouches)?;
        let layout = Layout::new(photo.source.size(), geometry);
        let extent = fit(layout.output, PREVIEW_EDGE);
        let matrix = preview_matrix(&layout, extent, photo.extent).floats();
        let gain = filled_gain(photo, &patches);
        let (pixels, gain) = (photo.pixels(&patches), gain.as_deref());
        let target = self.painter.page(layer);
        self.film
            .page(target, pixels, gain, photo.seed, edit, extent, matrix)
    }

    /// Fills a layer of the gallery.
    pub fn set_picture(&mut self, layer: u32, rgba: &[u8]) {
        self.painter.set_picture(self.film.queue(), layer, rgba);
    }

    /// Starts an export of the open photo at full size.
    pub fn export(
        &mut self,
        edit: Edit,
        geometry: &Geometry,
        retouches: &[Retouch],
    ) -> Result<Export, String> {
        self.retouch(retouches)?;
        let (size, base) = self.sizes().ok_or("No photo is open")?;
        let layout = Layout::new(size, geometry);
        let extent = fit(layout.output, PREVIEW_EDGE);
        let matrix = preview_matrix(&layout, extent, base).floats();
        let patches = self.patches.value().cloned().unwrap_or_default();
        self.film
            .export(edit, layout.output, extent, matrix, patches)
    }

    /// Resamples pixels for a model or a measurement, as RGB.
    pub fn read(&self, read: &Read) -> Result<Vec<u8>, String> {
        match read {
            Read::Photo {
                extent,
                rgba,
                region,
                retouches,
                size,
                matrix,
            } => {
                let pixels = Pixels {
                    extent: *extent,
                    rgba,
                    region: *region,
                    patches: &self.store.patches(retouches)?,
                };
                self.film.source(&pixels, *size, matrix.floats())
            }
            Read::Grain {
                film,
                seed,
                frame,
                rgba,
                area,
                outer,
                matrix,
            } => {
                let side = SIDE as u32;
                let tile = Tile {
                    pixels: Some(Pixels {
                        extent: [side; 2],
                        rgba,
                        region: [0, 0, side, side],
                        patches: &[],
                    }),
                    area: *area,
                    outer: *outer,
                    matrix: matrix.floats(),
                };
                self.film.residual(film, *frame, *seed, &tile)
            }
        }
    }

    /// Renders the `inner` part (left, top, right, bottom) of an export from the pixels around it.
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
                    patches: export.patches(),
                }),
                area: size(inner),
                outer: size(detail.key.area),
                matrix: detail.matrix.floats(),
            },
        )
    }

    /// Holds the GPU's top clock until it is lowered again.
    pub fn raise_clock(&self, raised: bool) {
        self.film.raise_clock(raised);
    }

    pub fn paint(&mut self, scene: &Scene, target: &wgpu::TextureView) {
        let mut encoder = self
            .film
            .device()
            .create_command_encoder(&Default::default());
        let film = &self.film;
        if let Some(mask) = &scene.mask
            && self.painter.set_mask(film.device(), film.queue(), mask)
        {
            self.resized += 1;
        }
        let glass = glass(scene);
        let moves = scene.page.is_some() || !scene.beside.is_empty();
        let key = (self.developed.version(), self.resized, glass);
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
        self.film.queue().submit([encoder.finish()]);
    }
}
