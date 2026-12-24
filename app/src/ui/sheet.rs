//! Lays out the sheets over the editor.

use super::{Action, STOCK_ROW, Target, Ui};
use crate::canvas::*;
use crate::edit::{FORMATS, stock_name};
use crate::geometry::RATIOS;
use crate::icons::Icon;
use crate::painter::THUMBNAIL_EDGE;
use crate::photo::fit;
use crate::scene::{Paint, Rect};
use crate::state::{Mode, Sheet};
use grainlegit_renderer::negative_stocks;

impl Ui {
    /// One and a half thumbnails fit across, so the next one shows that the row scrolls.
    pub(super) fn thumbnail_width(&self) -> f32 {
        (self.size[0] - self.dp(24.0 + 32.0 + 8.0)) / 1.5
    }

    pub(super) fn lay_out_sheet(&mut self, canvas: &mut Canvas<Target>) {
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
