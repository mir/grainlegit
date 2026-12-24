//! The editor's controls: lays them out as a scene, and turns touches into edits.

use crate::canvas::*;
use crate::edit::{Edit, FORMATS, NEUTRAL_CURVE, Tool, stock_name};
use crate::gallery::{Gallery, Tab};
use crate::geometry::{Geometry, Layout, RATIOS};
use crate::haptics::{Haptic, Stops, cross_lines};
use crate::icons::{Icon, cubic};
use crate::motion::{Scroll, Spring};
use crate::painter::THUMBNAIL_EDGE;
use crate::photo::{PREVIEW_EDGE, fit};
use crate::retouch::Retouch;
use crate::scene::{Color, Item, Paint, Rect, Scene, Thumbnails};
use crate::selection::Segmentation;
use crate::state::{Brush, Erase, Mode, Panel, Sample, Sheet, State, Work};
use grainlegit::{FILM_MODEL, negative_stocks};
use grainlegit_renderer::embed::View;

const ADJUST: [Tool; 14] = [
    Tool::Exposure,
    Tool::Brightness,
    Tool::Highlights,
    Tool::Shadows,
    Tool::Contrast,
    Tool::Whites,
    Tool::Blacks,
    Tool::Curves,
    Tool::Vibrance,
    Tool::WhiteBalance,
    Tool::Temperature,
    Tool::Tint,
    Tool::Saturation,
    Tool::Sharpen,
];
const FILM: [Tool; 12] = [
    Tool::CameraExposure,
    Tool::Grain,
    Tool::GrainSize,
    Tool::GrainStrength,
    Tool::GrainTone,
    Tool::GrainColour,
    Tool::GrainLoad,
    Tool::CoarseFraction,
    Tool::RedCloudSize,
    Tool::GreenCloudSize,
    Tool::BlueCloudSize,
    Tool::Development,
];
const LENS: [Tool; 8] = [
    Tool::LensAperture,
    Tool::LensVignette,
    Tool::LensGlow,
    Tool::LensHaze,
    Tool::LensSoftness,
    Tool::LensWarmth,
    Tool::LensSaturation,
    Tool::LensGhosts,
];

const CHANNELS: [(&str, Color); 4] = [
    ("RGB", ACCENT),
    ("Red", [0.94, 0.60, 0.60, 1.0]),
    ("Green", [0.64, 0.85, 0.63, 1.0]),
    ("Blue", [0.64, 0.75, 0.96, 1.0]),
];

/// How far a finger moves before a touch is no longer a tap, in dp.
const SLOP: f32 = 8.0;
const DOUBLE_TAP: f64 = 0.3;
const LONG_PRESS: f64 = 0.4;
/// Shorter work shows nothing, as it would only flicker.
const WORK_SHOWS: f64 = 0.14;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down,
    Move,
    Up,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Undo,
    Redo,
    Cancel,
    Apply,
    Panel(Panel),
    Tool(Tool),
    Erase,
    Brush(Brush),
    /// Shows or hides the detail or grain of the last removal, to compare.
    RemovalDetail,
    RemovalGrain,
    ClearSelection,
    Remove,
    Download,
    CancelDownload,
    Crop,
    AutoGrain,
    StockMix,
    UpdateModel,
    Show(Sheet),
    CloseSheet,
    Stock(usize),
    Format(usize),
    Ratio(usize),
    CropTool(Tool),
    Turn,
    FlipX,
    FlipY,
    Constrain,
    ResetCrop,
    Channel(usize),
    ResetCurve,
    ResetSample,
    Home(Tab),
    Open(i64),
    /// Picks a photo in the gallery, or drops it.
    Pick(i64),
    PickDay(i64),
    PickAll(bool),
    StopPicking,
    SharePicked,
    DeletePicked,
    Allow,
    Close,
    SaveCopy,
    Replace,
    CancelSave,
    Share(i64),
    Delete,
    Dismiss,
}

/// What only the system or another thread can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Measure this pixel of the frame for white balance.
    Sample(Geometry, [u32; 2]),
    /// Find the object at this place of the edited frame, from 0 to 1.
    Find([f32; 2]),
    /// Remove what is selected.
    Remove,
    /// Download OSOR.
    Download,
    CancelDownload,
    Allow,
    Open(i64),
    Save,
    /// Save over the open photo.
    Replace,
    CancelSave,
    /// Open the photo before (-1) or after (1) this one.
    Turn(i32),
    Share(Vec<i64>),
    Delete(Vec<i64>),
    /// Delete the open photo.
    DeleteOpen,
}

/// The state of the model for the finest removals.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Osor {
    /// Installed, or not for this phone.
    #[default]
    Settled,
    /// Not downloaded, perhaps for this reason.
    Missing(Option<String>),
    /// The share that arrived.
    Loading(f32),
}

/// How an export goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    Saving(f32),
    Saved(i64),
    Replaced(i64),
    Failed(String),
}

/// A photo beside the open one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Page {
    /// The layer with its picture, once there is one.
    pub layer: Option<u32>,
    /// Size of its edited frame.
    pub frame: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ruler {
    tool: Tool,
    rect: Rect,
    top: f32,
    initial: f32,
}

