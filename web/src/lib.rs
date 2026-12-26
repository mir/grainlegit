//! The editor in a browser: the film and the edits of the app, for the controls of `page/`.
//!
//! A page cannot wait for the GPU, so what reads pixels back is asynchronous. No borrow of the
//! editor may last across an await, since the page goes on calling it meanwhile.
#![cfg(target_family = "wasm")]

mod controls;
mod editor;

use editor::Inner;
use grainlegit_app::export::{around, grain_metadata, tiles};
use grainlegit_app::photo::{DetailKey, load_detail};
use grainlegit_renderer::{Pixels, Reading, Tile, jpeg};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

type Failed = JsValue;

fn failed(error: impl ToString) -> Failed {
    js_sys::Error::new(&error.to_string()).into()
}

async fn rgb(reading: Reading) -> Result<Vec<u8>, Failed> {
    let (send, receive) = futures_channel::oneshot::channel();
    reading.when_ready(move |result| {
        let _ = send.send(result);
    });
    receive.await.map_err(failed)?.map_err(failed)?;
    reading.rgb().map_err(failed)
}

/// RGBA pixels for a canvas.
#[wasm_bindgen]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    rgba: Vec<u8>,
}

#[wasm_bindgen]
impl Picture {
    pub fn rgba(&self) -> js_sys::Uint8ClampedArray {
        js_sys::Uint8ClampedArray::from(&self.rgba[..])
    }
}

#[wasm_bindgen]
pub struct Editor(Rc<RefCell<Inner>>);

#[wasm_bindgen]
impl Editor {
    /// Opens the GPU for a canvas.
    pub async fn create(canvas: web_sys::HtmlCanvasElement) -> Result<Editor, Failed> {
        let inner = Inner::new(canvas).await.map_err(failed)?;
        Ok(Self(Rc::new(RefCell::new(inner))))
    }

    /// Opens a photo from its pixels, and from a smaller copy for the preview.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        &self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        small_width: u32,
        small_height: u32,
        small: Vec<u8>,
        seed: u32,
    ) -> Result<(), Failed> {
        self.0
            .borrow_mut()
            .open(
                [width, height],
                rgba,
                [small_width, small_height],
                &small,
                seed.into(),
            )
            .map_err(failed)
    }

    /// What there is to choose from, as JSON.
    pub fn menu() -> String {
        controls::menu().to_string()
    }

    /// The edit as the controls show it, as JSON.
    pub fn state(&self) -> String {
        let inner = self.0.borrow();
        controls::state(&inner).to_string()
    }

    pub fn choose(&self, kind: &str, index: u32) {
        controls::choose(&mut self.0.borrow_mut(), kind, index as usize);
    }

    /// A slider begins to move. Everything until [Self::finish] is one step to undo.
    pub fn begin(&self) {
        self.0.borrow_mut().state.begin();
    }

    /// Moves a slider to a place from 0 to 1.
    pub fn slide(&self, tool: &str, position: f32) {
        controls::slide(&mut self.0.borrow_mut(), tool, position);
    }

    pub fn finish(&self) {
        self.0.borrow_mut().state.finish();
    }

    pub fn reset(&self, tool: &str) {
        controls::reset(&mut self.0.borrow_mut(), tool);
    }

    /// Crops to a rectangle, in pixels of the whole turned photo.
    pub fn crop(&self, left: f64, top: f64, width: f64, height: f64) {
        self.0.borrow_mut().crop([left, top, width, height]);
    }

    /// Shows the whole photo to crop it, or its print.
    pub fn show_crop(&self, cropping: bool) {
        self.0.borrow_mut().cropping = cropping;
    }

    /// Draws the photo, with the pixel at `x` and `y` in the middle. Returns whether the grain is
    /// approximate, which only a `live` frame may have.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        width: u32,
        height: u32,
        x: f32,
        y: f32,
        scale: f32,
        compare: bool,
        live: bool,
    ) -> Result<bool, Failed> {
        self.0
            .borrow_mut()
            .render([width, height], [x, y], scale, compare, live)
            .map_err(failed)
    }

    /// Resolves once the GPU has done everything so far.
    pub fn settled(&self) -> js_sys::Promise {
        let (send, receive) = futures_channel::oneshot::channel();
        self.0
            .borrow()
            .film
            .queue()
            .on_submitted_work_done(move || {
                let _ = send.send(());
            });
        wasm_bindgen_futures::future_to_promise(async move {
            receive.await.map_err(failed)?;
            Ok(JsValue::UNDEFINED)
        })
    }

    /// A small picture of the photo with another choice.
    pub async fn thumbnail(&self, kind: String, index: u32) -> Result<Picture, Failed> {
        let (reading, [width, height]) = self
            .0
            .borrow()
            .start_thumbnail(&kind, index as usize)
            .map_err(failed)?;
        let rgb = rgb(reading).await?;
        let rgba = rgb
            .chunks_exact(3)
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect();
        Ok(Picture {
            width,
            height,
            rgba,
        })
    }

    /// Develops the photo in full size, as a JPEG. `progress` gets a share from 0 to 1.
    pub async fn export(&self, progress: js_sys::Function) -> Result<Vec<u8>, Failed> {
        let job = self.0.borrow().start_export().map_err(failed)?;
        let size @ [width, height] = job.size;
        let mut pixels = vec![0; width as usize * height as usize * 3];
        for inner in tiles(size) {
            let [left, top, right, bottom] = inner;
            let key = DetailKey {
                geometry: job.geometry,
                area: around(inner, job.picture, job.inset, job.padding),
            };
            let reading = {
                let detail = load_detail(&*job.source, key).map_err(failed)?;
                let span = |[l, t, r, b]: [u32; 4]| [l, t, r - l, b - t];
                let tile = Tile {
                    pixels: (!detail.rgba.is_empty()).then_some(Pixels {
                        extent: detail.extent,
                        rgba: &detail.rgba,
                        region: detail.region,
                    }),
                    area: span(inner),
                    outer: span(key.area),
                    matrix: detail.matrix.floats(),
                };
                let inner = self.0.borrow();
                inner.film.start_tile(&job.export, &tile).map_err(failed)?
            };
            let tile = rgb(reading).await?;
            let bytes = (right - left) as usize * 3;
            for (row, line) in tile.chunks_exact(bytes).enumerate() {
                let at = ((top as usize + row) * width as usize + left as usize) * 3;
                pixels[at..at + bytes].copy_from_slice(line);
            }
            if right == width {
                let share = f64::from(bottom) / f64::from(height);
                progress.call1(&JsValue::NULL, &share.into())?;
            }
        }
        let edge = job.picture[0].max(job.picture[1]);
        let xmp = grain_metadata(&job.edit, job.seed, edge);
        jpeg::encode_pixels(&pixels, width, height, xmp.as_deref()).map_err(failed)
    }
}
