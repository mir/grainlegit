//! A photo on the GPU: its preview, its thumbnails and its export.

use crate::edit::{Adjust, Edit, Lens};
use crate::gain::{Gain, StoredGain};
use crate::gpu::{INTERRUPTED, SUBMIT_FAILED, Submission};
use crate::lens::LensLight;
use crate::memo::{Memo, Recent};
use crate::pipeline::{Image, Pipeline};
use crate::present::{Photo, Presenter, View};
use crate::trace::Passes;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

/// The even tone that a close-up prints: pale enough for the sheet to show, and dark enough for the
/// dye on it. And that of its darker part, if it has one.
const PALE: u8 = 178;
const DARK: u8 = 40;

/// A sheet, and the place in its middle that close-ups show, in millimetres. It has slubs, pills and
/// scars nearby, which most places don't.
const CLOSE_UP_SEED: u64 = 457;
const CLOSE_UP: [f64; 2] = [68.0, 121.0];

/// The print whose lower right corner explains a border. It has a tear and a rubbed place there.
pub(crate) const CORNER_SEED: u64 = 1410;
/// Longest side of the prints that borders and folds are shown on, and what a pixel of them has, in
/// millimetres. A corner fits the widest border, and a crease the thickest fold.
pub(crate) const MOUNT_SIZE: f64 = 254.0;
pub(crate) const CORNER_PITCH: f64 = 0.12;
const CREASE_PITCH: f64 = 0.08;
const TEAR_PITCH: f64 = 0.16;
/// Wrinkles are wide, so this shows about half of the print.
const WRINKLE_PITCH: f64 = 0.3;

/// What a close-up shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Subject {
    /// A piece of the sheet with an even tone, or with a dark part that shows what happens to
    /// outlines. A pixel has `pitch` millimetres of the sheet.
    Sheet { pitch: f64, outline: bool },
    /// A corner of the print, with its border and what it lies on.
    Corner,
    /// The side of the print where its first big tear is.
    Tear,
    /// The middle of the print, where it is folded.
    Crease,
    /// A large piece of the print, for its soft wrinkles.
    Wrinkles,
    /// A piece of the print with what lies on it.
    Dust,
    /// The same piece of a picture on prints of any size.
    Print,
    /// Grey steps from black to white.
    Greys,
    /// The same over ordinary colours.
    Colours,
    /// Three greys, enlarged until their grain shows.
    Grain,
    /// Lines and an outline.
    Lines,
    /// A whole frame with an evenly lit wall of tiles.
    Wall,
    /// The same with strong colours and pale joints.
    Mosaic,
    /// A whole frame with lamps in the dark.
    Lamps,
    /// A whole frame with a bright window in a dark room.
    Window,
}

/// A small picture that explains what a control does to an edit.
#[derive(Clone, Debug, PartialEq)]
pub struct CloseUp {
    pub edit: Edit,
    pub subject: Subject,
}

/// Skin, leaves, sky, brick, sand and a violet.
const COLOURS: [[u8; 3]; 6] = [
    [214, 164, 138],
    [96, 128, 62],
    [104, 152, 200],
    [178, 66, 48],
    [222, 188, 96],
    [122, 84, 146],
];
/// Pixels on the longer side of the frames that charts are pieces of. Grain needs a large one.
const CHART_FRAME: u32 = 1600;
const PRINT_FRAME: u32 = 4000;
const GRAIN_FRAME: u32 = 14000;

impl Subject {
    /// Whether it is a frame, and not a piece of one.
    fn whole(self) -> bool {
        matches!(self, Self::Wall | Self::Mosaic | Self::Lamps | Self::Window)
    }

