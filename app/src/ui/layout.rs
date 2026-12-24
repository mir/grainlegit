//! Lays the controls out, and remembers where they can be touched.

use super::{Action, CROP_ROW, Gesture, Notice, Osor, Page, Ruler, Screen, Target, Ui};
use crate::canvas::*;
use crate::edit::{FORMATS, NEUTRAL_CURVE, Tool, stock_name};
use crate::gallery::Tab;
use crate::geometry::{Geometry, RATIOS};
use crate::icons::{Icon, cubic};
use crate::photo::{PREVIEW_EDGE, fit};
use crate::scene::{Color, Item, Paint, Rect, Scene, Thumbnails};
use crate::state::{Brush, Mode, Panel, Sheet, Work};
use grainlegit_renderer::{FILM_MODEL, negative_stocks};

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

impl Ui {
    pub(super) fn dock_height(&self) -> f32 {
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
        if self.browsing() {
            self.gallery.lay_out(&mut canvas, self.size, self.insets);
            page = Some(std::mem::take(&mut canvas.items));
            if self.gallery.picking() {
                self.lay_out_picking(&mut canvas);
            } else {
                self.lay_out_home_tabs(&mut canvas);
            }
        } else {
            if self.screen == Screen::Opening {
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
            }) = page.filter(|_| self.slide.value != 0.0 && !self.browsing())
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

    pub(super) fn icon_button(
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
        let message = match (&self.message, self.screen) {
            _ if work.is_some() => work.unwrap_or_default(),
            (Some(message), _) => message,
            (None, Screen::Opening) => "Opening photo…",
            (None, Screen::Gallery | Screen::Editor(_)) => return,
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
    pub(super) fn text_button(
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
