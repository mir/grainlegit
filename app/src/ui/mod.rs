//! The editor's controls: lays them out as a scene, and turns touches into edits.

mod act;
mod camera;
mod layout;
mod sheet;
mod touch;

use crate::controls::{Panel, Section};
use crate::edit::{Edit, Tool};
use crate::gallery::Gallery;
use crate::geometry::Geometry;
use crate::haptics::{Haptic, Stops};
use crate::motion::{Scroll, Spring};
use crate::scene::Rect;
use crate::state::{Sheet, State};
use touch::{CropDrag, Hold};

/// How far a finger moves before a touch is no longer a tap, in dp.
const SLOP: f32 = 8.0;
const DOUBLE_TAP: f64 = 0.3;
const LONG_PRESS: f64 = 0.4;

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
    Section(Section),
    /// Takes back the changes in a section.
    Reset(Section),
    Tool(Tool),
    Crop,
    AutoGrain,
    StockMix,
    Show(Sheet),
    CloseSheet,
    Look(usize),
    Stock(usize),
    Filter(usize),
    Paper(usize),
    Format(usize),
    /// Shows or hides how the print was made, on its border.
    BorderStyle,
    /// Lays the picture on its sheet again, a little differently.
    Fold(u32),
    Aging(u32),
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
    Open(i64),
    /// Picks a photo in the gallery, or drops it.
    Pick(i64),
    PickDay(i64),
    PickAll(bool),
    StopPicking,
    SharePicked,
    DeletePicked,
    Allow,
    /// Shows the photos on the camera.
    Camera,
    DownloadPicked,
    CancelDownload,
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
    Allow,
    /// Connect to the camera.
    OpenCamera,
    CloseCamera,
    Download(Vec<i64>),
    CancelDownload,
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

/// How an export goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    Saving(f32),
    Saved(i64),
    Replaced(i64),
    Failed(String),
    /// How many photos came from the camera, of how many, and the share of all bytes.
    Downloading(usize, usize, f32),
    Downloaded(Vec<i64>),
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
    /// A corner of the crop.
    Crop(CropDrag),
    /// One or two fingers move the photo under the crop.
    Reframe(Hold),
    /// A finger moves the photo aside, at this speed.
    Swipe {
        velocity: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Finger {
    id: i32,
    start: [f32; 2],
    at: [f32; 2],
    time: f64,
}

/// What fills the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Screen {
    Gallery,
    /// The photos on a camera.
    Camera,
    /// A photo that still loads, or failed to.
    Opening,
    /// A photo of this size.
    Editor([u32; 2]),
}

pub struct Ui {
    size: [f32; 2],
    density: f32,
    /// Heights at the top and bottom that belong to the system.
    insets: [f32; 2],
    screen: Screen,
    pub state: State,
    /// Frame pixel in the middle of the photo area, and the scale. None fits the whole photo.
    zoom: Option<([f32; 2], f32)>,
    /// The camera while a corner of the crop moves, and how much it still counts afterwards.
    crop_held: ([f32; 2], f32),
    crop_hold: Spring,
    comparing: bool,
    message: Option<String>,
    requests: Vec<Request>,
    pub gallery: Gallery,
    /// The photos on the camera.
    pub camera: Gallery,
    /// Whether the open photo can be deleted.
    deletable: bool,
    notice: Option<Notice>,
    /// The photos before and after the open one.
    pub beside: [Option<Page>; 2],
    /// How far the photo is from its place, and the one that a finished swipe glides to.
    slide: Spring,
    landing: Option<i32>,
    haptics: Vec<Haptic>,
    stops: Stops,

    targets: Vec<(Rect, Target)>,
    fingers: Vec<Finger>,
    gesture: Gesture,
    /// Where the thumb is while a finger holds it.
    held: Option<f32>,
    /// A tap on a slider, which waits for a second one.
    tapped: Option<(Ruler, f32, f64)>,
    rows: [Scroll; PICTURE_ROW + 1],
    list: Scroll,
    thumb: Spring,
    tab: Spring,
    /// How far the sheet is below its place, and how visible its shade is.
    sheet: Spring,
    /// The time of the last touch or frame.
    now: f64,
    /// Up to when the animations moved, while there are some.
    ticked: Option<f64>,
}

/// The rows that remember how far they scrolled.
/// The first ones belong to the sections.
const CROP_ROW: usize = Section::COUNT;
/// The pictures of the open sheet.
const PICTURE_ROW: usize = CROP_ROW + 1;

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
            screen: Screen::Opening,
            tab: Spring::new(state.panel() as usize as f32, 0.8, 500.0),
            state,
            zoom: None,
            crop_held: ([0.0; 2], 1.0),
            crop_hold: Spring::new(0.0, 1.0, 300.0),
            comparing: false,
            message: None,
            requests: Vec::new(),
            gallery: Gallery::default(),
            camera: Gallery::of_camera(),
            deletable: false,
            notice: None,
            beside: [None; 2],
            slide: Spring::new(0.0, 1.0, 900.0),
            landing: None,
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
            ticked: None,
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
        self.leave_camera();
        self.screen = Screen::Gallery;
        self.message = None;
    }

    fn browse_camera(&mut self) {
        self.release();
        self.screen = Screen::Camera;
        self.gallery.forget_all();
        self.camera.pick_all(false);
        self.requests.push(Request::OpenCamera);
    }

    fn leave_camera(&mut self) {
        if self.on_camera() {
            self.camera.forget_all();
            self.requests.push(Request::CloseCamera);
        }
    }

    /// Whether photos fill the screen, of the phone or of a camera.
    pub fn browsing(&self) -> bool {
        matches!(self.screen, Screen::Gallery | Screen::Camera)
    }

    pub fn on_camera(&self) -> bool {
        self.screen == Screen::Camera
    }

    /// The photos that are on the screen while [Self::browsing].
    fn shown(&mut self) -> &mut Gallery {
        if self.on_camera() {
            &mut self.camera
        } else {
            &mut self.gallery
        }
    }

    /// Size of the open photo.
    fn photo(&self) -> Option<[u32; 2]> {
        match self.screen {
            Screen::Editor(size) => Some(size),
            Screen::Gallery | Screen::Camera | Screen::Opening => None,
        }
    }

    /// Leaves the gallery for a photo with this edit, which [Self::open] then shows.
    pub fn edit(&mut self, edit: Edit, deletable: bool) {
        self.release();
        self.leave_camera();
        self.tapped = None;
        self.screen = Screen::Opening;
        self.deletable = deletable;
        self.state = State::new(edit);
        self.tab.jump(self.state.panel() as usize as f32);
        self.rows = Default::default();
        self.scroll_to_look();
        self.message = None;
        self.beside = [None; 2];
        self.slide.jump(0.0);
        self.landing = None;
    }

    /// Shows the photo that a swipe went to. Another swipe may have begun already.
    pub fn turn(&mut self, edit: Edit, deletable: bool) {
        self.screen = Screen::Opening;
        self.zoom = None;
        self.deletable = deletable;
        let before = std::mem::replace(&mut self.state, State::new(edit));
        self.state.stay_at(&before);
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
        if self.browsing() {
            &mut self.shown().scroll
        } else {
            &mut self.list
        }
    }

    /// Shows a photo of this size, once it is ready.
    pub fn open(&mut self, photo: [u32; 2]) {
        self.screen = Screen::Editor(photo);
        self.zoom = None;
        self.message = None;
    }

    pub fn show_message(&mut self, message: Option<String>) {
        self.message = message;
    }

    fn dp(&self, value: f32) -> f32 {
        value * self.density
    }
}