    fn colour(self, [x, y]: [u32; 2], [width, height]: [u32; 2]) -> [u8; 3] {
        let step = |count: u32| x * count / width;
        let grey = |tone: u32| [tone as u8; 3];
        match self {
            Self::Sheet { outline, .. } => {
                let dark = outline && 3 * x + y < 2 * width;
                [if dark { DARK } else { PALE }; 3]
            }
            // No outline, which would look like one more.
            Self::Wrinkles => [PALE; 3],
            Self::Print | Self::Corner | Self::Tear | Self::Crease | Self::Dust => {
                [if 3 * x + 2 * y < 2 * width {
                    DARK
                } else {
                    PALE
                }; 3]
            }
            Self::Colours if 2 * y >= height => COLOURS[step(6) as usize],
            Self::Greys | Self::Colours => grey(8 + step(7) * 40),
            Self::Grain => grey(60 + step(3) * 65),
            Self::Lines => {
                // Finer from left to right, and a slanted outline under them.
                let line = 8 - step(4) * 2;
                let dark = if 2 * y < height {
                    x / line.max(1) % 2 == 0
                } else {
                    (x + y) / 40 % 2 == 0
                };
                grey(if dark { 70 } else { 185 })
            }
            Self::Wall => {
                let tile = height / 6;
                if x % tile < 2 || y % tile < 2 {
                    return grey(70);
                }
                match (x / tile * 5 + y / tile * 3) % 7 {
                    2 => [196, 150, 126],
                    5 => [132, 158, 178],
                    _ => grey(176),
                }
            }
            Self::Mosaic => {
                let tile = height / 8;
                if x % tile < 3 || y % tile < 3 {
                    return grey(236);
                }
                COLOURS[((x / tile + y / tile * 2) % 6) as usize]
            }
            Self::Window => {
                let [across, down] = [100 * x / width, 100 * y / height];
                let bar = (34..36).contains(&across) || (48..52).contains(&down);
                if (6..64).contains(&across) && (12..88).contains(&down) && !bar {
                    [252, 252, 250]
                } else {
                    grey(if across / 6 % 2 == 0 { 10 } else { 50 })
                }
            }
            Self::Lamps => {
                let near = |[a, b]: [f32; 2], radius: f32| {
                    let [dx, dy] = [x as f32 - a * width as f32, y as f32 - b * height as f32];
                    dx.hypot(dy) < radius * height as f32
                };
                if near([0.1, 0.62], 0.08) || near([0.2, 0.8], 0.08) {
                    [255, 252, 244]
                } else if 6 * y > 5 * height {
                    [84, 72, 64]
                } else {
                    [36, 42, 54]
                }
            }
        }
    }

    /// The edit without what would hide the point.
    fn edit(self, edit: &Edit) -> Edit {
        let mut own = *edit;
        if self != Self::Wrinkles {
            // They would shade what the others explain.
            own.film.print.making.wrinkles = 0.0;
        }
        let edit = &own.clone();
        let film = &mut own.film;
        let quiet = film.clouds.grain.min(1e-4);
        match self {
            Self::Sheet { .. } => return edit.swatch(),
            Self::Wrinkles => {
                own = edit.swatch();
                own.film.print.paper_texture = edit.film.print.paper_texture;
                own.film.print.paper_size = MOUNT_SIZE;
                return own;
            }
            Self::Dust => {
                own = edit.swatch();
                own.film.print.paper_texture = edit.film.print.paper_texture;
                own.film.print.paper_size = MOUNT_SIZE;
                own.mount.lit = edit.mount.lit;
                own.mount.dust = edit.mount.dust;
                return own;
            }
            Self::Corner | Self::Tear | Self::Crease => {
                own = edit.swatch();
                own.film.print.paper_texture = edit.film.print.paper_texture;
                own.film.print.paper_size = MOUNT_SIZE;
                own.mount = edit.mount;
                // What years do is all over the photo, and would hide the point here.
                own.mount.aging = 0;
                // The corner was chosen for its marks, which are only there without another turn.
                own.mount.handled = 0;
                if self != Self::Crease {
                    // Without a border, it still shows where the print would end.
                    own.mount.border = own.mount.border.max(0.01);
                    own.mount.folds = 0;
                    if self == Self::Corner {
                        own.mount.tears = 0;
                    }
                } else {
                    own.mount.border = 0.0;
                    own.mount.folded = 0;
                    // A diagonal fold mostly misses the middle, and wears like any other.
                    own.mount.folds = if edit.mount.folds == 2 { 2 } else { 1 };
                }
                return own;
            }
            Self::Grain => own.adjust = Adjust::default(),
            Self::Print => film.clouds.grain = quiet,
            _ => {
                film.clouds.grain = quiet;
                film.print.paper_texture = 0.0;
                film.print.paper_grain = 0.0;
            }
        }
        if !self.whole() {
            own.lens = Lens::default();
        }
        if self == Self::Grain {
            own.film.print.paper_texture = 0.0;
        }
        own
    }
}

/// RGBA pixels of a photo.
#[derive(Clone, Copy)]
pub struct Pixels<'a> {
    pub extent: [u32; 2],
    pub rgba: &'a [u8],
    /// The part of the photo that they show: left, top, right and bottom.
    pub region: [u32; 4],
}

