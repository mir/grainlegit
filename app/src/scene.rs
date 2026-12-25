//! What to draw, in pixels of the screen.

use crate::geometry::Geometry;
use grainlegit_renderer::{CloseUp, Edit, View};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    pub fn center(self) -> [f32; 2] {
        [self.x + self.width / 2.0, self.y + self.height / 2.0]
    }

    pub fn contains(self, [x, y]: [f32; 2]) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }

    pub fn inset(self, x: f32, y: f32) -> Self {
        Self::new(
            self.x + x,
            self.y + y,
            self.width - 2.0 * x,
            self.height - 2.0 * y,
        )
    }

    pub fn around([x, y]: [f32; 2], width: f32, height: f32) -> Self {
        Self::new(x - width / 2.0, y - height / 2.0, width, height)
    }

    pub fn intersect(self, other: Self) -> Self {
        let [x, y] = [self.x.max(other.x), self.y.max(other.y)];
        Self::new(
            x,
            y,
            (self.right().min(other.right()) - x).max(0.0),
            (self.bottom().min(other.bottom()) - y).max(0.0),
        )
    }
}

/// sRGB with alpha.
pub type Color = [f32; 4];

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Fill,
    /// An outline this wide, inside the edge.
    Ring(f32),
    /// Bends and blurs the photo behind it, under a tint.
    Glass,
    /// A line this wide between two points. It ignores the rectangle and radius.
    Line([f32; 4], f32),
    /// A layer of the thumbnails, of which this share is used.
    Thumbnail(u32, [f32; 2]),
    /// The scene's close-up of the paper.
    CloseUp,
    /// The paper with this number from close by.
    Swatch(u32),
    /// A layer of the gallery's pictures.
    Picture(u32),
    /// A layer of the photos beside the open one, of which this share is used.
    Page(u32, [f32; 2]),
    /// Text from the left end of its baseline, which is the corner of the rectangle.
    Text {
        text: String,
        size: f32,
        bold: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub rect: Rect,
    pub radius: f32,
    pub color: Color,
    pub paint: Paint,
    /// Hides everything outside this rounded rectangle.
    pub clip: (Rect, f32),
}

/// The close-up of what a slider changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Explained {
    pub now: CloseUp,
    /// The same with the slider at its usual value. It takes the upper half, if there is one.
    pub before: Option<CloseUp>,
}

/// Edits to preview side by side, the most urgent first, each with its layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Thumbnails {
    pub edits: Vec<(u32, Edit)>,
    /// Whether each also gets a swatch of its paper, see [Paint::Swatch].
    pub swatches: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub edit: Edit,
    pub geometry: Geometry,
    pub view: View,
    pub density: f32,
    /// What the glass shows instead of the photo, if anything.
    pub page: Option<Vec<Item>>,
    /// Drawn next to the photo, behind the glass, while a finger swipes.
    pub beside: Vec<Item>,
    pub items: Vec<Item>,
    pub thumbnails: Option<Thumbnails>,
    /// What [Paint::CloseUp] shows.
    pub close_up: Option<Explained>,
}

impl Scene {
    /// Whether the film has to be developed again after another scene.
    pub fn develops_like(&self, other: &Self) -> bool {
        if self.page.is_some() && other.page.is_some() {
            return true;
        }
        self.page.is_some() == other.page.is_some()
            && self.edit == other.edit
            && self.geometry == other.geometry
            && self.view == other.view
    }
}
