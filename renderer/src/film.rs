//! A photo on the GPU: its preview, its thumbnails and its export.

use crate::edit::Edit;
use crate::gain::{Gain, StoredGain};
use crate::gpu::INTERRUPTED;
use crate::lens::LensLight;
use crate::memo::Memo;
use crate::patch::{Layer, Patch, Pixels};
use crate::pipeline::{Image, Pipeline};
use crate::present::{Photo, Presenter, View};
use std::path::Path;
use std::sync::Arc;

/// A part of an edited frame in full size, for [Film::tile].
pub struct Tile<'a> {
    /// Nothing where the frame reaches past the photo.
    pub pixels: Option<Pixels<'a>>,
    /// Left, top, width and height of the pixels to read.
    pub area: [u32; 4],
    /// The same for the pixels to develop, which reach further by [Edit::padding].
    pub outer: [u32; 4],
    /// From pixels of `outer` to `pixels`.
    pub matrix: [f32; 9],
}

/// What every tile of an export has in common.
pub struct Export {
    edit: Edit,
    size: [u32; 2],
    seed: u64,
    gain: Option<StoredGain>,
    light: Option<LensLight>,
    patches: Arc<Vec<Patch>>,
}

impl Export {
    /// What was removed from the photo, for the pixels of each [Tile].
    pub fn patches(&self) -> &[Patch] {
        &self.patches
    }
}

pub enum Developed {
    Exact(Option<wgpu::BindGroup>),
    /// The grain is approximate, so an exact render should follow once the edit settles.
    Live(Option<wgpu::BindGroup>),
    /// [crate::interrupt] stopped an exact render.
    Stopped,
}

/// A photo's preview.
struct Base {
    texture: wgpu::Texture,
    /// The part of the photo that it shows.
    region: [u32; 4],
    gain: Option<StoredGain>,
    seed: u64,
}

pub struct Film {
    pipeline: Pipeline,
    presenter: Presenter,
    base: Option<Base>,
    photo: Option<Photo>,
    stages: Vec<(&'static str, f64)>,
}

impl Film {
    /// Opens the GPU, with control over its clock where the driver has it. `format` is that of
    /// the target of [Self::draw], and `compiled` is the file for compiled shaders.
    pub fn new(
        adapter: &wgpu::Adapter,
        format: wgpu::TextureFormat,
        compiled: Option<&Path>,
    ) -> Result<Self, String> {
        let pipeline = Pipeline::new(adapter, compiled)?;
        let presenter = Presenter::new(&pipeline.gpu, format);
        Ok(Self {
            pipeline,
            presenter,
            base: None,
            photo: None,
            stages: Vec::new(),
        })
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.pipeline.gpu.device
    }

    /// For the pipelines of the app.
    pub fn cache(&self) -> Option<&wgpu::PipelineCache> {
        self.pipeline.gpu.cache()
    }

    /// Keeps the shaders compiled so far for the next launch.
    pub fn save_compiled(&self) -> std::io::Result<()> {
        self.pipeline.gpu.save_compiled()
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.pipeline.gpu.queue
    }

    /// Uploads an oriented sRGB photo, which [Self::frame] then crops.
    pub fn open(&mut self, pixels: Pixels, gain: Option<&Gain>, seed: u64) -> Result<(), String> {
        self.photo = None;
        self.base = Some(self.base(&pixels, gain, seed)?);
        Ok(())
    }

    fn base(&self, pixels: &Pixels, gain: Option<&Gain>, seed: u64) -> Result<Base, String> {
        let [.., width, height] = pixels.region;
        let gain = gain
            .map(|gain| StoredGain::new(&self.pipeline.gpu, gain, [width, height]))
            .transpose()?;
        Ok(Base {
            texture: self.upload(pixels)?,
            region: pixels.region,
            gain,
            seed,
        })
    }

    /// Uploads pixels and draws their patches.
    fn upload(&self, pixels: &Pixels) -> Result<wgpu::Texture, String> {
        let gpu = &self.pipeline.gpu;
        let texture = gpu.upload_texture(pixels.extent, pixels.extent[0] * 4, pixels.rgba)?;
        let scale = pixels.scale();
        let [left, top, right, bottom] = pixels.region;
        let grid = [left as f32, top as f32, 1.0 / scale[0], 1.0 / scale[1]];
        let layer = |layer: &Layer| {
            self.pipeline.retouch_layer(layer.name.clone(), || {
                gpu.upload_texture(layer.extent, layer.extent[0] * 4, &layer.rgba)
            })
        };
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        for patch in pixels.patches {
            let [l, t, r, b] = patch.bounds;
            if l >= right || t >= bottom || r <= left || b <= top {
                continue;
            }
            let fill = layer(&patch.fill)?;
            // Seen smaller than this, the detail would only flicker.
            let shown =
                |detail: &&Arc<Layer>| scale[0] * (r - l) as f32 >= 0.5 * detail.extent[0] as f32;
            let detail = patch.detail.as_ref().filter(shown);
            let detail = detail.map(|detail| layer(detail)).transpose()?;
            let seen = patch.seen(pixels, &fill, detail.as_ref());
            self.pipeline
                .source
                .composite(gpu, &mut encoder, &texture, grid, seen)?;
        }
        gpu.queue.submit([encoder.finish()]);
        Ok(texture)
    }