impl Ruler {
    fn position(&self, x: f32) -> f32 {
        ((x - self.rect.x) / self.rect.width).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Target {
    Photo,
    /// Glass without a control.
    Panel,
    Act(Action),
    Ruler(Ruler),
    /// A row of chips or thumbnails that scrolls sideways.
    Row(usize),
    /// Content of a sheet that scrolls up and down.
    List,
    /// The bar at the side of the gallery.
    Bar,
    Tabs(Rect),
    Compare,
    Curve(Rect),
    Sheet,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    None,
    /// A finger is down on something that acts when it lifts.
    Press {
        action: Option<Action>,
        row: Option<usize>,
        sheet: bool,
        list: bool,
    },
    Ruler {
        ruler: Ruler,
        /// Whether this is the second tap of a double tap.
        second: bool,
    },
    Slide(Ruler),
    Row(usize),
    List,
    /// A finger picks the photos that it passes.
    Sweep,
    Bar,
    Sheet,
    Tabs(Rect),
    Compare,
    Curve {
        rect: Rect,
        point: usize,
        from: f32,
    },
    /// One or more fingers on the photo.
    Photo {
        tap: bool,
    },
    Crop(CropDrag),
    /// A finger brushes over the selection.
    Paint,
    /// A finger moves the photo aside, at this speed.
    Swipe {
        velocity: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct CropDrag {
    geometry: Geometry,
    window: Rect,
    photo: Rect,
    /// Which corner moves, or None to move the whole window.
    corner: Option<[f32; 2]>,
}

impl CropDrag {
    fn moved(&self, delta: [f32; 2]) -> Geometry {
        let photo = [self.photo.width, self.photo.height];
        let window = [self.window.width, self.window.height];
        let origin = [self.photo.x, self.photo.y];
        let center = self.window.center();
        let relative =
            |center: [f32; 2]| [0, 1].map(|i| ((center[i] - origin[i]) / photo[i]).clamp(0.0, 1.0));
        let Some(corner) = self.corner else {
            return Geometry {
                center: relative([0, 1].map(|i| center[i] + delta[i])),
                ..self.geometry
            };
        };
        let grow = [0, 1].map(|i| delta[i] * corner[i]);
        let size = if self.geometry.ratio == 0 {
            [0, 1].map(|i| (window[i] + grow[i]).clamp(photo[i] * 0.05, photo[i]))
        } else {
            let squared = window[0] * window[0] + window[1] * window[1];
            let resize = (grow[0] * window[0] + grow[1] * window[1]) / squared;
            let limit = (photo[0] / window[0]).min(photo[1] / window[1]).max(0.1);
            window.map(|v| v * (1.0 + resize).clamp(0.1, limit))
        };
        Geometry {
            size: [0, 1].map(|i| (size[i] / photo[i]).clamp(0.001, 1.0)),
            center: relative([0, 1].map(|i| center[i] + (size[i] - window[i]) * corner[i] / 2.0)),
            ..self.geometry
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Finger {
    id: i32,
    start: [f32; 2],
    at: [f32; 2],
    time: f64,
}

pub struct Ui {
    size: [f32; 2],
    density: f32,
    /// Heights at the top and bottom that belong to the system.
    insets: [f32; 2],
    photo: Option<[u32; 2]>,
    pub state: State,
    /// Frame pixel in the middle of the photo area, and the scale. None fits the whole photo.
    zoom: Option<([f32; 2], f32)>,
    comparing: bool,
    message: Option<String>,
    requests: Vec<Request>,
    pub gallery: Gallery,
    /// Whether the gallery shows, and not a photo.
    browsing: bool,
    /// Whether the open photo can be deleted.
    deletable: bool,
    notice: Option<Notice>,
    /// The photos before and after the open one.
    pub beside: [Option<Page>; 2],
    /// How far the photo is from its place, and the one that a finished swipe glides to.
    slide: Spring,
    landing: Option<i32>,
    /// Whether a tap can select objects.
    pub can_find: bool,
    /// Whether the photo is being prepared for that.
    pub preparing: bool,
    pub osor: Osor,
    /// What to agree to before downloading it.
    pub license: &'static str,
    /// Since when there is work to wait for.
    working: Option<f64>,
    haptics: Vec<Haptic>,
    stops: Stops,

    targets: Vec<(Rect, Target)>,
    fingers: Vec<Finger>,
    gesture: Gesture,
    /// Where the thumb is while a finger holds it.
    held: Option<f32>,
    /// A tap on a slider, which waits for a second one.
    tapped: Option<(Ruler, f32, f64)>,
    rows: [Scroll; 5],
    list: Scroll,
    thumb: Spring,
    tab: Spring,
    /// How far the sheet is below its place, and how visible its shade is.
    sheet: Spring,
    now: f64,
}

/// The rows that remember how far they scrolled.
const CROP_ROW: usize = 3;
const STOCK_ROW: usize = 4;

impl Default for Ui {
    fn default() -> Self {
        Self::new(Edit::default())
    }
}

impl Ui {
    pub fn new(edit: Edit) -> Self {
        let state = State::new(edit);
        Self {
            size: [1.0; 2],
            density: 1.0,
            insets: [0.0; 2],
            photo: None,
            tab: Spring::new(state.panel as usize as f32, 0.8, 500.0),
            state,
            zoom: None,
            comparing: false,
            message: None,
            requests: Vec::new(),
            gallery: Gallery::default(),
            browsing: false,
            deletable: false,
            notice: None,
            beside: [None; 2],
            slide: Spring::new(0.0, 1.0, 900.0),
            landing: None,
            can_find: false,
            preparing: false,
            osor: Osor::Settled,
            license: "",
            working: None,
            haptics: Vec::new(),
            stops: Stops::default(),
            targets: Vec::new(),
            fingers: Vec::new(),
            gesture: Gesture::None,
            held: None,
            tapped: None,
            rows: Default::default(),
            list: Scroll::default(),
            thumb: Spring::new(0.0, 1.0, 1000.0),
            sheet: Spring::new(0.0, 0.85, 400.0),
            now: 0.0,
        }
    }

    pub fn resize(&mut self, size: [u32; 2], density: f32, insets: [f32; 2]) {
        self.size = size.map(|v| v.max(1) as f32);
        self.density = density;
        self.insets = insets;
        self.release();
    }

    pub fn browse(&mut self) {
        self.release();
        self.browsing = true;
        self.photo = None;
        self.message = None;
    }

    pub fn browsing(&self) -> bool {
        self.browsing
    }

    /// Leaves the gallery for a photo with this edit, which [Self::open] then shows.
    pub fn edit(&mut self, edit: Edit, deletable: bool) {
        self.release();
        self.tapped = None;
        self.browsing = false;
        self.photo = None;
        self.deletable = deletable;
        self.state = State::new(edit);
        self.tab.jump(self.state.panel as usize as f32);
        self.rows = Default::default();
        self.message = None;
        self.beside = [None; 2];
        self.slide.jump(0.0);
        self.landing = None;
    }

    /// Shows the photo that a swipe went to. Another swipe may have begun already.
    pub fn turn(&mut self, edit: Edit, deletable: bool) {
        let panel = self.state.panel;
        self.photo = None;
        self.zoom = None;
        self.deletable = deletable;
        self.state = State::new(edit);
        if panel != self.state.panel {
            self.state.select_panel(panel);
        }
        self.message = None;
        self.beside = [None; 2];
        if matches!(self.notice, Some(Notice::Saved(_) | Notice::Replaced(_))) {
            self.notice = None;
        }
    }

    pub fn set_notice(&mut self, notice: Option<Notice>) {
        self.notice = notice;
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    pub fn take_haptics(&mut self) -> Vec<Haptic> {
        std::mem::take(&mut self.haptics)
    }

    /// What a finger scrolls up and down.
    fn scroller(&mut self) -> &mut Scroll {
        if self.browsing {
            self.gallery.scroll()
        } else {
            &mut self.list
        }
    }

    /// Shows a photo of this size, once it is ready.
    pub fn open(&mut self, photo: [u32; 2]) {
        self.photo = Some(photo);
        self.zoom = None;
        self.message = None;
    }

    pub fn show_message(&mut self, message: Option<String>) {
        self.message = message;
    }

    fn dp(&self, value: f32) -> f32 {
        value * self.density
    }

    // The view of the photo.

    /// Size of the edited frame, or of the uncropped one while cropping.
    fn frame(&self) -> [u32; 2] {
        let Some(photo) = self.photo else {
            return [1; 2];
        };
        match self.state.mode {
            Some(Mode::Crop { geometry, .. }) => {
                Layout::new(photo, &geometry.without_crop()).output
            }
            _ => Layout::new(photo, &self.state.edit.geometry).output,
        }
    }

    /// Where the photo can be: everything above the controls.
    fn area(&self) -> Rect {
        let top = self.insets[0];
        let bottom = self.size[1] - self.insets[1] - self.dock_height();
        Rect::new(0.0, top, self.size[0], (bottom - top).max(1.0))
    }

    /// Scale at which the whole frame shows.
    fn fit(&self) -> f32 {
        let frame = self.frame().map(|v| v as f32);
        let area = self.area();
        let area = if matches!(self.state.mode, Some(Mode::Crop { .. })) {
            // Room for the fingers around the handles.
            area.inset(
                self.dp(36.0).min(area.width / 3.0),
                self.dp(60.0).min(area.height / 3.0),
            )
        } else {
            area
        };
        (area.width / frame[0]).min(area.height / frame[1]).min(1.0)
    }

    /// Whether there is something that the controls act on.
    fn ready(&self) -> bool {
        self.browsing || self.photo.is_some()
    }

    fn can_zoom(&self) -> bool {
        matches!(self.state.mode, None | Some(Mode::Erase))
    }

    /// Frame pixel in the middle of the area, and the scale.
    fn camera(&self) -> ([f32; 2], f32) {
        let frame = self.frame().map(|v| v as f32);
        let fit = self.fit();
        let (center, scale) = match self.zoom {
            Some(zoom) if self.can_zoom() => zoom,
            _ => (frame.map(|v| v / 2.0), fit),
        };
        let scale = scale.clamp(fit, 1.0);
        let area = self.area();
        let area = [area.width, area.height];
        let center = std::array::from_fn(|i| {
            let half = area[i] / scale / 2.0;
            if 2.0 * half >= frame[i] {
                frame[i] / 2.0
            } else {
                center[i].clamp(half, frame[i] - half)
            }
        });
        (center, scale)
    }

    fn view(&self) -> View {
        let (center, scale) = self.camera();
        let middle = self.area().center();
        // The photo is drawn under the controls too, so the target's middle is elsewhere.
        let mut center: [f32; 2] =
            std::array::from_fn(|i| center[i] + (self.size[i] / 2.0 - middle[i]) / scale);
        center[0] -= self.slide.value / scale;
        if scale == 1.0 {
            // Frame pixels cover exactly one screen pixel each.
            center = [0, 1].map(|i| (center[i] - self.size[i] / 2.0).round() + self.size[i] / 2.0);
        }
        let warp = match (self.state.mode, self.photo) {
            (Some(Mode::Crop { geometry, .. }), Some(photo)) => {
                let layout = Layout::new(photo, &geometry.without_crop());
                Some(layout.to_photo.floats())
            }
            _ => None,
        };
        View {
            viewport: self.size.map(|v| v as u32),
            center,
            scale,
            compare: self.comparing,
            warp,
        }
    }

    fn to_frame(&self, at: [f32; 2]) -> [f32; 2] {
        let (center, scale) = self.camera();
        let middle = self.area().center();
        [0, 1].map(|i| center[i] + (at[i] - middle[i]) / scale)
    }

    fn to_screen(&self, at: [f32; 2]) -> [f32; 2] {
        let (center, scale) = self.camera();
        let middle = self.area().center();
        [0, 1].map(|i| middle[i] + (at[i] - center[i]) * scale)
    }

    fn photo_rect(&self) -> Rect {
        let frame = self.frame().map(|v| v as f32);
        let [x, y] = self.to_screen([0.0; 2]);
        let (_, scale) = self.camera();
        Rect::new(x, y, frame[0] * scale, frame[1] * scale)
    }

    /// The crop on the screen.
    fn crop_window(&self) -> Option<(Rect, Rect)> {
        let (Some(Mode::Crop { geometry, .. }), Some(photo)) = (self.state.mode, self.photo) else {
            return None;
        };
        let whole = Layout::new(photo, &geometry.without_crop());
        let crop = Layout::new(photo, &geometry);
        let bounds = self.photo_rect();
        let (_, scale) = self.camera();
        let [x, y] = [0, 1].map(|i| (crop.origin[i] - whole.origin[i]) as f32 * scale);
        let [width, height] = crop.output.map(|v| v as f32 * scale);
        Some((Rect::new(bounds.x + x, bounds.y + y, width, height), bounds))
    }

    // Acting on touches.

    fn act(&mut self, action: Action) {
        let state = &mut self.state;
        match action {
            Action::Undo => match &mut state.erase {
                Some(erase) => erase.undo(),
                None => state.undo(),
            },
            Action::Redo => state.redo(),
            Action::Cancel => {
                state.cancel();
                self.message = None;
            }
            Action::Apply => {
                self.message = None;
                let geometry = state.edit.geometry;
                state.apply();
                if state.edit.geometry != geometry {
                    self.zoom = None;
                }
            }
            Action::Panel(panel) => {
                if state.panel != panel {
                    state.select_panel(panel);
                }
                self.tab.target = panel as usize as f32;
            }
            Action::Tool(tool) => state.select_tool(tool),
            Action::Erase => {
                self.tab.target = state.panel as usize as f32;
                let frame = self.frame();
                self.state.start_erasing(frame, self.can_find);
                self.message = None;
            }
            Action::Brush(brush) => {
                if let Some(erase) = &mut state.erase {
                    erase.brush = brush;
                }
            }
            Action::RemovalDetail | Action::RemovalGrain => {
                let erase = state.erase.as_mut().filter(|erase| erase.idle());
                if let Some(last) = erase.and_then(Erase::refined) {
                    if action == Action::RemovalDetail {
                        last.use_detail ^= true;
                    } else {
                        last.use_grain ^= true;
                    }
                }
            }
            Action::ClearSelection => {
                if let Some(erase) = &mut state.erase {
                    erase.selection.clear();
                }
            }
            Action::Remove => {
                if let Some(erase) = &mut state.erase
                    && erase.idle()
                    && erase.selection.bounds.is_some()
                {
                    erase.work = Some(Work::Removing);
                    self.message = None;
                    self.requests.push(Request::Remove);
                }
            }
            Action::Download => {
                state.sheet = None;
                self.osor = Osor::Loading(0.0);
                self.requests.push(Request::Download);
            }
            Action::CancelDownload => self.requests.push(Request::CancelDownload),
            Action::Crop => state.crop(),
            Action::AutoGrain => {
                let frame = self.frame();
                let state = &mut self.state;
                state.commit(state.edit.auto_grain(frame));
                state.tool = Tool::GrainSize;
            }
            Action::StockMix => {
                let mut edit = state.edit.clone();
                edit.stock_grain_mix ^= true;
                state.commit(edit);
            }
            Action::UpdateModel => {
                let mut edit = state.edit.clone();
                edit.film_model = FILM_MODEL;
                state.commit(edit);
            }
            Action::Show(sheet) => {
                state.sheet = Some(sheet);
                self.sheet.jump(600.0 * self.density);
                self.sheet.target = 0.0;
                self.list = Scroll::default();
                if sheet == Sheet::Stock {
                    let step = self.thumbnail_width() + self.dp(8.0);
                    self.rows[STOCK_ROW].offset = step * self.state.edit.stock as f32;
                }
            }
            Action::CloseSheet => state.sheet = None,
            Action::Stock(stock) => state.select_stock(stock),
            Action::Format(format) => {
                let mut edit = state.edit.clone();
                edit.format = format;
                state.commit(edit);
                state.sheet = None;
            }
            Action::Ratio(ratio) => {
                self.change_crop(|geometry| geometry.ratio = ratio);
                self.state.sheet = None;
            }
            Action::CropTool(selected) => {
                if let Some(Mode::Crop { tool, .. }) = &mut state.mode {
                    *tool = selected;
                }
            }
            Action::Turn => self.change_crop(|g| g.turns = (g.turns + 1) % 4),
            Action::FlipX => self.change_crop(|g| g.flip_x ^= true),
            Action::FlipY => self.change_crop(|g| g.flip_y ^= true),
            Action::Constrain => self.change_crop(|g| g.constrain ^= true),
            Action::ResetCrop => self.change_crop(|g| *g = Geometry::default()),
            Action::Channel(selected) => {
                if let Some(Mode::Curves { channel, .. }) = &mut state.mode {
                    *channel = selected;
                }
            }
            Action::ResetCurve => state.reset_curve(),
            Action::Home(tab) if self.gallery.tab == tab => {
                let far = 2.0 * self.size[1];
                self.gallery.scroll().rise(far);
            }
            Action::Home(tab) => self.gallery.tab = tab,
            Action::Open(id) => self.requests.push(Request::Open(id)),
            Action::Pick(id) => self.gallery.pick(id),
            Action::PickDay(day) => self.gallery.pick_day(day),
            Action::PickAll(all) => self.gallery.pick_all(all),
            Action::StopPicking => self.gallery.stop_picking(),
            Action::SharePicked => {
                let picked = self.gallery.picked();
                self.requests.push(Request::Share(picked));
            }
            Action::DeletePicked => {
                let picked = self.gallery.picked();
                self.requests.push(Request::Delete(picked));
            }
            Action::Allow => self.requests.push(Request::Allow),
            Action::Close => self.browse(),
            Action::SaveCopy | Action::Replace => {
                state.sheet = None;
                self.requests.push(match action {
                    Action::Replace => Request::Replace,
                    _ => Request::Save,
                });
            }
            Action::CancelSave => self.requests.push(Request::CancelSave),
            Action::Share(id) => self.requests.push(Request::Share(vec![id])),
            Action::Delete => self.requests.push(Request::DeleteOpen),
            Action::Dismiss => self.notice = None,
            Action::ResetSample => {
                state.select_tool(Tool::WhiteBalance);
                self.message = None;
            }
        }
    }

    fn change_crop(&mut self, change: impl FnOnce(&mut Geometry)) {
        if let Some(Mode::Crop { geometry, .. }) = &mut self.state.mode {
            change(geometry);
        }
    }

    /// Leaves the open sheet, tool, photo or tab. Returns false if there is none.
    pub fn back(&mut self) -> bool {
        self.release();
        if self.state.sheet.is_some() {
            self.act(Action::CloseSheet);
        } else if self.state.mode.is_some() {
            self.act(Action::Cancel);
        } else if !self.browsing {
            self.browse();
        } else if self.gallery.picking() {
            self.gallery.stop_picking();
        } else if self.gallery.tab != Tab::Photos {
            self.gallery.tab = Tab::Photos;
        } else {
            return false;
        }
        true
    }

    pub fn set_sample(&mut self, at: [u32; 2], measured: Result<Sample, String>) {
        if let Some(Mode::Balance { point, sample }) = &mut self.state.mode
            && *point == Some(at)
        {
            match measured {
                Ok(measured) => {
                    *sample = Some(measured);
                    self.message = None;
                }
                Err(error) => self.message = Some(error),
            }
        }
    }

    /// The session with this number, if it still runs.
    fn erasing(&mut self, number: u64) -> Option<&mut Erase> {
        let erase = self.state.erase.as_mut();
        erase.filter(|erase| erase.number == number)
    }

    /// Takes the object that a tap found.
    pub fn found(&mut self, number: u64, found: Result<Segmentation, String>) {
        let Some(erase) = self.erasing(number) else {
            return;
        };
        erase.work = None;
        self.message = match found {
            Ok(found) if found.found => {
                erase.selection.add(&found);
                None
            }
            Ok(_) => Some("No object found there. Try Brush.".into()),
            Err(_) => Some("Could not select the object. Try Brush.".into()),
        };
    }

    /// Takes the first fill of a removal. `better` tells whether another one follows.
    pub fn filled(&mut self, number: u64, fill: Result<Retouch, String>, better: bool) {
        let Some(erase) = self.erasing(number) else {
            return;
        };
        erase.work = None;
        match fill {
            Ok(retouch) => {
                erase.draft.push(retouch);
                if better {
                    erase.work = Some(Work::Refining);
                } else {
                    erase.selection.reset();
                }
            }
            Err(error) => self.message = Some(error),
        }
    }

    /// Takes the better fill in place of the first.
    pub fn refined(&mut self, number: u64, fill: Result<Retouch, String>) {
        let Some(erase) = self.erasing(number) else {
            return;
        };
        erase.work = None;
        erase.selection.reset();
        match fill {
            Ok(retouch) => {
                erase.draft.pop();
                erase.draft.push(retouch);
            }
            Err(error) => self.message = Some(format!("Kept the quick fill: {error}")),
        }
    }

    /// What the app works on, if that takes long enough to tell.
    fn work(&self) -> Option<&'static str> {
        self.working
            .filter(|since| self.now - since >= WORK_SHOWS)?;
        Some(match self.state.erase.as_ref()?.work {
            None => "Preparing selection…",
            Some(Work::Finding) => "Finding object…",
            Some(Work::Removing) => "Removing…",
            Some(Work::Refining) => "Refining…",
        })
    }

    fn set_ruler(&mut self, tool: Tool, value: f32) {
        if let (Tool::BrushSize, Some(erase)) = (tool, &mut self.state.erase) {
            erase.radius = value;
        } else if let Some(Mode::Crop { geometry, .. }) = &mut self.state.mode {
            match tool {
                Tool::Horizontal => geometry.horizontal = value,
                Tool::Vertical => geometry.vertical = value,
                _ => geometry.straighten = value,
            }
        } else {
            self.state.edit.set(tool, value);
        }
    }

    fn set_ruler_once(&mut self, ruler: &Ruler, value: f32) {
        self.state.begin();
        self.set_ruler(ruler.tool, value);
        self.state.finish();
    }

    /// Moves the thumb to a finger. It holds on the default within about a step of it.
    fn slide(&mut self, ruler: &Ruler, x: f32, lifted: bool) {
        let position = ruler.position(x);
        let stops = ruler.tool.stops(ruler.top) as f32;
        let default = ruler.tool.position(ruler.initial, ruler.top);
        let sticks = ruler.tool != Tool::LensAperture
            && (ruler.tool.spec().min..=ruler.top).contains(&ruler.initial)
            && ((position - default) * stops).abs() < 1.0;
        let value = if sticks {
            ruler.initial
        } else if lifted {
            ruler.tool.value_at(position, ruler.top)
        } else {
            ruler.tool.drag_value(position, ruler.top)
        };
        let step = |position: f32| (position * stops).round() as i32;
        let (at, reset) = (step(position), (0.0..=1.0).contains(&default));
        let click = self.stops.step(
            at,
            stops as i32,
            reset.then(|| step(default)),
            ruler.tool == Tool::LensAperture,
            self.now,
        );
        self.haptics.extend(click);
        self.held = Some(if sticks { default } else { position });
        self.set_ruler(ruler.tool, value);
    }

    /// Ends whatever the fingers were doing.
    fn release(&mut self) {
        if let Gesture::Slide(ruler) = self.gesture
            && let Some(position) = self.held
        {
            self.slide(&ruler, ruler.rect.x + position * ruler.rect.width, true);
            self.state.finish();
        }
        if let (Gesture::Paint, Some(erase)) = (self.gesture, &mut self.state.erase) {
            erase.selection.cancel();
        }
        if matches!(self.gesture, Gesture::Tabs(_)) {
            self.tab.target = self.state.panel as usize as f32;
        }
        self.gallery.end_sweep();
        self.gallery.end_jump();
        self.sheet.target = 0.0;
        if self.landing.is_none() {
            self.slide.target = 0.0;
        }
        self.gesture = Gesture::None;
        self.fingers.clear();
        self.held = None;
        self.thumb.target = 0.0;
        self.comparing = false;
    }

    /// Opens the photo of a finished swipe, without waiting for the glide.
    fn land(&mut self) {
        if let Some(step) = self.landing.take() {
            self.slide.jump(0.0);
            self.requests.push(Request::Turn(step));
        }
    }

    /// Distance between the middles of the open photo and the next.
    fn page_width(&self) -> f32 {
        self.size[0] + self.dp(16.0)
    }

    fn down(&mut self, at: [f32; 2]) {
        self.land();
        let mut under = self
            .targets
            .iter()
            .rev()
            .filter(|(rect, _)| rect.contains(at));
        let first = under.next().map_or(Target::Photo, |(_, target)| *target);
        // What scrolls lies under what it contains.
        let (mut row, mut list, mut sheet) = (None, false, false);
        for target in std::iter::once(first).chain(under.map(|(_, target)| *target)) {
            match target {
                Target::Row(index) if row.is_none() => row = Some(index),
                Target::List => list = true,
                Target::Sheet => {
                    sheet = true;
                    break;
                }
                Target::Panel | Target::Act(Action::CloseSheet) => break,
                _ => {}
            }
        }
        if let Some(row) = row {
            self.rows[row].hold();
        }
        // A touch that stops the scrolling does nothing else.
        let stops = list && self.scroller().moving();
        if list {
            self.scroller().hold();
        }
        let second = self.tapped.take();
        self.gesture = match first {
            Target::Act(action) => Gesture::Press {
                action: (!stops).then_some(action),
                row,
                sheet,
                list,
            },
            Target::Bar => {
                self.gallery.jump(at[1]);
                Gesture::Bar
            }
            _ if !self.ready() && !matches!(first, Target::Photo) => Gesture::None,
            Target::Ruler(ruler) => Gesture::Ruler {
                ruler,
                second: second.is_some_and(|(tapped, ..)| tapped.tool == ruler.tool),
            },
            Target::Row(_) | Target::List | Target::Panel | Target::Sheet => Gesture::Press {
                action: None,
                row,
                sheet,
                list,
            },
            Target::Tabs(rect) => Gesture::Tabs(rect),
            Target::Compare => {
                self.comparing = true;
                Gesture::Compare
            }
            Target::Curve(rect) => {
                let point = ((at[0] - rect.x) / rect.width * 4.0)
                    .round()
                    .clamp(0.0, 4.0);
                match self.state.mode {
                    Some(Mode::Curves { points, channel }) => Gesture::Curve {
                        rect,
                        point: point as usize,
                        from: points[channel][point as usize],
                    },
                    _ => Gesture::None,
                }
            }
            Target::Photo => self.touch_photo(at),
        };
        // A tap on another control is final at once.
        if let Some((ruler, value, _)) = second
            && !matches!(self.gesture, Gesture::Ruler { second: true, .. })
        {
            self.set_ruler_once(&ruler, value);
        }
    }

    fn touch_photo(&mut self, at: [f32; 2]) -> Gesture {
        let place = self.to_frame(at);
        let (_, scale) = self.camera();
        if let Some(erase) = &mut self.state.erase
            && erase.brush != Brush::Tap
            && erase.idle()
        {
            let radius = erase.radius * self.density / scale;
            let add = erase.brush == Brush::Add;
            erase.selection.begin(place, radius, add);
            self.message = None;
            return Gesture::Paint;
        }
        let Some(Mode::Crop { geometry, .. }) = self.state.mode else {
            return Gesture::Photo { tap: true };
        };
        let Some((window, photo)) = self.crop_window() else {
            return Gesture::None;
        };
        let reach = self.dp(24.0);
        let near = |low: f32, high: f32, at: f32| (at - low).abs().min((at - high).abs()) <= reach;
        let corner =
            near(window.x, window.right(), at[0]) && near(window.y, window.bottom(), at[1]);
        let center = window.center();
        let corner = corner.then(|| [0, 1].map(|i| if at[i] < center[i] { -1.0 } else { 1.0 }));
        if corner.is_none() && !window.contains(at) {
            return Gesture::None;
        }
        Gesture::Crop(CropDrag {
            geometry,
            window,
            photo,
            corner,
        })
    }

    /// Middle of the fingers, and their mean distance from it.
    fn pinch(&self) -> ([f32; 2], f32) {
        let count = self.fingers.len().max(1) as f32;
        let middle: [f32; 2] =
            [0, 1].map(|i| self.fingers.iter().map(|f| f.at[i]).sum::<f32>() / count);
        let spread = self
            .fingers
            .iter()
            .map(|f| (f.at[0] - middle[0]).hypot(f.at[1] - middle[1]))
            .sum::<f32>()
            / count;
        (middle, spread)
    }

    fn moved(&mut self, before: Finger, finger: Finger, pinch: ([f32; 2], f32)) {
        let slop = self.dp(SLOP);
        let total = [0, 1].map(|i| finger.at[i] - finger.start[i]);
        let step = [0, 1].map(|i| finger.at[i] - before.at[i]);
        let seconds = (finger.time - before.time) as f32;
        let far = total[0].abs().max(total[1].abs()) > slop;
        let sideways = total[0].abs() > total[1].abs();
        match self.gesture {
            Gesture::Press {
                row, sheet, list, ..
            } if far => {
                self.gesture = match row {
                    Some(row) if sideways => Gesture::Row(row),
                    _ if list && self.scroller().limit > 0.0 => Gesture::List,
                    _ if sheet && !sideways => Gesture::Sheet,
                    _ => Gesture::Press {
                        action: None,
                        row,
                        sheet,
                        list,
                    },
                };
            }
            Gesture::Row(row) => self.rows[row].drag(step[0], seconds),
            Gesture::List => self.scroller().drag(step[1], seconds),
            Gesture::Sweep => self.haptics.extend(self.gallery.sweep(finger.at)),
            Gesture::Bar => self.gallery.jump(finger.at[1]),
            Gesture::Sheet => {
                self.sheet.jump((self.sheet.value + step[1]).max(0.0));
            }
            Gesture::Ruler { .. } if far && !sideways => self.gesture = Gesture::None,
            Gesture::Ruler { ruler, .. } if far => {
                self.gesture = Gesture::Slide(ruler);
                self.state.begin();
                self.thumb.target = 1.0;
                self.stops.reset();
                self.slide(&ruler, finger.at[0], false);
            }
            Gesture::Slide(ruler) => self.slide(&ruler, finger.at[0], false),
            Gesture::Tabs(rect) if far || self.tab.target.fract() != 0.0 => {
                // Erase is before the panels.
                let count = Panel::ALL.len() as f32;
                let share = (finger.at[0] - rect.x) / rect.width * (count + 1.0) - 1.5;
                self.tab.target = share.clamp(-1.0, count - 1.0) + 1e-4;
            }
            Gesture::Curve { rect, point, from } => {
                if let Some(Mode::Curves { points, channel }) = &mut self.state.mode {
                    // Points move slower than the finger, for precision.
                    let value = &mut points[*channel][point];
                    let next = (from - total[1] / (3.0 * rect.height)).clamp(0.0, 1.0);
                    self.haptics.extend(cross_lines(*value, next, 4, point));
                    *value = next;
                }
            }
            Gesture::Photo { tap: true }
                if far
                    && sideways
                    && self.fingers.len() == 1
                    && self.state.mode.is_none()
                    && self.zoom.is_none() =>
            {
                self.gesture = Gesture::Swipe { velocity: 0.0 };
                self.moved(before, finger, pinch);
            }
            Gesture::Swipe { velocity } => {
                let next = &self.beside[usize::from(total[0] < 0.0)];
                // Without a photo there, it only gives way a little.
                let share = if next.is_some() { 1.0 } else { 0.25 };
                self.slide.jump(total[0] * share);
                let velocity = 0.6 * step[0] / seconds.max(0.001) + 0.4 * velocity;
                self.gesture = Gesture::Swipe { velocity };
            }
            Gesture::Photo { tap } => {
                self.gesture = Gesture::Photo {
                    tap: tap && !far && self.fingers.len() == 1,
                };
                if self.can_zoom() && !(tap && !far && self.fingers.len() == 1) {
                    self.transform(pinch);
                }
            }
            Gesture::Paint => {
                let at = self.to_frame(finger.at);
                if let Some(erase) = &mut self.state.erase {
                    erase.selection.extend(at);
                }
            }
            Gesture::Crop(drag) if far || self.crop_changed(&drag) => {
                self.change_crop(|geometry| *geometry = drag.moved(total));
            }
            _ => {}
        }
    }

    fn crop_changed(&self, drag: &CropDrag) -> bool {
        matches!(self.state.mode, Some(Mode::Crop { geometry, .. }) if geometry != drag.geometry)
    }

    /// Moves and zooms the photo so that what was between the fingers stays there.
    fn transform(&mut self, (from, spread): ([f32; 2], f32)) {
        let (to, wider) = self.pinch();
        let (_, scale) = self.camera();
        let factor = if spread > self.density {
            wider / spread
        } else {
            1.0
        };
        let fit = self.fit();
        let next = (scale * factor).clamp(fit, 1.0);
        let anchor = self.to_frame(from);
        let middle = self.area().center();
        let center = [0, 1].map(|i| anchor[i] - (to[i] - middle[i]) / next);
        self.zoom = (next > fit).then_some((center, next));
        // Stay inside the photo, so that turning back moves it at once.
        if self.zoom.is_some() {
            self.zoom = Some(self.camera());
        }
    }

    fn lifted(&mut self, finger: Finger) {
        const PAUSE: f64 = 0.05;
        let gesture = std::mem::replace(&mut self.gesture, Gesture::None);
        match gesture {
            // A finger that stopped before it lifted does not throw the row.
            Gesture::Row(row) if self.now - finger.time > PAUSE => self.rows[row].hold(),
            Gesture::List if self.now - finger.time > PAUSE => self.scroller().hold(),
            Gesture::Press {
                action: Some(action),
                ..
            } if self.ready() || matches!(action, Action::Close | Action::Dismiss) => {
                self.act(action)
            }
            Gesture::Ruler { ruler, second } => {
                if second {
                    self.set_ruler_once(&ruler, ruler.initial);
                    self.haptics.push(Haptic::Confirm);
                } else {
                    let value = ruler.tool.value_at(ruler.position(finger.at[0]), ruler.top);
                    self.tapped = Some((ruler, value, self.now));
                }
            }
            Gesture::Slide(ruler) => {
                self.slide(&ruler, finger.at[0], true);
                self.state.finish();
                self.held = None;
                self.thumb.target = 0.0;
            }
            Gesture::Tabs(rect) => {
                let count = Panel::ALL.len();
                let share = (finger.at[0] - rect.x) / rect.width * (count + 1) as f32;
                self.act(match share.clamp(0.0, count as f32) as usize {
                    0 => Action::Erase,
                    index => Action::Panel(Panel::ALL[index - 1]),
                });
            }
            Gesture::Sheet => {
                if self.sheet.value > self.dp(96.0) {
                    self.act(Action::CloseSheet);
                }
                self.sheet.target = 0.0;
            }
            Gesture::Paint => {
                if let Some(erase) = &mut self.state.erase {
                    erase.selection.end();
                }
            }
            Gesture::Compare => self.comparing = false,
            Gesture::Sweep => self.gallery.end_sweep(),
            Gesture::Bar => self.gallery.end_jump(),
            Gesture::Swipe { velocity } => {
                let velocity = if self.now - finger.time > PAUSE {
                    0.0
                } else {
                    velocity
                };
                let distance = finger.at[0] - finger.start[0];
                let turns = if velocity.abs() > self.dp(400.0) {
                    velocity * distance > 0.0
                } else {
                    distance.abs() > self.page_width() / 3.0
                };
                let step = if distance < 0.0 { 1 } else { -1 };
                let turns = turns && self.beside[usize::from(step > 0)].is_some();
                self.landing = turns.then_some(step);
                let end = self.landing.map_or(0.0, |step| -step as f32);
                self.slide.throw(velocity, end * self.page_width());
            }
            Gesture::Photo { tap: true } => {
                let at = self.to_frame(finger.at);
                let frame = self.frame();
                let inside = (0..2).all(|i| (0.0..frame[i] as f32).contains(&at[i]));
                if let Some(Mode::Balance { point, .. }) = &mut self.state.mode
                    && inside
                {
                    let at = at.map(|v| v as u32);
                    *point = Some(at);
                    let geometry = self.state.edit.geometry;
                    self.requests.push(Request::Sample(geometry, at));
                }
                if let Some(erase) = &mut self.state.erase
                    && inside
                    && erase.brush == Brush::Tap
                    && erase.idle()
                {
                    erase.work = Some(Work::Finding);
                    self.message = None;
                    let place = [0, 1].map(|i| at[i] / frame[i] as f32);
                    self.requests.push(Request::Find(place));
                }
            }
            _ => {}
        }
    }

    /// `time` is in seconds, from any fixed moment.
    pub fn touch(&mut self, touch: Touch, id: i32, at: [f32; 2], time: f64) {
        self.now = self.now.max(time);
        match touch {
            Touch::Down => {
                self.fingers.retain(|finger| finger.id != id);
                self.fingers.push(Finger {
                    id,
                    start: at,
                    at,
                    time,
                });
                if self.fingers.len() == 1 {
                    self.down(at);
                } else if let Gesture::Photo { tap } = &mut self.gesture {
                    *tap = false;
                } else if let (Gesture::Paint, Some(erase)) = (self.gesture, &mut self.state.erase)
                {
                    // Two fingers move the photo. A stroke that had just begun was a mistake.
                    let first = self.fingers[0];
                    let far =
                        (0..2).any(|i| (first.at[i] - first.start[i]).abs() > SLOP * self.density);
                    if far {
                        erase.selection.end();
                    } else {
                        erase.selection.cancel();
                    }
                    self.gesture = Gesture::Photo { tap: false };
                }
            }
            Touch::Move => {
                let pinch = self.pinch();
                let Some(index) = self.fingers.iter().position(|finger| finger.id == id) else {
                    return;
                };
                let before = self.fingers[index];
                let finger = Finger { at, time, ..before };
                self.fingers[index] = finger;
                // Only the photo follows more than one finger.
                if index == 0 || matches!(self.gesture, Gesture::Photo { .. }) {
                    self.moved(before, finger, pinch);
                }
            }
            Touch::Up => {
                let Some(index) = self.fingers.iter().position(|finger| finger.id == id) else {
                    return;
                };
                let finger = self.fingers.remove(index);
                let photo = matches!(self.gesture, Gesture::Photo { .. });
                if index == 0 && !photo || self.fingers.is_empty() {
                    self.lifted(Finger { at, ..finger });
                }
            }
            Touch::Cancel => self.release(),
        }
    }

    /// Advances the animations.
    pub fn tick(&mut self, time: f64) {
        let seconds = ((time - self.now) as f32).clamp(0.0, 0.05);
        self.now = self.now.max(time);
        let erase = self.state.erase.as_ref();
        let works = erase.is_some_and(|erase| {
            erase.work.is_some() || self.preparing && erase.brush == Brush::Tap
        });
        self.working = works.then(|| self.working.unwrap_or(self.now));
        let pixel = 0.25;
        for row in &mut self.rows {
            row.step(seconds, pixel);
        }
        self.list.step(seconds, pixel);
        if self.browsing {
            self.haptics.extend(self.gallery.step(seconds, pixel));
        }
        if self.waits_for_long_press()
            && let Some(finger) = self.fingers.first().copied()
            && self.now - finger.time >= LONG_PRESS
            && self.gallery.start_sweep(finger.at)
        {
            self.gesture = Gesture::Sweep;
            self.haptics.push(Haptic::Hold);
        }
        self.thumb.step(seconds, 0.002);
        self.tab.step(seconds, 0.001);
        self.sheet.step(seconds, pixel);
        self.slide.step(seconds, 1.0);
        if self.landing.is_some() && !self.slide.moving() {
            self.land();
        }
        if let Some((ruler, value, at)) = self.tapped
            && self.now - at >= DOUBLE_TAP
        {
            self.tapped = None;
            self.set_ruler_once(&ruler, value);
        }
    }

    /// Whether a finger rests on a photo of the gallery.
    fn waits_for_long_press(&self) -> bool {
        let photo = |action| matches!(action, Action::Open(_) | Action::Pick(_));
        self.browsing
            && self.gallery.tab == Tab::Photos
            && matches!(self.gesture, Gesture::Press { action: Some(action), .. } if photo(action))
    }

    /// Whether [Self::tick] has something left to do.
    pub fn animating(&self) -> bool {
        self.rows.iter().chain([&self.list]).any(Scroll::moving)
            || [&self.thumb, &self.tab, &self.sheet, &self.slide]
                .iter()
                .any(|spring| spring.moving())
            || self.tapped.is_some()
            || self.working.is_some()
            || self.browsing && self.gallery.animating()
            || self.waits_for_long_press()
    }

    // Layout.

    fn dock_height(&self) -> f32 {
        let height = match self.state.mode {
            Some(Mode::Crop { .. }) => 4.0 + 42.0 + 48.0 + 1.0 + 48.0 + 4.0,
            Some(Mode::Curves { .. }) => 8.0 + 148.0 + 48.0 + 8.0,
            Some(Mode::Balance { .. }) => 64.0,
            Some(Mode::Erase) => {
                let erase = self.state.erase.as_ref();
                let ruler = erase.is_some_and(|erase| erase.brush != Brush::Tap);
                let osor = match &self.osor {
                    Osor::Settled => 0.0,
                    Osor::Missing(Some(_)) => 48.0 + 18.0,
                    _ => 48.0,
                };
                4.0 + if ruler { 42.0 } else { 0.0 } + 48.0 + osor + 1.0 + 52.0 + 4.0
            }
            None => self.panel_height() + 10.0 + 64.0,
        };
        // Even, so that the photo stays aligned to whole pixels.
        (self.dp(height + 8.0) / 2.0).ceil() * 2.0
    }

    fn panel_height(&self) -> f32 {
        let coarse = self.state.tool == Tool::CoarseFraction;
        let ruler = !(coarse && self.state.edit.stock_grain_mix);
        16.0 + 48.0 + if coarse { 38.0 } else { 0.0 } + if ruler { 42.0 } else { 0.0 }
    }

    fn glass(&self, canvas: &mut Canvas<Target>, rect: Rect, radius: f32, tint: Color) {
        canvas.paint(rect, radius, tint, Paint::Glass);
        canvas.target(rect, Target::Panel);
    }

    pub fn scene(&mut self) -> Scene {
        let mut canvas = Canvas::new(self.size, self.density);
        let mut page = None;
        if self.browsing {
            self.gallery.lay_out(&mut canvas, self.size, self.insets);
            page = Some(std::mem::take(&mut canvas.items));
            if self.gallery.picking() {
                self.lay_out_picking(&mut canvas);
            } else {
                self.lay_out_home_tabs(&mut canvas);
            }
        } else {
            if self.photo.is_none() {
                page = Some(Vec::new());
            } else {
                self.lay_out_overlay(&mut canvas);
            }
            self.lay_out_toolbar(&mut canvas);
            self.lay_out_dock(&mut canvas);
            self.lay_out_sheet(&mut canvas);
        }
        self.lay_out_message(&mut canvas);
        self.lay_out_notice(&mut canvas);
        let beside = self.lay_out_pages();
        let cropping = matches!(self.state.mode, Some(Mode::Crop { .. }));
        let preview = self.state.preview();
        let thumbnails = (self.state.sheet == Some(Sheet::Stock)).then(|| {
            let count = negative_stocks().len() + 1;
            let first = self.state.edit.stock;
            let edits = (0..count).map(|step| {
                let stock = (first + step) % count;
                // At full strength the stocks are easy to tell apart.
                let mut edit = preview.clone().with_stock(stock);
                if stock > 0 {
                    edit.set(Tool::StockStrength, edit.top(Tool::StockStrength));
                }
                (stock as u32, edit.native())
            });
            Thumbnails {
                edits: edits.collect(),
            }
        });
        self.targets = canvas.targets;
        Scene {
            edit: preview.native(),
            retouches: preview.retouches,
            mask: self
                .state
                .erase
                .as_ref()
                .map(|erase| erase.selection.mask.clone()),
            geometry: if cropping {
                Geometry::default()
            } else {
                preview.geometry
            },
            view: self.view(),
            density: self.density,
            page,
            beside,
            items: canvas.items,
            thumbnails,
        }
    }

    /// The photos beside the open one, while it is out of its place.
    fn lay_out_pages(&self) -> Vec<Item> {
        let mut canvas = Canvas::<Target>::new(self.size, self.density);
        let area = self.area();
        for (side, page) in [-1.0, 1.0].into_iter().zip(self.beside) {
            let shift = self.slide.value + side * self.page_width();
            let Some(Page {
                layer: Some(layer),
                frame,
            }) = page.filter(|_| self.slide.value != 0.0 && !self.browsing)
            else {
                continue;
            };
            let [width, height] = frame.map(|v| v as f32);
            let scale = (area.width / width).min(area.height / height).min(1.0);
            let middle = [area.center()[0] + shift, area.center()[1]];
            let place = Rect::around(middle, width * scale, height * scale);
            let used = fit(frame, PREVIEW_EDGE).map(|v| v as f32 / PREVIEW_EDGE as f32);
            canvas.paint(place, 0.0, ACCENT, Paint::Page(layer, used));
        }
        canvas.items
    }

    fn icon_button(
        &self,
        canvas: &mut Canvas<Target>,
        icon: Icon,
        center: [f32; 2],
        action: Option<Action>,
    ) {
        let touch = Rect::around(center, self.dp(48.0), self.dp(48.0));
        let color = if action.is_some() { INK } else { DISABLED };
        canvas.icon(icon, center, 22.0, color);
        if let Some(action) = action {
            canvas.target(touch, Target::Act(action));
        }
    }

    fn lay_out_toolbar(&self, canvas: &mut Canvas<Target>) {
        let middle = self.insets[0] + self.dp(28.0);
        let button = self.dp(40.0);
        let right = self.size[0] - self.dp(16.0);
        if let Some(mode) = self.state.mode {
            let center = [self.dp(36.0), middle];
            self.glass(canvas, Rect::around(center, button, button), button, TINT);
            self.icon_button(canvas, Icon::Close, center, Some(Action::Cancel));
            let title = match mode {
                Mode::Crop { .. } => "Crop",
                Mode::Curves { .. } => "Curves",
                Mode::Balance { .. } => "White balance",
                Mode::Erase => "Erase",
            };
            let mut left = self.dp(64.0);
            if let Some(erase) = &self.state.erase {
                let center = [left + button / 2.0, middle];
                self.glass(canvas, Rect::around(center, button, button), button, TINT);
                let undo = erase.can_undo().then_some(Action::Undo);
                self.icon_button(canvas, Icon::Undo, center, undo);
                left += button + self.dp(8.0);
            }
            let width = canvas.text_width(title, TITLE, true) + self.dp(28.0);
            let pill = Rect::new(left, middle - self.dp(18.0), width, self.dp(36.0));
            self.glass(canvas, pill, button, TINT);
            canvas.centered(title, pill.center(), TITLE, true, INK);

            let ready = self.state.can_apply();
            let width = canvas.text_width("Apply", BODY, true) + self.dp(36.0);
            let apply = Rect::new(right - width, middle - button / 2.0, width, button);
            self.glass(canvas, apply, button, if ready { PROMINENT } else { TINT });
            let color = if ready { DARK } else { DISABLED };
            canvas.centered("Apply", apply.center(), BODY, true, color);
            if ready {
                canvas.target(apply, Target::Act(Action::Apply));
            }
            if mode == Mode::Erase {
                self.lay_out_compare(canvas, [apply.x - self.dp(8.0), middle]);
            }
            return;
        }
        let center = [self.dp(36.0), middle];
        self.glass(canvas, Rect::around(center, button, button), button, TINT);
        self.icon_button(canvas, Icon::Back, center, Some(Action::Close));
        let group = Rect::new(self.dp(64.0), middle - button / 2.0, self.dp(92.0), button);
        self.glass(canvas, group, button, TINT);
        let undo = self.state.can_undo().then_some(Action::Undo);
        let redo = self.state.can_redo().then_some(Action::Redo);
        for (x, icon, action) in [(23.0, Icon::Undo, undo), (69.0, Icon::Redo, redo)] {
            self.icon_button(canvas, icon, [group.x + self.dp(x), middle], action);
        }
        let saving = matches!(self.notice, Some(Notice::Saving(_)));
        let width = canvas.text_width("Save", BODY, true) + self.dp(32.0);
        let save = Rect::new(right - width, middle - button / 2.0, width, button);
        self.glass(canvas, save, button, if saving { TINT } else { PROMINENT });
        let color = if saving { DISABLED } else { DARK };
        canvas.centered("Save", save.center(), BODY, true, color);
        if !saving {
            canvas.target(save, Target::Act(Action::Show(Sheet::Save)));
        }
        let mut right = save.x - self.dp(8.0);
        if self.deletable {
            let center = [right - button / 2.0, middle];
            self.glass(canvas, Rect::around(center, button, button), button, TINT);
            self.icon_button(canvas, Icon::Delete, center, Some(Action::Delete));
            right -= button + self.dp(8.0);
        }
        self.lay_out_compare(canvas, [right, middle]);
    }

    /// The button that shows the photo without its edit, from its right end.
    fn lay_out_compare(&self, canvas: &mut Canvas<Target>, [right, middle]: [f32; 2]) {
        let button = self.dp(40.0);
        let center = [right - button / 2.0, middle];
        let circle = Rect::around(center, button, button);
        let tint = if self.comparing {
            [1.0, 1.0, 1.0, 0.3]
        } else {
            TINT
        };
        self.glass(canvas, circle, button, tint);
        canvas.icon(Icon::Compare, center, 22.0, INK);
        canvas.target(circle.inset(-self.dp(4.0), -self.dp(4.0)), Target::Compare);
    }

    /// The top and bottom of the gallery while picking photos.
    fn lay_out_picking(&self, canvas: &mut Canvas<Target>) {
        let (count, all) = self.gallery.picked_count();
        let middle = self.insets[0] + self.dp(28.0);
        let button = self.dp(40.0);
        let center = [self.dp(36.0), middle];
        self.glass(canvas, Rect::around(center, button, button), button, TINT);
        self.icon_button(canvas, Icon::Close, center, Some(Action::StopPicking));

        let everything = count < all || all == 0;
        let title = ["Deselect all", "Select all"][usize::from(everything)];
        let width = canvas.text_width(title, BODY, true) + self.dp(32.0);
        let right = self.size[0] - self.dp(16.0);
        let pill = Rect::new(right - width, middle - button / 2.0, width, button);
        self.glass(canvas, pill, button, TINT);
        let color = if all > 0 { INK } else { DISABLED };
        canvas.centered(title, pill.center(), BODY, true, color);
        if all > 0 {
            canvas.target(pill, Target::Act(Action::PickAll(everything)));
        }

        let left = self.dp(64.0);
        let label = Rect::new(
            left,
            middle - self.dp(18.0),
            pill.x - self.dp(8.0) - left,
            self.dp(36.0),
        );
        self.glass(canvas, label, button, TINT);
        let title = match count {
            0 => "Select photos".into(),
            _ => format!("{count} selected"),
        };
        canvas.centered(&title, label.center(), TITLE, true, INK);

        let inner = self.lay_out_home_bar(canvas);
        let width = inner.width / 2.0;
        let actions = [
            ("Share", Icon::Share, Action::SharePicked),
            ("Delete", Icon::Delete, Action::DeletePicked),
        ];
        for (index, (title, icon, action)) in actions.into_iter().enumerate() {
            let place = Rect::new(inner.x + index as f32 * width, inner.y, width, inner.height);
            let [x, y] = place.center();
            let color = if count > 0 { INK } else { DISABLED };
            canvas.icon(icon, [x, y - self.dp(7.0)], 20.0, color);
            canvas.centered(title, [x, y + self.dp(12.0)], 11.0, true, color);
            if count > 0 {
                canvas.target(place, Target::Act(action));
            }
        }
    }

    /// The glass at the bottom of the gallery. Returns the room inside.
    fn lay_out_home_bar(&self, canvas: &mut Canvas<Target>) -> Rect {
        let bottom = self.size[1] - self.insets[1] - self.dp(12.0);
        let size = [self.dp(202.0), self.dp(60.0)];
        let left = (self.size[0] - size[0]) / 2.0;
        let bar = Rect::new(left, bottom - size[1], size[0], size[1]);
        self.glass(canvas, bar, bar.height, TINT);
        bar.inset(self.dp(5.0), self.dp(5.0))
    }

    fn lay_out_home_tabs(&self, canvas: &mut Canvas<Target>) {
        let inner = self.lay_out_home_bar(canvas);
        let width = inner.width / Tab::ALL.len() as f32;
        for (index, tab) in Tab::ALL.into_iter().enumerate() {
            let place = Rect::new(inner.x + index as f32 * width, inner.y, width, inner.height);
            let selected = tab == self.gallery.tab;
            if selected {
                canvas.fill(place, place.height, [1.0, 1.0, 1.0, 0.14]);
            }
            let title = match tab {
                Tab::Photos => "Photos",
                Tab::Edited => "Edited",
            };
            let color = if selected { INK } else { MUTED };
            canvas.centered(title, place.center(), BODY, true, color);
            canvas.target(place, Target::Act(Action::Home(tab)));
        }
    }

    /// How an export goes, under the toolbar.
    fn lay_out_notice(&self, canvas: &mut Canvas<Target>) {
        let Some(notice) = &self.notice else {
            return;
        };
        let (text, button) = match notice {
            Notice::Saving(share) => (
                format!("Saving… {:.0}%", share * 100.0),
                Some(("Cancel", Action::CancelSave)),
            ),
            Notice::Saved(id) => (
                "Saved to your gallery".into(),
                Some(("Share", Action::Share(*id))),
            ),
            Notice::Replaced(id) => (
                "Original replaced".into(),
                Some(("Share", Action::Share(*id))),
            ),
            Notice::Failed(error) => (error.clone(), None),
        };
        let height = self.dp(48.0);
        let top = self.insets[0] + self.dp(60.0);
        let bar = Rect::new(self.dp(16.0), top, self.size[0] - self.dp(32.0), height);
        self.glass(canvas, bar, height, TINT);
        let middle = bar.center()[1];
        if let Notice::Saving(share) = notice {
            let done = Rect {
                width: bar.width * share,
                ..bar
            };
            let outside = canvas.clip(bar, height / 2.0);
            canvas.fill(done, 0.0, [1.0, 1.0, 1.0, 0.14]);
            canvas.unclip(outside);
        }
        let start = [bar.x + self.dp(18.0), middle];
        canvas.text(&text, start, BODY, false, INK);
        let mut right = bar.right();
        if !matches!(notice, Notice::Saving(_)) {
            right -= self.dp(24.0);
            self.icon_button(canvas, Icon::Close, [right, middle], Some(Action::Dismiss));
            right -= self.dp(20.0);
        }
        if let Some((title, action)) = button {
            self.text_button(canvas, title, right, middle, action);
        }
    }

    fn lay_out_message(&self, canvas: &mut Canvas<Target>) {
        let work = self.work();
        let message = match (&self.message, self.photo) {
            _ if work.is_some() => work.unwrap_or_default(),
            (Some(message), _) => message,
            (None, None) if self.browsing => return,
            (None, None) => "Opening photo…",
            (None, Some(_)) => return,
        };
        let width = canvas.text_width(message, BODY, false) + self.dp(32.0);
        let mut middle = self.area().center();
        if work.is_some() {
            // Out of the way of what it is about.
            middle[1] = self.insets[0] + self.dp(56.0 + 12.0 + 18.0);
        }
        let pill = Rect::around(middle, width, self.dp(36.0));
        canvas.paint(pill, self.dp(18.0), TINT, Paint::Glass);
        canvas.centered(message, pill.center(), BODY, false, INK);
    }

    /// The crop window, or the area measured for white balance.
    fn lay_out_overlay(&self, canvas: &mut Canvas<Target>) {
        if let Some(erase) = &self.state.erase {
            let work = self.work().and(Some(erase.work));
            let photo = self.photo_rect();
            let shade = |alpha: f32| [ACCENT[0], ACCENT[1], ACCENT[2], alpha / 255.0];
            match work {
                // The new fill shows under the waves.
                Some(Some(Work::Refining)) => {}
                Some(Some(Work::Removing)) => canvas.paint(photo, 0.0, shade(56.0), Paint::Mask),
                _ => canvas.paint(photo, 0.0, shade(140.0), Paint::Mask),
            }
            if let Some(work) = work {
                let phase = (self.now / 1.55).fract() as f32;
                let masked = matches!(work, Some(Work::Removing | Work::Refining));
                let waves = Paint::Waves { phase, masked };
                canvas.paint(photo, 0.0, [1.0, 1.0, 1.0, 0.13], waves);
            }
        }
        if let Some((window, photo)) = self.crop_window() {
            const SHADE: Color = [0.063, 0.063, 0.063, 0.67];
            let [below, beside] = [window.bottom(), window.right()];
            for rect in [
                Rect::new(photo.x, photo.y, photo.width, window.y - photo.y),
                Rect::new(photo.x, below, photo.width, photo.bottom() - below),
                Rect::new(photo.x, window.y, window.x - photo.x, window.height),
                Rect::new(beside, window.y, photo.right() - beside, window.height),
            ] {
                if rect.width > 0.0 && rect.height > 0.0 {
                    canvas.fill(rect, 0.0, SHADE);
                }
            }
            canvas.paint(window, 0.0, INK, Paint::Ring(self.dp(1.0)));
            let faint = [INK[0], INK[1], INK[2], 0.5];
            for third in [1.0 / 3.0, 2.0 / 3.0] {
                let x = window.x + window.width * third;
                let y = window.y + window.height * third;
                canvas.line([x, window.y], [x, below], self.dp(1.0), faint);
                canvas.line([window.x, y], [beside, y], self.dp(1.0), faint);
            }
            let handle = self
                .dp(16.0)
                .min(window.width / 3.0)
                .min(window.height / 3.0);
            for (x, inward) in [(window.x, handle), (beside, -handle)] {
                for (y, down) in [(window.y, handle), (below, -handle)] {
                    canvas.line([x, y], [x + inward, y], self.dp(3.0), INK);
                    canvas.line([x, y], [x, y + down], self.dp(3.0), INK);
                }
            }
        }
        if let Some(Mode::Balance {
            point: Some(point), ..
        }) = self.state.mode
        {
            let center = self.to_screen(point.map(|v| v as f32 + 0.5));
            let circle = Rect::around(center, self.dp(28.0), self.dp(28.0));
            canvas.fill(circle, self.dp(14.0), [0.063, 0.063, 0.063, 0.5]);
            canvas.paint(circle, self.dp(14.0), INK, Paint::Ring(self.dp(1.5)));
            let [x, y] = center;
            let arm = self.dp(6.0);
            canvas.line([x - arm, y], [x + arm, y], self.dp(1.0), INK);
            canvas.line([x, y - arm], [x, y + arm], self.dp(1.0), INK);
        }
    }

    fn lay_out_dock(&mut self, canvas: &mut Canvas<Target>) {
        let margin = self.dp(12.0);
        let bottom = self.size[1] - self.insets[1] - self.dp(8.0);
        let height = self.dock_height() - self.dp(8.0);
        let dock = Rect::new(margin, bottom - height, self.size[0] - 2.0 * margin, height);
        let radius = self.dp(26.0);
        match self.state.mode {
            None => self.lay_out_panel(canvas, dock),
            Some(Mode::Crop { geometry, tool }) => {
                self.glass(canvas, dock, radius, TINT);
                self.lay_out_crop(canvas, dock, geometry, tool);
            }
            Some(Mode::Curves { points, channel }) => {
                self.glass(canvas, dock, radius, TINT);
                self.lay_out_curves(canvas, dock, &points[channel], channel);
            }
            Some(Mode::Erase) => {
                self.glass(canvas, dock, radius, TINT);
                self.lay_out_erase(canvas, dock);
            }
            Some(Mode::Balance { sample, .. }) => {
                self.glass(canvas, dock, radius, TINT);
                let middle = dock.center()[1];
                let hint = if sample.is_some() {
                    "Tap another area to resample"
                } else {
                    "Tap a neutral area in the photo"
                };
                canvas.text(hint, [dock.x + self.dp(18.0), middle], SMALL, false, INK);
                if let Some(sample) = sample {
                    let reset = self.text_button(
                        canvas,
                        "Reset",
                        dock.right(),
                        middle,
                        Action::ResetSample,
                    );
                    let [r, g, b] = sample.color;
                    let swatch = Rect::new(
                        reset - self.dp(36.0),
                        middle - self.dp(12.0),
                        self.dp(36.0),
                        self.dp(24.0),
                    );
                    canvas.fill(swatch, self.dp(6.0), [r, g, b, 1.0]);
                }
            }
        }
    }

    fn lay_out_erase(&mut self, canvas: &mut Canvas<Target>, dock: Rect) {
        let can_find = self.can_find;
        let Some(erase) = &mut self.state.erase else {
            return;
        };
        let (brush, radius) = (erase.brush, erase.radius);
        let idle = erase.idle();
        let selected = idle && erase.selection.bounds.is_some();
        let mut chips = Vec::new();
        let size = Tool::BrushSize.display(radius);
        for (title, value) in [
            ("Tap to select", Brush::Tap),
            ("Brush", Brush::Add),
            ("Erase brush", Brush::Subtract),
        ] {
            let chip = Chip {
                selected: brush == value,
                ..Chip::new(title, Action::Brush(value))
            };
            match value {
                Brush::Tap if can_find => chips.push(chip),
                Brush::Tap => {}
                _ => chips.push(chip.value(&size)),
            }
        }
        if let Some(last) = erase.refined() {
            if last.detail.is_some() {
                chips.push(Chip {
                    selected: last.use_detail,
                    ..Chip::new("Detail", Action::RemovalDetail)
                });
            }
            if last.grain.is_some() {
                chips.push(Chip {
                    selected: last.use_grain,
                    ..Chip::new("Grain", Action::RemovalGrain)
                });
            }
        }
        let mut y = dock.y + self.dp(4.0);
        if brush != Brush::Tap {
            let ruler = Rect::new(
                dock.x + self.dp(14.0),
                y,
                dock.width - self.dp(28.0),
                self.dp(42.0),
            );
            let spec = Tool::BrushSize.spec();
            self.lay_out_ruler(
                canvas,
                ruler,
                Tool::BrushSize,
                radius,
                spec.initial,
                spec.max,
            );
            y += ruler.height;
        }
        let row = Rect::new(dock.x, y, dock.width, self.dp(48.0));
        self.lay_out_chips(canvas, row, (dock, self.dp(26.0)), CROP_ROW, &chips);
        y += row.height;
        let ends = [dock.x + self.dp(14.0), dock.right() - self.dp(14.0)];
        let middle = y + self.dp(24.0);
        match &self.osor {
            Osor::Settled => {}
            Osor::Loading(share) => {
                let title = format!("OSOR {}%", (share * 100.0) as u32);
                canvas.text(&title, [ends[0] + self.dp(8.0), middle], SMALL, true, MUTED);
                let cancel = self.text_button(
                    canvas,
                    "Cancel",
                    dock.right(),
                    middle,
                    Action::CancelDownload,
                );
                let bar = [ends[0] + self.dp(84.0), cancel];
                let done = bar[0] + (bar[1] - bar[0]) * share.clamp(0.0, 1.0);
                let line = |canvas: &mut Canvas<Target>, end, color| {
                    canvas.line([bar[0], middle], [end, middle], self.dp(4.0), color);
                };
                line(canvas, bar[1], SELECTED);
                line(canvas, done, ACCENT);
                y += self.dp(48.0);
            }
            Osor::Missing(error) => {
                let title = match error {
                    None => "Download OSOR · 4.3 GiB",
                    Some(_) => "Retry OSOR download",
                };
                let width = canvas.text_width(title, BODY, true) + self.dp(32.0);
                let action = Action::Show(Sheet::License);
                self.text_button(canvas, title, dock.x + width, middle, action);
                y += self.dp(48.0);
                if let Some(error) = error {
                    let width = dock.width - self.dp(32.0);
                    let error = canvas.fitted(error, SMALL, false, width);
                    let start = [dock.x + self.dp(16.0), y + self.dp(4.0)];
                    canvas.text(&error, start, SMALL, false, MUTED);
                    y += self.dp(18.0);
                }
            }
        }
        canvas.line([ends[0], y], [ends[1], y], self.dp(1.0), DIVIDER);
        let middle = y + self.dp(27.0);
        let button = |canvas: &mut Canvas<Target>, title, left: f32, action| {
            let width = canvas.text_width(title, BODY, true) + self.dp(36.0);
            let rect = Rect::new(left, middle - self.dp(20.0), width, self.dp(40.0));
            if selected {
                canvas.target(rect, Target::Act(action));
            }
            rect
        };
        let clear = button(canvas, "Clear", dock.x, Action::ClearSelection);
        let color = if selected { INK } else { DISABLED };
        canvas.centered("Clear", clear.center(), BODY, true, color);
        let width = canvas.text_width("Remove", BODY, true) + self.dp(36.0);
        let left = dock.right() - self.dp(12.0) - width;
        let remove = button(canvas, "Remove", left, Action::Remove);
        let (back, color) = if selected {
            (ACCENT, DARK)
        } else {
            (WELL, DISABLED)
        };
        canvas.fill(remove, remove.height, back);
        canvas.centered("Remove", remove.center(), BODY, true, color);
    }

    /// A button that ends at `right`. Returns where it starts.
    fn text_button(
        &self,
        canvas: &mut Canvas<Target>,
        text: &str,
        right: f32,
        middle: f32,
        action: Action,
    ) -> f32 {
        let width = canvas.text_width(text, BODY, true) + self.dp(32.0);
        let rect = Rect::new(right - width, middle - self.dp(24.0), width, self.dp(48.0));
        canvas.centered(text, rect.center(), BODY, true, INK);
        canvas.target(rect, Target::Act(action));
        rect.x
    }

    fn lay_out_panel(&mut self, canvas: &mut Canvas<Target>, dock: Rect) {
        let edit = self.state.edit.clone();
        let tool = self.state.tool;
        let panel = Rect {
            height: self.dp(self.panel_height()),
            ..dock
        };
        let radius = self.dp(26.0);
        self.glass(canvas, panel, radius, TINT);
        let mut y = panel.y + self.dp(8.0);
        let coarse = tool == Tool::CoarseFraction;
        if coarse {
            let row = Rect::new(panel.x, y, panel.width, self.dp(38.0));
            let color = if edit.stock_grain_mix { ACCENT } else { MUTED };
            let start = [panel.x + self.dp(22.0), row.center()[1]];
            canvas.text("Use stock profile", start, SMALL, true, color);
            if edit.stock_grain_mix {
                let mark = [panel.right() - self.dp(28.0), row.center()[1]];
                canvas.icon(Icon::Check, mark, 18.0, ACCENT);
            }
            canvas.target(row, Target::Act(Action::StockMix));
            y += row.height;
        }
        if !(coarse && edit.stock_grain_mix) {
            let rect = Rect::new(
                panel.x + self.dp(14.0),
                y,
                panel.width - self.dp(28.0),
                self.dp(42.0),
            );
            self.lay_out_ruler(
                canvas,
                rect,
                tool,
                edit.get(tool),
                edit.initial(tool),
                edit.top(tool),
            );
            y += rect.height;
        }

        let mut chips = Vec::new();
        let old = edit.film_model < FILM_MODEL;
        if old && self.state.panel != Panel::Adjust {
            chips.push(Chip::new("Made in 0.19", Action::UpdateModel).value("Update look"));
        }
        let tools: &[Tool] = match self.state.panel {
            Panel::Lens => &LENS,
            Panel::Film => {
                chips.push(Chip {
                    icon: Some(Icon::Auto),
                    selected: edit.auto_grain(self.frame()) == edit,
                    ..Chip::new("", Action::AutoGrain)
                });
                let strength = Tool::StockStrength;
                let label = match edit.stock {
                    0 => "Stock".into(),
                    _ => format!("Stock · {}", strength.display(edit.get(strength))),
                };
                chips.push(Chip {
                    selected: tool == strength,
                    chevron: true,
                    ..Chip::new(&label, Action::Show(Sheet::Stock)).value(stock_name(edit.stock))
                });
                chips.push(Chip {
                    chevron: true,
                    ..Chip::new("Format", Action::Show(Sheet::Format)).value(FORMATS[edit.format].0)
                });
                &FILM
            }
            Panel::Adjust => {
                chips.push(Chip::new("Crop", Action::Crop));
                &ADJUST
            }
        };
        chips.extend(tools.iter().map(|&entry| {
            let chip = Chip {
                selected: entry == tool,
                ..Chip::new(chip_title(entry), Action::Tool(entry))
            };
            match entry {
                Tool::Curves | Tool::WhiteBalance => chip,
                Tool::CoarseFraction if edit.stock_grain_mix => chip.value("Stock"),
                _ => chip.value(&entry.display(edit.get(entry))),
            }
        }));
        let row = Rect::new(panel.x, y, panel.width, self.dp(48.0));
        self.lay_out_chips(
            canvas,
            row,
            (panel, radius),
            self.state.panel as usize,
            &chips,
        );
        let height = self.dp(64.0);
        let tabs = Rect::new(dock.x, dock.bottom() - height, dock.width, height);
        self.lay_out_tabs(canvas, tabs);
    }

    fn lay_out_tabs(&self, canvas: &mut Canvas<Target>, bar: Rect) {
        const TABS: [(&str, Icon); 4] = [
            ("Erase", Icon::Erase),
            ("Lens", Icon::Lens),
            ("Film", Icon::Film),
            ("Adjust", Icon::Adjust),
        ];
        self.glass(canvas, bar, bar.height, TINT);
        let inner = bar.inset(self.dp(4.0), self.dp(4.0));
        let width = inner.width / TABS.len() as f32;
        let droplet = Rect::new(
            inner.x + (self.tab.value + 1.0) * width,
            inner.y,
            width,
            inner.height,
        );
        canvas.fill(droplet, inner.height, [1.0, 1.0, 1.0, 0.14]);
        for (index, (title, icon)) in TABS.into_iter().enumerate() {
            let near = 1.0 - (self.tab.value + 1.0 - index as f32).abs().min(1.0);
            let shade = MUTED[0] + (1.0 - MUTED[0]) * near;
            let color = [shade, shade, shade, 1.0];
            let x = inner.x + (index as f32 + 0.5) * width;
            canvas.icon(icon, [x, bar.y + self.dp(24.0)], 22.0, color);
            canvas.centered(title, [x, bar.y + self.dp(46.0)], SMALL, near > 0.5, color);
        }
        canvas.target(bar, Target::Tabs(inner));
    }

    fn lay_out_ruler(
        &self,
        canvas: &mut Canvas<Target>,
        rect: Rect,
        tool: Tool,
        value: f32,
        initial: f32,
        top: f32,
    ) {
        let middle = rect.center()[1];
        let track = rect.inset(self.dp(2.0), 0.0);
        canvas.line(
            [track.x, middle],
            [track.right(), middle],
            self.dp(1.0),
            [1.0, 1.0, 1.0, 0.16],
        );
        let aperture = tool == Tool::LensAperture;
        let (ticks, major) = if aperture { (12, 3) } else { (14, 7) };
        for tick in 0..=ticks {
            let x = track.x + track.width * tick as f32 / ticks as f32;
            let half = self.dp(if tick % major == 0 { 5.0 } else { 2.0 });
            let color = [MUTED[0], MUTED[1], MUTED[2], 0.55];
            canvas.line([x, middle - half], [x, middle + half], self.dp(2.0), color);
        }
        let position = match (self.held, self.gesture) {
            (Some(held), Gesture::Slide(ruler)) if ruler.tool == tool => held,
            _ => tool.position(value, top),
        };
        // A white pill, which turns into clear glass while a finger holds it.
        let press = self.thumb.value.clamp(0.0, 1.0);
        let grow = 1.0 + 0.4 * press;
        let [width, height] = [self.dp(40.0) * grow, self.dp(24.0) * grow];
        let x = (track.x + track.width * position)
            .clamp(rect.x + self.dp(10.0), rect.right() - self.dp(10.0));
        let thumb = Rect::around([x, middle], width, height);
        if press > 0.0 {
            canvas.paint(thumb, height, [1.0, 1.0, 1.0, 0.12], Paint::Glass);
            canvas.line(
                [x, middle - self.dp(7.0)],
                [x, middle + self.dp(7.0)],
                self.dp(2.0),
                INK,
            );
        }
        canvas.fill(thumb, height, [1.0, 1.0, 1.0, 1.0 - press]);
        canvas.target(
            rect,
            Target::Ruler(Ruler {
                tool,
                rect: track,
                top,
                initial,
            }),
        );
    }

    /// `clip` is the glass that holds the row.
    fn lay_out_chips(
        &mut self,
        canvas: &mut Canvas<Target>,
        row: Rect,
        clip: (Rect, f32),
        index: usize,
        chips: &[Chip],
    ) {
        let gap = self.dp(6.0);
        let margin = self.dp(10.0);
        let widths: Vec<f32> = chips.iter().map(|chip| chip.width(canvas)).collect();
        let content = widths.iter().sum::<f32>() + gap * (chips.len() - 1) as f32 + 2.0 * margin;
        let scroll = &mut self.rows[index];
        scroll.limit = (content - row.width).max(0.0);
        scroll.offset = scroll.offset.min(scroll.limit);
        let mut x = row.x + margin - scroll.offset;
        canvas.target(row, Target::Row(index));
        let outside = canvas.clip(clip.0, clip.1);
        for (chip, width) in chips.iter().zip(widths) {
            chip.draw(canvas, Rect::new(x, row.y, width, row.height));
            x += width + gap;
        }
        canvas.unclip(outside);
    }

    fn lay_out_crop(
        &mut self,
        canvas: &mut Canvas<Target>,
        dock: Rect,
        geometry: Geometry,
        tool: Tool,
    ) {
        let value = |tool| match tool {
            Tool::Horizontal => geometry.horizontal,
            Tool::Vertical => geometry.vertical,
            _ => geometry.straighten,
        };
        let mut y = dock.y + self.dp(4.0);
        let ruler = Rect::new(
            dock.x + self.dp(14.0),
            y,
            dock.width - self.dp(28.0),
            self.dp(42.0),
        );
        self.lay_out_ruler(canvas, ruler, tool, value(tool), 0.0, tool.spec().max);
        y += ruler.height;
        let mut chips = vec![Chip {
            chevron: true,
            ..Chip::new("Aspect ratio", Action::Show(Sheet::Ratio)).value(RATIOS[geometry.ratio])
        }];
        for entry in [Tool::Straighten, Tool::Horizontal, Tool::Vertical] {
            chips.push(Chip {
                selected: entry == tool,
                ..Chip::new(entry.spec().title, Action::CropTool(entry))
                    .value(&entry.display(value(entry)))
            });
        }
        let row = Rect::new(dock.x, y, dock.width, self.dp(48.0));
        self.lay_out_chips(canvas, row, (dock, self.dp(26.0)), CROP_ROW, &chips);
        y += row.height;
        let ends = [dock.x + self.dp(14.0), dock.right() - self.dp(14.0)];
        canvas.line([ends[0], y], [ends[1], y], self.dp(1.0), DIVIDER);
        let middle = y + self.dp(25.0);
        let mut x = dock.x + self.dp(36.0);
        for (icon, on, action) in [
            (Icon::Rotate, false, Action::Turn),
            (Icon::FlipX, geometry.flip_x, Action::FlipX),
            (Icon::FlipY, geometry.flip_y, Action::FlipY),
        ] {
            if on {
                let back = Rect::around([x, middle], self.dp(36.0), self.dp(36.0));
                canvas.fill(back, self.dp(12.0), SELECTED);
            }
            self.icon_button(canvas, icon, [x, middle], Some(action));
            x += self.dp(52.0);
        }
        let chip = Chip {
            selected: geometry.constrain,
            ..Chip::new("Constrain", Action::Constrain)
        };
        let width = chip.width(canvas);
        let height = self.dp(48.0);
        chip.draw(canvas, Rect::new(x, middle - height / 2.0, width, height));
        self.text_button(canvas, "Reset", dock.right(), middle, Action::ResetCrop);
    }

    fn lay_out_curves(
        &self,
        canvas: &mut Canvas<Target>,
        dock: Rect,
        curve: &[f32; 5],
        channel: usize,
    ) {
        let well = Rect::new(
            dock.x + self.dp(14.0),
            dock.y + self.dp(8.0),
            dock.width - self.dp(28.0),
            self.dp(148.0),
        );
        // A darker well keeps the curve readable over bright photos.
        canvas.fill(well, self.dp(14.0), [0.0, 0.0, 0.0, 0.35]);
        let plot = well.inset(self.dp(8.0), self.dp(8.0));
        let place = |x: f32, y: f32| [plot.x + x * plot.width, plot.y + (1.0 - y) * plot.height];
        for line in NEUTRAL_CURVE {
            canvas.line(place(line, 0.0), place(line, 1.0), self.dp(0.5), DIVIDER);
            canvas.line(place(0.0, line), place(1.0, line), self.dp(0.5), DIVIDER);
        }
        let faint = [MUTED[0], MUTED[1], MUTED[2], 0.55];
        canvas.line(place(0.0, 0.0), place(1.0, 1.0), self.dp(0.5), faint);
        let color = CHANNELS[channel].1;
        let tangents = curve_tangents(curve);
        let mut last = place(0.0, curve[0]);
        for i in 0..4 {
            let [a, b] = [NEUTRAL_CURVE[i], NEUTRAL_CURVE[i + 1]];
            let third = 1.0 / 12.0;
            let points = [
                [a, curve[i]],
                [a + third, curve[i] + tangents[i] / 3.0],
                [b - third, curve[i + 1] - tangents[i + 1] / 3.0],
                [b, curve[i + 1]],
            ];
            for [x, y] in cubic(points, 12) {
                let next = place(x, y);
                canvas.line(last, next, self.dp(2.0), color);
                last = next;
            }
        }
        for (x, y) in NEUTRAL_CURVE.into_iter().zip(curve) {
            let dot = Rect::around(place(x, *y), self.dp(9.0), self.dp(9.0));
            canvas.fill(dot, dot.width, DARK);
            canvas.paint(dot, dot.width, color, Paint::Ring(self.dp(1.5)));
        }
        canvas.target(well, Target::Curve(plot));
        let y = well.bottom();
        let mut x = well.x;
        for (index, (title, _)) in CHANNELS.into_iter().enumerate() {
            let chip = Chip {
                selected: index == channel,
                ..Chip::new(title, Action::Channel(index))
            };
            let width = chip.width(canvas);
            chip.draw(canvas, Rect::new(x, y, width, self.dp(48.0)));
            x += width + self.dp(6.0);
        }
        let middle = y + self.dp(24.0);
        self.text_button(canvas, "Reset", dock.right(), middle, Action::ResetCurve);
    }

    /// One and a half thumbnails fit across, so the next one shows that the row scrolls.
    fn thumbnail_width(&self) -> f32 {
        (self.size[0] - self.dp(24.0 + 32.0 + 8.0)) / 1.5
    }

    fn lay_out_sheet(&mut self, canvas: &mut Canvas<Target>) {
        let Some(sheet) = self.state.sheet else {
            return;
        };
        let screen = Rect::new(0.0, 0.0, self.size[0], self.size[1]);
        let hidden = (self.sheet.value / self.dp(600.0)).clamp(0.0, 1.0);
        canvas.fill(screen, 0.0, [0.0, 0.0, 0.0, 0.35 * (1.0 - hidden)]);
        canvas.target(screen, Target::Act(Action::CloseSheet));
        const CHOICE: f32 = 56.0;
        const LINE: f32 = 17.0;
        let license = if sheet == Sheet::License {
            let intro = "OSOR needs about 4.3 GiB of storage. By downloading it, you agree to the \
                         model license, including the use restrictions in paragraph 5 and \
                         Attachment A.\n\n";
            let width = self.size[0] - self.dp(2.0 * 12.0 + 32.0);
            canvas.wrapped(&format!("{intro}{}", self.license), SMALL, width)
        } else {
            Vec::new()
        };
        let content = match sheet {
            Sheet::Stock => self.thumbnail_width() * 1.25 + self.dp(28.0 + 16.0),
            Sheet::Format => self.dp(CHOICE * FORMATS.len() as f32 + 24.0),
            Sheet::Ratio => self.dp(CHOICE * RATIOS.len() as f32),
            Sheet::Save => self.dp(CHOICE * if self.deletable { 2.0 } else { 1.0 }),
            Sheet::License => self.dp(LINE * license.len() as f32 + 16.0),
        };
        let header = self.dp(64.0);
        let height = (header + content + self.dp(8.0)).min(self.size[1] * 0.8);
        let bottom = self.size[1] - self.insets[1] - self.dp(8.0) + self.sheet.value;
        let margin = self.dp(12.0);
        let panel = Rect::new(margin, bottom - height, screen.width - 2.0 * margin, height);
        let radius = self.dp(26.0);
        canvas.paint(panel, radius, TINT, Paint::Glass);
        canvas.target(panel, Target::Sheet);
        let handle = Rect::around(
            [panel.center()[0], panel.y + self.dp(10.0)],
            self.dp(36.0),
            self.dp(4.0),
        );
        canvas.fill(handle, handle.height, DISABLED);
        let middle = panel.y + self.dp(38.0);
        self.icon_button(
            canvas,
            Icon::Close,
            [panel.x + self.dp(32.0), middle],
            Some(Action::CloseSheet),
        );
        let title = match sheet {
            Sheet::Stock => "Film stock",
            Sheet::Format => "Negative format",
            Sheet::Ratio => "Aspect ratio",
            Sheet::Save => "Save",
            Sheet::License => "Download OSOR",
        };
        canvas.text(title, [panel.x + self.dp(58.0), middle], TITLE, true, INK);
        if sheet == Sheet::License {
            let title = "Agree & download";
            self.text_button(canvas, title, panel.right(), middle, Action::Download);
        }

        let body = Rect::new(
            panel.x,
            panel.y + header,
            panel.width,
            height - header - self.dp(8.0),
        );
        self.list.limit = (content - body.height).max(0.0);
        self.list.offset = self.list.offset.min(self.list.limit);
        canvas.target(body, Target::List);
        let mut y = body.y - self.list.offset;
        let outside = canvas.clip(body.intersect(screen), 0.0);
        match sheet {
            Sheet::Stock => self.lay_out_stocks(canvas, body, y),
            Sheet::Format => {
                let hint = "Smaller negatives make grain more visible.";
                let start = [panel.x + self.dp(16.0), y + self.dp(10.0)];
                canvas.text(hint, start, BODY, false, MUTED);
                y += self.dp(24.0);
                for (index, (name, width)) in FORMATS.into_iter().enumerate() {
                    let row = Rect::new(panel.x, y, panel.width, self.dp(CHOICE));
                    let detail = format!("{width} mm wide");
                    let selected = self.state.edit.format == index;
                    self.choice(
                        canvas,
                        row,
                        name,
                        Some(&detail),
                        selected,
                        Action::Format(index),
                    );
                    y += row.height;
                }
            }
            Sheet::License => {
                for line in &license {
                    y += self.dp(LINE);
                    if (body.y..body.bottom() + self.dp(LINE)).contains(&y) {
                        let start = [panel.x + self.dp(16.0), y - self.dp(LINE / 2.0)];
                        canvas.text(line, start, SMALL, false, INK);
                    }
                }
            }
            Sheet::Save => {
                let mut choices = vec![(
                    "Save a copy",
                    "Adds a new JPEG to Pictures/Grainlegit",
                    Action::SaveCopy,
                )];
                if self.deletable {
                    choices.push((
                        "Replace original",
                        "Overwrites this photo. This can't be undone.",
                        Action::Replace,
                    ));
                }
                for (title, detail, action) in choices {
                    let row = Rect::new(panel.x, y, panel.width, self.dp(CHOICE));
                    self.choice(canvas, row, title, Some(detail), false, action);
                    y += row.height;
                }
            }
            Sheet::Ratio => {
                let current = match self.state.mode {
                    Some(Mode::Crop { geometry, .. }) => geometry.ratio,
                    _ => 0,
                };
                for (index, name) in RATIOS.into_iter().enumerate() {
                    let row = Rect::new(panel.x, y, panel.width, self.dp(CHOICE));
                    self.choice(
                        canvas,
                        row,
                        name,
                        None,
                        current == index,
                        Action::Ratio(index),
                    );
                    y += row.height;
                }
            }
        }
        canvas.unclip(outside);
    }

    fn choice(
        &self,
        canvas: &mut Canvas<Target>,
        row: Rect,
        title: &str,
        detail: Option<&str>,
        selected: bool,
        action: Action,
    ) {
        let well = row.inset(self.dp(16.0), self.dp(3.0));
        canvas.fill(well, self.dp(14.0), if selected { SELECTED } else { WELL });
        let x = well.x + self.dp(12.0);
        let middle = well.center()[1];
        let raise = if detail.is_some() { self.dp(8.0) } else { 0.0 };
        canvas.text(title, [x, middle - raise], BODY, true, INK);
        if let Some(detail) = detail {
            canvas.text(detail, [x, middle + self.dp(9.0)], SMALL, false, MUTED);
        }
        if selected {
            let mark = [well.right() - self.dp(24.0), middle];
            canvas.icon(Icon::Check, mark, 22.0, ACCENT);
        }
        canvas.target(row, Target::Act(action));
    }

    fn lay_out_stocks(&mut self, canvas: &mut Canvas<Target>, body: Rect, top: f32) {
        let width = self.thumbnail_width();
        let gap = self.dp(8.0);
        let margin = self.dp(16.0);
        let count = negative_stocks().len() + 1;
        let content = count as f32 * (width + gap) - gap + 2.0 * margin;
        let scroll = &mut self.rows[STOCK_ROW];
        scroll.limit = (content - body.width).max(0.0);
        scroll.offset = scroll.offset.min(scroll.limit);
        let start = body.x + margin - scroll.offset;
        canvas.target(body, Target::Row(STOCK_ROW));
        let frame = self.frame();
        let extent = fit(frame, THUMBNAIL_EDGE);
        let used = extent.map(|v| v as f32 / THUMBNAIL_EDGE as f32);
        let radius = self.dp(14.0);
        for stock in 0..count {
            let selected = stock == self.state.edit.stock;
            let x = start + stock as f32 * (width + gap);
            let card = Rect::new(x, top, width, width * 1.25);
            canvas.fill(card, radius, WELL);
            let [w, h] = frame.map(|v| v as f32);
            let scale = (card.width / w).min(card.height / h);
            let picture = Rect::around(card.center(), w * scale, h * scale);
            // Only the part that reaches the card's corners needs rounding, and it is the same.
            let round = if picture.width >= card.width - 1.0 && picture.height >= card.height - 1.0
            {
                radius
            } else {
                0.0
            };
            let paint = Paint::Thumbnail(stock as u32, used);
            canvas.paint(picture, round, ACCENT, paint);
            if selected {
                canvas.paint(card, radius, ACCENT, Paint::Ring(self.dp(2.0)));
            }
            let name = [card.center()[0], card.bottom() + self.dp(15.0)];
            let color = if selected { ACCENT } else { INK };
            canvas.centered(stock_name(stock), name, BODY, selected, color);
            let whole = Rect {
                height: card.height + self.dp(28.0),
                ..card
            };
            canvas.target(whole, Target::Act(Action::Stock(stock)));
        }
    }
}

struct Chip {
    label: String,
    value: Option<String>,
    icon: Option<Icon>,
    selected: bool,
    chevron: bool,
    action: Action,
}

impl Chip {
    fn new(label: &str, action: Action) -> Self {
        Self {
            label: label.into(),
            value: None,
            icon: None,
            selected: false,
            chevron: false,
            action,
        }
    }

    fn value(mut self, value: &str) -> Self {
        self.value = Some(value.into());
        self
    }

    fn text_width(&self, canvas: &Canvas<Target>) -> f32 {
        match &self.value {
            None => canvas.text_width(&self.label, BODY, true),
            Some(value) => canvas.text_width(value, BODY, true).max(canvas.text_width(
                &self.label,
                SMALL,
                true,
            )),
        }
    }

    fn width(&self, canvas: &Canvas<Target>) -> f32 {
        if self.icon.is_some() {
            return canvas.dp(40.0);
        }
        let chevron = if self.chevron { 17.0 } else { 0.0 };
        let least = if self.value.is_some() { 61.0 } else { 0.0 };
        (self.text_width(canvas) + canvas.dp(20.0 + chevron)).max(canvas.dp(least))
    }

    fn draw(&self, canvas: &mut Canvas<Target>, slot: Rect) {
        let height = canvas.dp(if self.value.is_some() { 44.0 } else { 34.0 });
        let back = Rect::around(slot.center(), slot.width, height);
        let radius = canvas.dp(12.0);
        canvas.fill(back, radius, if self.selected { SELECTED } else { WELL });
        let color = if self.selected { ACCENT } else { MUTED };
        let [mut x, y] = back.center();
        if let Some(icon) = self.icon {
            canvas.icon(icon, [x, y], 20.0, if self.selected { ACCENT } else { INK });
        }
        if self.chevron {
            let center = [back.right() - canvas.dp(16.0), y];
            canvas.icon(Icon::Down, center, 13.0, MUTED);
            x -= canvas.dp(8.5);
        }
        match &self.value {
            Some(value) => {
                canvas.centered(value, [x, y - canvas.dp(8.0)], BODY, true, INK);
                canvas.centered(&self.label, [x, y + canvas.dp(9.0)], SMALL, true, color);
            }
            None => canvas.centered(&self.label, [x, y], BODY, true, color),
        }
        canvas.target(slot, Target::Act(self.action));
    }
}

fn chip_title(tool: Tool) -> &'static str {
    match tool {
        Tool::CameraExposure => "Exposure",
        Tool::Grain => "Amount",
        Tool::GrainSize => "Size",
        Tool::GrainTone => "Tone",
        Tool::RedCloudSize => "Red size",
        Tool::GreenCloudSize => "Green size",
        Tool::BlueCloudSize => "Blue size",
        tool => tool.spec().title,
    }
}

/// Matches the slope limiter in adjust.wgsl. A local extremum has a horizontal tangent.
fn curve_tangents(values: &[f32; 5]) -> [f32; 5] {
    let steps: [f32; 4] = std::array::from_fn(|i| values[i + 1] - values[i]);
    std::array::from_fn(|i| match i {
        0 => steps[0],
        4 => steps[3],
        i => {
            let [a, b] = [steps[i - 1], steps[i]];
            a.min(b).max(0.0) + a.max(b).min(0.0)
        }
    })
}