/// A part of an edited frame in full size, for [Film::tile].
pub struct Tile<'a> {
    /// Nothing where the frame reaches past the photo.
    pub pixels: Option<Pixels<'a>>,
    /// Left, top, width and height of the pixels to read, in the frame with its border; see
    /// [Edit::framed].
    pub area: [u32; 4],
    /// The same for the pixels to develop, in the frame without its border. They reach further by
    /// [Edit::padding].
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
    /// The pictures of the last charts, before their edit.
    charts: RefCell<Recent<(Subject, [u32; 2], [u32; 2]), Image, 3>>,
    /// Charts that the GPU gets together with the next live frame. Each submission to an idle GPU
    /// takes a while to start.
    recorded: Option<wgpu::CommandEncoder>,
    /// The last live frame, which the GPU may still work on.
    ahead: Option<Submission>,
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
            charts: RefCell::default(),
            recorded: None,
            ahead: None,
        })
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.pipeline.gpu.device
    }

    /// For the pipelines of the app.
    pub fn cache(&self) -> Option<&wgpu::PipelineCache> {
        self.pipeline.gpu.cache()
    }

    /// Keeps the shaders compiled so far for the next launch, and compiles the rest on another
    /// thread. Does nothing without a file for them.
    pub fn finish_compiling(&self) {
        let compiler = &self.pipeline.gpu.compiler;
        if compiler.cache().is_some() {
            // Without the file, the next launch only takes longer.
            let _ = compiler.save();
            self.pipeline.printer.compile_ahead(compiler.clone());
        }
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

    fn upload(&self, pixels: &Pixels) -> Result<wgpu::Texture, String> {
        let stride = pixels.extent[0] * 4;
        self.pipeline
            .gpu
            .upload_texture(pixels.extent, stride, pixels.rgba)
    }

    /// Resamples pixels, as RGB.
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
            .warp(gpu, &mut encoder, base, extent, matrix)?;
        gpu.read_rgb_texture(encoder, &texture, [0, 0, extent[0], extent[1]])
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
        )?;
        self.pipeline.gpu.submit(encoder);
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
        let mut fit = self.warp(base, extent, matrix, [0, 0])?;
        fit.roomy = true;
        self.photo = Some(Photo {
            size,
            seed: base.seed,
            fit,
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

    fn encoder(&self) -> wgpu::CommandEncoder {
        self.device().create_command_encoder(&Default::default())
    }

    /// Records a close-up like [Self::close_up], for [Self::develop] or [Self::send].
    pub fn chart(
        &mut self,
        target: wgpu::TexelCopyTextureInfo,
        close_up: &CloseUp,
        extent: [u32; 2],
    ) -> Result<(), String> {
        let mut encoder = self.recorded.take().unwrap_or_else(|| self.encoder());
        self.pipeline.gpu.whole.set(true);
        let result = self.record_close_up(&mut encoder, target, close_up, extent);
        self.pipeline.gpu.whole.set(false);
        self.recorded = Some(encoder);
        result
    }

    /// Hands recorded charts to the GPU, if no frame follows that would.
    pub fn send(&mut self) {
        if let Some(encoder) = self.recorded.take() {
            self.pipeline.gpu.submit(encoder);
        }
    }

    /// Waits until the GPU has done all live frames, and returns whether there were any.
    pub fn settle(&mut self) -> Result<bool, String> {
        let Some(ahead) = self.ahead.take() else {
            return Ok(false);
        };
        self.pipeline.gpu.wait(ahead)?;
        Ok(true)
    }

    /// Renders a close-up with `extent` pixels, and waits for the GPU.
    pub fn close_up(
        &self,
        target: wgpu::TexelCopyTextureInfo,
        close_up: &CloseUp,
        extent: [u32; 2],
    ) -> Result<(), String> {
        let mut encoder = self.encoder();
        self.record_close_up(&mut encoder, target, close_up, extent)?;
        self.pipeline.gpu.finish(encoder)
    }

    fn record_close_up(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: wgpu::TexelCopyTextureInfo,
        close_up: &CloseUp,
        extent: [u32; 2],
    ) -> Result<(), String> {
        let subject = close_up.subject;
        let mut edit = subject.edit(&close_up.edit);
        if !matches!(
            subject,
            Subject::Corner | Subject::Tear | Subject::Crease | Subject::Dust
        ) {
            edit = edit.unmounted();
        }
        let whole = subject.whole();
        let mut extent = extent;
        let mut seed = CLOSE_UP_SEED;
        let (frame, origin) = match subject {
            Subject::Sheet { pitch, .. } => {
                let frame = (edit.film.print.paper_size / pitch).round() as u32;
                let frame = frame.max(extent[0]).max(extent[1]);
                let place = |axis: usize| {
                    let middle = (CLOSE_UP[axis] / pitch).round() as u32;
                    let first = middle.saturating_sub(extent[axis] / 2);
                    first.min(frame - extent[axis])
                };
                ([frame; 2], [place(0), place(1)])
            }
            Subject::Corner => {
                let frame = [(MOUNT_SIZE / CORNER_PITCH).round() as u32; 2];
                // The picture gets what the widest border leaves, so it stays in its place.
                let room = edit.room(frame);
                extent = extent.map(|side| side.saturating_sub(room).max(1));
                seed = CORNER_SEED;
                (frame, [0, 1].map(|axis| frame[axis] - extent[axis]))
            }
            Subject::Tear => {
                let frame = (MOUNT_SIZE / TEAR_PITCH).round() as u32;
                let room = edit.room([frame; 2]);
                // Without a tear, the middle of the right side.
                let (side, along) = edit
                    .first_tear(MOUNT_SIZE, seed)
                    .unwrap_or((2, MOUNT_SIZE / 2.0));
                let across = side % 2;
                let along = (along / TEAR_PITCH) as u32;
                let middle = along.saturating_sub(extent[1 - across] / 2);
                extent[across] = extent[across].saturating_sub(room).max(1);
                let mut origin = [0; 2];
                // Only this side of the frame is in it.
                origin[1 - across] = middle.clamp(1, frame - extent[1 - across] - 1);
                origin[across] = if side < 2 { 0 } else { frame - extent[across] };
                ([frame; 2], origin)
            }
            Subject::Crease => {
                let frame = (MOUNT_SIZE / CREASE_PITCH).round() as u32;
                ([frame; 2], extent.map(|side| (frame - side) / 2))
            }
            Subject::Dust => {
                let frame = (MOUNT_SIZE / CORNER_PITCH).round() as u32;
                ([frame; 2], extent.map(|side| (frame - side) / 2))
            }
            Subject::Wrinkles => {
                let frame = (MOUNT_SIZE / WRINKLE_PITCH).round() as u32;
                let frame = frame.max(extent[0]).max(extent[1]);
                ([frame; 2], extent.map(|side| (frame - side) / 2))
            }
            _ if whole => (extent, [0, 0]),
            _ => {
                let frame = match subject {
                    Subject::Grain => GRAIN_FRAME,
                    Subject::Print => PRINT_FRAME,
                    _ => CHART_FRAME,
                };
                ([frame; 2], extent.map(|side| (frame - side) / 2))
            }
        };
        let mut charts = self.charts.borrow_mut();
        let image = charts.get_or_make((subject, extent, origin), || {
            let mut image = self.pipeline.image(self.picture(subject, extent)?, origin);
            image.roomy = matches!(subject, Subject::Corner | Subject::Tear);
            Ok::<_, String>(image)
        })?;
        let light = whole.then(|| self.light(encoder, image, &edit)).flatten();
        let light = light.as_ref();
        self.pipeline
            .render_to(encoder, target, image, &edit, frame, seed, light)
    }

    /// Draws what a close-up shows.
    fn picture(&self, subject: Subject, extent: [u32; 2]) -> Result<wgpu::Texture, String> {
        let [width, height] = extent;
        let drawing = crate::trace::span("draw chart");
        let rgba: Vec<u8> = (0..width * height)
            .flat_map(|i| {
                let [r, g, b] = subject.colour([i % width, i / width], extent);
                [r, g, b, 255]
            })
            .collect();
        drop(drawing);
        self.upload(&Pixels {
            extent,
            rgba: &rgba,
            region: [0, 0, width, height],
        })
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
        let mut encoder = self.encoder();
        let light = self.light(&mut encoder, &image, edit);
        let (seed, light) = (base.seed, light.as_ref());
        self.pipeline
            .render_to(&mut encoder, target, &mut image, edit, extent, seed, light)?;
        self.pipeline.gpu.finish(encoder)
    }

    fn light(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &Image,
        edit: &Edit,
    ) -> Option<LensLight> {
        edit.needs_light().then(|| {
            self.pipeline
                .prepare_lens_light(encoder, frame, &edit.adjust)
        })
    }

    /// Starts an export of the open photo, with the arguments of [Self::frame]. Another photo may
    /// open before it ends.
    pub fn export(
        &self,
        edit: Edit,
        size: [u32; 2],
        extent: [u32; 2],
        matrix: [f32; 9],
    ) -> Result<Export, String> {
        let base = self.base.as_ref().ok_or("No photo is open")?;
        let frame = self.warp(base, extent, matrix, [0, 0])?;
        let mut encoder = self.encoder();
        let light = self.light(&mut encoder, &frame, &edit);
        self.pipeline.gpu.submit(encoder);
        Ok(Export {
            edit,
            size,
            seed: base.seed,
            gain: base.gain.clone(),
            light,
        })
    }

    /// Renders a part of an export as RGBA pixels, whose colours are not multiplied with alpha.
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
        )?;
        self.pipeline.gpu.submit(encoder);
        let mut image = self.pipeline.image(texture, [outer_left, outer_top]);
        if let (Some(gain), Some(pixels)) = (&export.gain, &tile.pixels) {
            image.gain = Some(gain.place(tile.matrix, pixels.extent, pixels.region)?);
        }
        let [left, top, width, height] = tile.area;
        let inset = export.edit.inset(export.size) as i32;
        let extent = [outer_width, outer_height];
        let corner = export
            .edit
            .region(image.origin, extent, export.size, image.roomy)
            .map_or(image.origin.map(|v| v as i32), |region| region.origin);
        let [left, top] = [(left, 0), (top, 1)].map(|(at, i)| at as i32 - inset - corner[i]);
        self.pipeline.read_rgba(
            &mut image,
            &export.edit,
            export.size,
            export.seed,
            [left as u32, top as u32, width, height],
            export.light.as_ref(),
        )
    }

    /// Develops the photo. A live render follows a moving slider: it waits only for the one before
    /// it, so that the CPU can prepare a frame while the GPU works on another. After an exact one
    /// the GPU is done.
    pub fn develop(&mut self, edit: Edit, view: &View, live: bool) -> Result<Developed, String> {
        if !live {
            // An exact render may stop and drop what it recorded.
            self.send();
        }
        let mut encoder = self.recorded.take().unwrap_or_else(|| self.encoder());
        if let Some(timer) = self.pipeline.gpu.timer() {
            timer.begin(&mut encoder);
        }
        self.pipeline.gpu.interruptible.set(!live);
        let recording = crate::trace::span("record film");
        let prepared = self.presenter.prepare(
            &self.pipeline,
            &mut encoder,
            self.photo.as_mut(),
            &edit,
            view,
            live,
        );
        drop(recording);
        self.pipeline.gpu.interruptible.set(false);
        let prepared = match prepared {
            Err(error) if error == INTERRUPTED => {
                self.pipeline.gpu.passes.abandon();
                return Ok(Developed::Stopped);
            }
            Err(error) => {
                // It may have a chart, which would not come again.
                self.pipeline.gpu.submit(encoder);
                return Err(error);
            }
            Ok(prepared) => prepared,
        };
        if let Some(timer) = self.pipeline.gpu.timer() {
            timer.end(&mut encoder);
        }
        let gpu = &self.pipeline.gpu;
        // The times of a frame can only be read once it is done.
        if live && gpu.timer().is_none() {
            let before = self.ahead.take();
            before.map_or(Ok(()), |before| gpu.wait(before))?;
            self.ahead = Some(gpu.submit(encoder).ok_or(SUBMIT_FAILED)?);
            gpu.passes.collect_if_full();
        } else {
            gpu.finish(encoder)?;
            self.ahead = None;
        }
        if let Some(timer) = gpu.timer() {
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
        let marks = self.passes().pass("present photo", || 0);
        self.presenter.draw(encoder, target, photo, marks.as_ref());
    }

    /// Hands work of the app to the GPU.
    pub fn submit(&self, encoder: wgpu::CommandEncoder) {
        self.pipeline.gpu.submit(encoder);
    }

    /// Runs the captured pass alone; see [crate::tune].
    #[cfg(feature = "tune")]
    pub fn replay(&self, count: u32) -> Result<(), String> {
        self.pipeline.gpu.replay(count)
    }

    /// Times the passes of the app.
    pub fn passes(&self) -> &Rc<Passes> {
        &self.pipeline.gpu.passes
    }

    /// Every render raises the GPU's clock. This lowers it again, once no other follows soon.
    pub fn lower_clock(&self) {
        self.pipeline.gpu.raise_clock(false);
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