    /// Resamples pixels with their patches, as RGB.
    pub fn source(
        &self,
        pixels: &Pixels,
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<Vec<u8>, String> {
        let base = Some(self.upload(pixels)?);
        let mut encoder = self
            .pipeline
            .gpu
            .device
            .create_command_encoder(&Default::default());
        let gpu = &self.pipeline.gpu;
        let texture = self
            .pipeline
            .source
            .warp(gpu, &mut encoder, base, extent, matrix, false)?;
        gpu.read_rgb_texture(encoder, &texture, [0, 0, extent[0], extent[1]])
    }

    /// The offset-128 difference that the grain of `edit` makes to a tile of a frame of this
    /// size. Pixels past the edge repeat it.
    pub fn residual(
        &self,
        edit: &Edit,
        size: [u32; 2],
        seed: u64,
        tile: &Tile,
    ) -> Result<Vec<u8>, String> {
        let base = self.upload(tile.pixels.as_ref().ok_or("No pixels")?)?;
        let [outer_left, outer_top, width, height] = tile.outer;
        let (gpu, matrix) = (&self.pipeline.gpu, tile.matrix);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let extent = [width, height];
        let texture =
            self.pipeline
                .source
                .warp(gpu, &mut encoder, Some(base), extent, matrix, true)?;
        gpu.queue.submit([encoder.finish()]);
        let mut image = self.pipeline.image(texture, [outer_left, outer_top]);
        let [left, top, width, height] = tile.area;
        let area = [left - outer_left, top - outer_top, width, height];
        self.pipeline
            .read_grain_residual(&mut image, edit, size, seed, area)
    }

    fn warp(
        &self,
        base: &Base,
        extent: [u32; 2],
        matrix: [f32; 9],
        origin: [u32; 2],
    ) -> Result<Image, String> {
        let mut encoder = self
            .pipeline
            .gpu
            .device
            .create_command_encoder(&Default::default());
        let texture = self.pipeline.source.warp(
            &self.pipeline.gpu,
            &mut encoder,
            Some(base.texture.clone()),
            extent,
            matrix,
            false,
        )?;
        self.pipeline.gpu.queue.submit([encoder.finish()]);
        let mut image = self.pipeline.image(texture, origin);
        image.interactive = true;
        if let Some(gain) = &base.gain {
            let size = [base.texture.width(), base.texture.height()];
            image.gain = Some(gain.place(matrix, size, base.region)?);
        }
        Ok(image)
    }

    /// Prepares the edited frame, `size` pixels large, from the open photo. The preview has
    /// `extent` pixels, which `matrix` maps to those given to [Self::open].
    pub fn frame(
        &mut self,
        size: [u32; 2],
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<(), String> {
        self.photo = None;
        let base = self.base.as_ref().ok_or("No photo is open")?;
        self.photo = Some(Photo {
            size,
            seed: base.seed,
            fit: self.warp(base, extent, matrix, [0, 0])?,
            detail: None,
            lens_light: Memo::default(),
        });
        Ok(())
    }

    /// Adds the part of the frame at `origin` in full size, for a view at that size.
    pub fn detail(
        &mut self,
        pixels: Pixels,
        origin: [u32; 2],
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<(), String> {
        if let Some(photo) = &mut self.photo {
            photo.detail = None;
        }
        let gain = self.base.as_ref().and_then(|base| base.gain.clone());
        let base = Base {
            texture: self.upload(&pixels)?,
            region: pixels.region,
            gain,
            seed: 0,
        };
        let image = self.warp(&base, extent, matrix, origin)?;
        if let Some(photo) = &mut self.photo {
            photo.detail = Some(image);
        }
        Ok(())
    }

    /// Renders the whole frame with another edit into the corner of `target`. `matrix` is as for
    /// [Self::frame].
    pub fn thumbnail(
        &self,
        target: wgpu::TexelCopyTextureInfo,
        edit: &Edit,
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<(), String> {
        self.whole(
            target,
            self.base.as_ref().ok_or("No photo is open")?,
            edit,
            extent,
            matrix,
        )
    }

    /// Renders a photo that is not open like [Self::frame] and [Self::develop] would.
    #[allow(clippy::too_many_arguments)]
    pub fn page(
        &self,
        target: wgpu::TexelCopyTextureInfo,
        pixels: Pixels,
        gain: Option<&Gain>,
        seed: u64,
        edit: &Edit,
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<(), String> {
        let base = self.base(&pixels, gain, seed)?;
        self.whole(target, &base, edit, extent, matrix)
    }

    fn whole(
        &self,
        target: wgpu::TexelCopyTextureInfo,
        base: &Base,
        edit: &Edit,
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<(), String> {
        let mut image = self.warp(base, extent, matrix, [0, 0])?;
        let light = self.light(&image, edit);
        self.pipeline
            .render_to(target, &mut image, edit, extent, base.seed, light.as_ref())
    }

    fn light(&self, frame: &Image, edit: &Edit) -> Option<LensLight> {
        edit.needs_light().then(|| {
            let mut encoder = self
                .pipeline
                .gpu
                .device
                .create_command_encoder(&Default::default());
            let light = self.pipeline.prepare_lens_light(
                &mut encoder,
                frame,
                &edit.adjust,
                edit.film.film_model,
            );
            self.pipeline.gpu.queue.submit([encoder.finish()]);
            light
        })
    }

    /// Starts an export of the open photo, with the arguments of [Self::frame]. Another photo may
    /// open before it ends. `patches` are those that it opened with.
    pub fn export(
        &self,
        edit: Edit,
        size: [u32; 2],
        extent: [u32; 2],
        matrix: [f32; 9],
        patches: Arc<Vec<Patch>>,
    ) -> Result<Export, String> {
        let base = self.base.as_ref().ok_or("No photo is open")?;
        Ok(Export {
            edit,
            size,
            seed: base.seed,
            gain: base.gain.clone(),
            light: self.light(&self.warp(base, extent, matrix, [0, 0])?, &edit),
            patches,
        })
    }

    /// Renders a part of an export as RGB pixels.
    pub fn tile(&self, export: &Export, tile: &Tile) -> Result<Vec<u8>, String> {
        let base = tile
            .pixels
            .as_ref()
            .map(|pixels| self.upload(pixels))
            .transpose()?;
        let mut encoder = self
            .pipeline
            .gpu
            .device
            .create_command_encoder(&Default::default());
        let [outer_left, outer_top, outer_width, outer_height] = tile.outer;
        let texture = self.pipeline.source.warp(
            &self.pipeline.gpu,
            &mut encoder,
            base,
            [outer_width, outer_height],
            tile.matrix,
            false,
        )?;
        self.pipeline.gpu.queue.submit([encoder.finish()]);
        let mut image = self.pipeline.image(texture, [outer_left, outer_top]);
        if let (Some(gain), Some(pixels)) = (&export.gain, &tile.pixels) {
            image.gain = Some(gain.place(tile.matrix, pixels.extent, pixels.region)?);
        }
        let [left, top, width, height] = tile.area;
        self.pipeline.read_rgb(
            &mut image,
            &export.edit,
            export.size,
            export.seed,
            [left - outer_left, top - outer_top, width, height],
            export.light.as_ref(),
        )
    }

    /// Develops the photo and waits for the GPU. A live render follows a moving slider.
    pub fn develop(&mut self, edit: Edit, view: &View, live: bool) -> Result<Developed, String> {
        let mut encoder =
            self.pipeline
                .gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("film"),
                });
        if let Some(timer) = self.pipeline.gpu.timer() {
            timer.begin(&mut encoder);
        }
        self.pipeline.gpu.interruptible.set(!live);
        let prepared = self.presenter.prepare(
            &self.pipeline,
            &mut encoder,
            self.photo.as_mut(),
            &edit,
            view,
            live,
        );
        self.pipeline.gpu.interruptible.set(false);
        let prepared = match prepared {
            Err(error) if error == INTERRUPTED => return Ok(Developed::Stopped),
            prepared => prepared?,
        };
        if let Some(timer) = self.pipeline.gpu.timer() {
            timer.end(&mut encoder);
        }
        self.pipeline.gpu.finish(encoder)?;
        if let Some(timer) = self.pipeline.gpu.timer() {
            self.stages = timer.read(self.device());
        }
        Ok(if prepared.live {
            Developed::Live(prepared.bindings)
        } else {
            Developed::Exact(prepared.bindings)
        })
    }

    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        photo: Option<&wgpu::BindGroup>,
    ) {
        self.presenter.draw(encoder, target, photo);
    }

    /// Holds the GPU's top clock while a slider moves, where the GPU supports it.
    pub fn raise_clock(&self, raised: bool) {
        self.pipeline.gpu.raise_clock(raised);
    }

    /// Measures the stages of each render from now on, if the GPU can.
    pub fn measure(&self, measures: bool) {
        self.pipeline.gpu.timed.set(measures);
    }

    /// Milliseconds that the GPU worked on each stage of the last render of [Self::develop].
    pub fn stages(&self) -> &[(&'static str, f64)] {
        &self.stages
    }

    pub fn has_clock(&self) -> bool {
        self.pipeline.gpu.has_clock()
    }
}
