//! Collects what to draw, and what a touch there does. Sizes are in dp.

use crate::icons::Icon;
use crate::scene::{Color, Item, Paint, Rect};
use crate::text;

pub const INK: Color = [0.949, 0.949, 0.949, 1.0];
pub const MUTED: Color = [0.694, 0.694, 0.694, 1.0];
pub const DISABLED: Color = [0.694, 0.694, 0.694, 0.45];
pub const ACCENT: Color = [1.0; 4];
pub const DARK: Color = [0.09, 0.09, 0.09, 1.0];
pub const TINT: Color = [0.07, 0.07, 0.07, 0.42];
pub const PROMINENT: Color = [1.0, 1.0, 1.0, 0.86];
pub const WELL: Color = [1.0, 1.0, 1.0, 0.07];
pub const SELECTED: Color = [1.0, 1.0, 1.0, 0.2];
pub const DIVIDER: Color = [1.0, 1.0, 1.0, 0.12];

pub const BODY: f32 = 13.0;
pub const SMALL: f32 = 12.0;
pub const TITLE: f32 = 14.0;

pub struct Canvas<T> {
    pub density: f32,
    pub items: Vec<Item>,
    /// Later ones are on top.
    pub targets: Vec<(Rect, T)>,
    clip: (Rect, f32),
}

impl<T> Canvas<T> {
    pub fn new(size: [f32; 2], density: f32) -> Self {
        Self {
            density,
            items: Vec::new(),
            targets: Vec::new(),
            clip: (Rect::new(0.0, 0.0, size[0], size[1]), 0.0),
        }
    }

    pub fn dp(&self, value: f32) -> f32 {
        value * self.density
    }

    /// Limits drawing and touches to a rounded rectangle, and returns the limit before it.
    pub fn clip(&mut self, rect: Rect, radius: f32) -> (Rect, f32) {
        std::mem::replace(&mut self.clip, (rect, radius))
    }

    pub fn unclip(&mut self, clip: (Rect, f32)) {
        self.clip = clip;
    }

    pub fn target(&mut self, rect: Rect, target: T) {
        self.targets.push((rect.intersect(self.clip.0), target));
    }

    pub fn paint(&mut self, rect: Rect, radius: f32, color: Color, paint: Paint) {
        let visible = rect.intersect(self.clip.0);
        let line = matches!(paint, Paint::Line(..) | Paint::Text { .. });
        if line || (visible.width > 0.0 && visible.height > 0.0) {
            self.items.push(Item {
                rect,
                radius: radius.min(rect.width / 2.0).min(rect.height / 2.0),
                color,
                paint,
                clip: self.clip,
            });
        }
    }

    pub fn fill(&mut self, rect: Rect, radius: f32, color: Color) {
        self.paint(rect, radius, color, Paint::Fill);
    }

    pub fn line(&mut self, [ax, ay]: [f32; 2], [bx, by]: [f32; 2], width: f32, color: Color) {
        let paint = Paint::Line([ax, ay, bx, by], width);
        self.paint(Rect::default(), 0.0, color, paint);
    }

    pub fn icon(&mut self, icon: Icon, center: [f32; 2], size: f32, color: Color) {
        let unit = self.dp(size) / 24.0;
        for line in icon.lines() {
            for ends in line.windows(2) {
                let [a, b] =
                    [ends[0], ends[1]].map(|p| [0, 1].map(|i| center[i] + (p[i] - 12.0) * unit));
                self.line(a, b, 1.6 * unit, color);
            }
        }
    }

    pub fn text_width(&self, text: &str, size: f32, bold: bool) -> f32 {
        text::width(text, self.dp(size), bold)
    }

    /// Shortens text with an ellipsis to fit a width in pixels.
    pub fn fitted(&self, text: &str, size: f32, bold: bool, width: f32) -> String {
        if self.text_width(text, size, bold) <= width {
            return text.into();
        }
        let mut short = text.to_owned();
        while short.pop().is_some() {
            let result = format!("{}…", short.trim_end());
            if self.text_width(&result, size, bold) <= width {
                return result;
            }
        }
        String::new()
    }

    /// Breaks text into lines of a width in pixels.
    pub fn wrapped(&self, text: &str, size: f32, width: f32) -> Vec<String> {
        let space = self.text_width(" ", size, false);
        let mut lines = Vec::new();
        for paragraph in text.lines() {
            let (mut line, mut used) = (String::new(), 0.0);
            for word in paragraph.split_whitespace() {
                let next = self.text_width(word, size, false);
                if !line.is_empty() && used + space + next > width {
                    lines.push(std::mem::take(&mut line));
                    used = 0.0;
                }
                if !line.is_empty() {
                    line.push(' ');
                    used += space;
                }
                line.push_str(word);
                used += next;
            }
            lines.push(line);
        }
        lines
    }

    /// Writes text from a point on its left, at the height of its middle.
    pub fn text(&mut self, text: &str, [x, middle]: [f32; 2], size: f32, bold: bool, color: Color) {
        let size = self.dp(size);
        let paint = Paint::Text {
            text: text.into(),
            size,
            bold,
        };
        self.paint(
            Rect::new(x, middle + 0.355 * size, 0.0, 0.0),
            0.0,
            color,
            paint,
        );
    }

    pub fn centered(&mut self, text: &str, at: [f32; 2], size: f32, bold: bool, color: Color) {
        let start = at[0] - self.text_width(text, size, bold) / 2.0;
        self.text(text, [start, at[1]], size, bold, color);
    }
}
