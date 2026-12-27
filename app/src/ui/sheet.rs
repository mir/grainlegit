//! Lays out the sheets over the editor.

use super::{Action, PICTURE_ROW, Target, Ui};
use crate::canvas::*;
use crate::edit::{FORMATS, paper_name, stock_name};
use crate::geometry::RATIOS;
use crate::icons::Icon;
use crate::painter::THUMBNAIL_EDGE;
use crate::photo::fit;
use crate::scene::{Color, Paint, Rect};
use crate::state::{Mode, Sheet};
use grainlegit_renderer::{AGING, FILTERS, FOLDS, GROUNDS, PAPERS, negative_stocks};

/// Width of a preview in the row of looks, and the space between previews, in dp.
pub(super) const LOOK_WIDTH: f32 = 72.0;
pub(super) const PICTURE_GAP: f32 = 8.0;
/// Side of the close-up of a paper, as a share of the preview's width.
const SWATCH: f32 = 0.34;
pub(super) const SWATCH_RING: Color = [1.0, 1.0, 1.0, 0.55];

/// A row of previews. Each shows the thumbnail of its place in the row.
pub(super) struct Pictures {
    pub row: usize,
    /// Where the row can be touched, and the top of the previews.
    pub body: Rect,
    pub top: f32,
    pub width: f32,
    /// Room for the names, in dp.
    pub label: f32,
    pub selected: Option<usize>,
    pub choices: Vec<(&'static str, Action)>,
}

impl Ui {
    /// The ways in which the sheet of the print gets old, as places in [AGING].
    fn agings(&self) -> &'static [u32] {
        self.state.edit.native().film.print.agings()
    }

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
        let content = match sheet {
            Sheet::Stock | Sheet::Paper => self.thumbnail_width() * 1.25 + self.dp(28.0 + 16.0),
            Sheet::Format => self.dp(CHOICE * FORMATS.len() as f32 + 24.0),
            Sheet::Filter => self.dp(CHOICE * FILTERS.len() as f32),
            Sheet::Folds => self.dp(CHOICE * FOLDS.len() as f32),
            Sheet::Ground => self.dp(CHOICE * GROUNDS.len() as f32),
            Sheet::Aging => self.dp(CHOICE * (1 + self.agings().len()) as f32),
            Sheet::Ratio => self.dp(CHOICE * RATIOS.len() as f32),
            Sheet::Save => self.dp(CHOICE * if self.deletable { 2.0 } else { 1.0 }),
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
            Sheet::Filter => "Colour filter",
            Sheet::Paper => "Paper",
            Sheet::Folds => "Folds",
            Sheet::Ground => "Behind the print",
            Sheet::Aging => "Aging",
            Sheet::Ratio => "Aspect ratio",
            Sheet::Save => "Save",
        };
        canvas.text(title, [panel.x + self.dp(58.0), middle], TITLE, true, INK);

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
            Sheet::Stock | Sheet::Paper => {
                let edit = &self.state.edit;
                let (selected, choices) = if sheet == Sheet::Stock {
                    let stocks = 0..=negative_stocks().len();
                    let choices = stocks.map(|stock| (stock_name(stock), Action::Stock(stock)));
                    (edit.stock, choices.collect())
                } else {
                    let papers = 0..=PAPERS.len();
                    let choices = papers.map(|paper| (paper_name(paper), Action::Paper(paper)));
                    (edit.paper, choices.collect())
                };
                let pictures = Pictures {
                    row: PICTURE_ROW,
                    body,
                    top: y,
                    width: self.thumbnail_width(),
                    label: 28.0,
                    selected: Some(selected),
                    choices,
                };
                self.lay_out_pictures(canvas, pictures);
            }
            Sheet::Filter => {
                for (index, filter) in FILTERS.iter().enumerate() {
                    let row = Rect::new(panel.x, y, panel.width, self.dp(CHOICE));
                    let selected = self.state.edit.filter == index;
                    let action = Action::Filter(index);
                    self.choice(
                        canvas,
                        row,
                        filter.name,
                        Some(filter.effect),
                        selected,
                        action,
                    );
                    y += row.height;
                }
            }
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
            Sheet::Folds => {
                let details = [
                    "Never folded",
                    "Once, across the longer side",
                    "Twice, into quarters",
                    "A random corner, or across the picture",
                ];
                for (index, (name, detail)) in FOLDS.into_iter().zip(details).enumerate() {
                    let row = Rect::new(panel.x, y, panel.width, self.dp(CHOICE));
                    let selected = self.state.edit.mounted.folds == index as u32;
                    let detail = if selected && index > 0 {
                        "Tap to fold it anew"
                    } else {
                        detail
                    };
                    let action = Action::Fold(index as u32);
                    self.choice(canvas, row, name, Some(detail), selected, action);
                    y += row.height;
                }
            }
            Sheet::Ground => {
                for (index, (name, _)) in GROUNDS.into_iter().enumerate() {
                    let row = Rect::new(panel.x, y, panel.width, self.dp(CHOICE));
                    let selected = self.state.edit.mounted.ground == index as u32;
                    let action = Action::Ground(index as u32);
                    self.choice(canvas, row, name, None, selected, action);
                    y += row.height;
                }
            }
            Sheet::Aging => {
                let details = [
                    "As new",
                    "Damp glued it to the glass of a frame",
                    "Yellow edges, damp and cracks",
                ];
                let agings = self.agings();
                // One that is for other sheets does nothing to this one.
                let current = self.state.edit.mounted.aging;
                let current = if agings.contains(&current) {
                    current
                } else {
                    0
                };
                for index in std::iter::once(0).chain(agings.iter().copied()) {
                    let (name, detail) = (AGING[index as usize], details[index as usize]);
                    let row = Rect::new(panel.x, y, panel.width, self.dp(CHOICE));
                    let selected = current == index;
                    let detail = if selected && index > 0 {
                        "Tap to damage it in other places"
                    } else {
                        detail
                    };
                    let action = Action::Aging(index);
                    self.choice(canvas, row, name, Some(detail), selected, action);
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

    /// A row of small previews, each of which does something when tapped.
    pub(super) fn lay_out_pictures(&mut self, canvas: &mut Canvas<Target>, pictures: Pictures) {
        let Pictures {
            row,
            body,
            top,
            width,
            label,
            selected,
            choices,
        } = pictures;
        let gap = self.dp(PICTURE_GAP);
        let margin = self.dp(16.0);
        let content = choices.len() as f32 * (width + gap) - gap + 2.0 * margin;
        let scroll = &mut self.rows[row];
        scroll.limit = (content - body.width).max(0.0);
        scroll.offset = scroll.offset.min(scroll.limit);
        let start = body.x + margin - scroll.offset;
        canvas.target(body, Target::Row(row));
        let frame = self.picture();
        let extent = fit(frame, THUMBNAIL_EDGE);
        let used = extent.map(|v| v as f32 / THUMBNAIL_EDGE as f32);
        let radius = self.dp(14.0).min(width * 0.14);
        for (index, (title, action)) in choices.into_iter().enumerate() {
            let selected = selected == Some(index);
            let x = start + index as f32 * (width + gap);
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
            let paint = Paint::Thumbnail(index as u32, used);
            canvas.paint(picture, round, ACCENT, paint);
            if let Action::Paper(paper) = action
                && paper > 0
            {
                let side = width * SWATCH;
                let edge = self.dp(8.0);
                let place = Rect::new(
                    card.right() - edge - side,
                    card.bottom() - edge - side,
                    side,
                    side,
                );
                // As round as the card's own corner, that far inside it.
                let round = (radius - edge).max(self.dp(6.0));
                canvas.paint(place, round, ACCENT, Paint::Swatch(paper as u32));
                canvas.paint(place, round, SWATCH_RING, Paint::Ring(self.dp(1.0)));
            }
            if selected {
                canvas.paint(card, radius, ACCENT, Paint::Ring(self.dp(2.0)));
            }
            let name = [card.center()[0], card.bottom() + self.dp(0.55 * label)];
            let color = if selected { ACCENT } else { INK };
            let size = if label < 28.0 { SMALL } else { BODY };
            canvas.centered(title, name, size, selected, color);
            let whole = Rect {
                height: card.height + self.dp(label),
                ..card
            };
            canvas.target(whole, Target::Act(action));
        }
    }
}
