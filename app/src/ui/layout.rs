//! Lays the controls out, and remembers where they can be touched.

use super::sheet::{LOOK_WIDTH, Pictures, SWATCH_RING};
use super::{Action, CROP_ROW, Gesture, Notice, Page, Ruler, Screen, Target, Ui};
use crate::canvas::*;
use crate::controls::{Control, Kind, Panel, Section};
use crate::edit::{Edit, NEUTRAL_CURVE, Shows, Tool};
use crate::geometry::{Geometry, RATIOS};
use crate::icons::{Icon, cubic};
use crate::looks::LOOKS;
use crate::photo::{PREVIEW_EDGE, fit};
use crate::scene::{Color, Explained, Item, Paint, Rect, Scene, Thumbnails};
use crate::state::{Mode, Sheet};
use grainlegit_renderer::{CloseUp, PAPERS, Subject, negative_stocks};

const CHANNELS: [(&str, Color); 4] = [
    ("RGB", ACCENT),
    ("Red", [0.94, 0.60, 0.60, 1.0]),
    ("Green", [0.64, 0.85, 0.63, 1.0]),
    ("Blue", [0.64, 0.75, 0.96, 1.0]),
];

/// Room for the name of a look, in dp.
const LOOK_LABEL: f32 = 22.0;
/// Height of the slider over the looks, in dp.
const LOOK_RULER: f32 = 46.0;
/// Height of the headings of the sections, in dp.
const HEADINGS: f32 = 34.0;

impl Ui {
    pub(super) fn dock_height(&self) -> f32 {
        let height = match self.state.mode {
            Some(Mode::Crop { .. }) => 4.0 + 42.0 + 48.0 + 1.0 + 48.0 + 4.0,
            Some(Mode::Curves { .. }) => 8.0 + 148.0 + 48.0 + 8.0,
            Some(Mode::Balance { .. }) => 64.0,
            None => self.panel_height() + 10.0 + 64.0,
        };
        // Even, so that the photo stays aligned to whole pixels.
        (self.dp(height + 8.0) / 2.0).ceil() * 2.0
    }

    fn panel_height(&self) -> f32 {
        if self.state.section == Section::Looks {
            let ruler = if self.state.edit.has_strength() {
                LOOK_RULER
            } else {
                0.0
            };
            return ruler + 10.0 + LOOK_WIDTH * 1.25 + LOOK_LABEL + 4.0;
        }
        let coarse = self.state.slider() == Some(Tool::CoarseFraction);
        let ruler = !(coarse && self.state.edit.stock_grain_mix);
        16.0 + HEADINGS + 48.0 + if coarse { 38.0 } else { 0.0 } + if ruler { 42.0 } else { 0.0 }
    }

    fn glass(&self, canvas: &mut Canvas<Target>, rect: Rect, radius: f32, tint: Color) {
        canvas.paint(rect, radius, tint, Paint::Glass);
        canvas.target(rect, Target::Panel);
    }

    pub fn scene(&mut self) -> Scene {
        let mut canvas = Canvas::new(self.size, self.density);
        let mut page = None;
        let mut close_up = None;
        if self.browsing() {
            let (size, insets) = (self.size, self.insets);
            self.shown().lay_out(&mut canvas, size, insets);
            page = Some(std::mem::take(&mut canvas.items));
            if self.shown().picking() {
                self.lay_out_picking(&mut canvas);
            } else {
                self.lay_out_camera_button(&mut canvas);
            }
        } else {
            if self.screen == Screen::Opening {
                page = Some(Vec::new());
            } else {
                self.lay_out_overlay(&mut canvas);
            }
            self.lay_out_toolbar(&mut canvas);
            self.lay_out_dock(&mut canvas);
            close_up = self.lay_out_close_up(&mut canvas);
            self.lay_out_sheet(&mut canvas);
        }
        self.lay_out_message(&mut canvas);
        self.lay_out_notice(&mut canvas);
        let beside = self.lay_out_pages();
        let cropping = matches!(self.state.mode, Some(Mode::Crop { .. }));
        let preview = self.state.preview();
        let thumbnails = self.thumbnails(&preview);
        self.targets = canvas.targets;
        Scene {
            edit: if cropping {
                preview.native().unmounted()
            } else {
                preview.native()
            },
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
            close_up,
        }
    }

    /// What the slider under a finger changes, in a small picture above it: the sheet from close by,
    /// or a chart with the usual value over the present one.
    fn lay_out_close_up(&self, canvas: &mut Canvas<Target>) -> Option<Explained> {
        let (Gesture::Slide(ruler), Some(_)) = (self.gesture, self.held) else {
            return None;
        };
        let tool = ruler.tool;
        let mut edit = self.state.edit.clone();
        let simulated = edit.native().film.print.darkroom();
        let shows = tool.spec().shows;
        let pitch = match shows {
            Shows::CloseUp(pitch) if simulated => Some(pitch),
            _ => None,
        };
        let subject = match pitch {
            Some(pitch) => Subject::Sheet {
                pitch,
                // Black shows how much light the surface mirrors.
                outline: matches!(tool, Tool::ClothBleed | Tool::PaperGloss),
            },
            None => match shows {
                Shows::Photo => return None,
                Shows::Chart(subject) => subject,
                // Without a sheet.
                Shows::CloseUp(_) => Subject::Colours,
            },
        };
        // A sheet is shown by itself, without its usual value beside it.
        let alone = pitch.is_some() || tool.mounts();
        let side = self.dp(CLOSE_UP);
        let right = self.size[0] - self.dp(12.0);
        let bottom = self.size[1] - self.insets[1] - self.dock_height() - self.dp(12.0);
        let place = Rect::new(right - side, bottom - side, side, side);
        let radius = self.dp(20.0);
        canvas.paint(place, radius, ACCENT, Paint::CloseUp);
        let mut before = None;
        if !alone {
            edit = edit.alone(tool);
            // A fault of the lens is clearest wide open, and without the others.
            let widest = Tool::LensAperture.spec().min;
            let open = FAULTS.contains(&tool) && edit.get(Tool::LensAperture) > widest;
            if FAULTS.contains(&tool) {
                edit.set(Tool::LensAperture, widest);
                for other in FAULTS.into_iter().chain([Tool::LensGlow]) {
                    if other != tool {
                        edit.set(other, 0.0);
                    }
                }
            }
            let usual = edit.clone().with(tool, edit.initial(tool));
            let middle = place.center()[1];
            canvas.fill(
                Rect::new(place.x, middle - self.dp(0.75), side, self.dp(1.5)),
                0.0,
                SWATCH_RING,
            );
            for (edit, bottom) in [(&usual, middle), (&edit, place.bottom())] {
                let mut label = tool.display(edit.get(tool));
                if open {
                    label += " at f/1.4";
                }
                let width = canvas.text_width(&label, SMALL, true) + self.dp(14.0);
                let pill = Rect::around(
                    [place.center()[0], bottom - self.dp(16.0)],
                    width,
                    self.dp(20.0),
                );
                canvas.fill(pill, self.dp(10.0), LABEL);
                canvas.centered(&label, pill.center(), SMALL, true, INK);
            }
            before = Some(CloseUp {
                edit: usual.native(),
                subject,
            });
        }
        canvas.paint(place, radius, SWATCH_RING, Paint::Ring(self.dp(1.5)));
        Some(Explained {
            now: CloseUp {
                edit: edit.native(),
                subject,
            },
            before,
        })
    }

    /// The previews of the open sheet, or of the looks.
    fn thumbnails(&self, preview: &Edit) -> Option<Thumbnails> {
        /// The selected one is on the screen already, so begin with it.
        fn from(first: usize, count: usize, edit: impl Fn(usize) -> Edit) -> Thumbnails {
            let places = (0..count).map(|step| (first + step) % count);
            Thumbnails {
                edits: places
                    .map(|place| (place as u32, edit(place).native().unmounted()))
                    .collect(),
                swatches: false,
            }
        }
        match self.state.sheet {
            Some(Sheet::Stock) => Some(from(preview.stock, negative_stocks().len() + 1, |stock| {
                // At full strength the stocks are easy to tell apart.
                let mut edit = preview.clone().with_stock(stock);
                if stock > 0 {
                    edit.set(Tool::StockStrength, edit.top(Tool::StockStrength));
                }
                edit
            })),
            Some(Sheet::Paper) => Some(Thumbnails {
                swatches: true,
                ..from(preview.paper, PAPERS.len() + 1, |paper| {
                    let mut edit = preview.clone();
                    edit.paper = paper;
                    edit
                })
            }),
            // Always in the same order, so that choosing a look does not render them again.
            _ if self.state.section == Section::Looks
                && self.state.mode.is_none()
                && !self.browsing() =>
            {
                Some(from(0, LOOKS.len(), |look| preview.with_look(look)))
            }
            _ => None,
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
            };
            let width = canvas.text_width(title, TITLE, true) + self.dp(28.0);
            let pill = Rect::new(self.dp(64.0), middle - self.dp(18.0), width, self.dp(36.0));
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

    fn lay_out_camera_button(&self, canvas: &mut Canvas<Target>) {
        let title = "Camera";
        let height = self.dp(48.0);
        let width = canvas.text_width(title, BODY, true) + self.dp(66.0);
        let right = self.size[0] - self.dp(16.0);
        let bottom = self.size[1] - self.insets[1] - self.dp(14.0);
        let pill = Rect::new(right - width, bottom - height, width, height);
        self.glass(canvas, pill, height, TINT);
        let middle = pill.center()[1];
        canvas.icon(Icon::Camera, [pill.x + self.dp(28.0), middle], 22.0, INK);
        canvas.text(title, [pill.x + self.dp(46.0), middle], BODY, true, INK);
        canvas.target(pill, Target::Act(Action::Camera));
    }

    /// The top and bottom of the gallery while picking photos, or of the photos on a camera.
    fn lay_out_picking(&self, canvas: &mut Canvas<Target>) {
        let from_camera = self.on_camera();
        let gallery = if from_camera {
            &self.camera
        } else {
            &self.gallery
        };
        let (count, all) = gallery.picked_count();
        let middle = self.insets[0] + self.dp(28.0);
        let button = self.dp(40.0);
        let center = [self.dp(36.0), middle];
        self.glass(canvas, Rect::around(center, button, button), button, TINT);
        let (icon, action) = match from_camera {
            true => (Icon::Back, Action::Close),
            false => (Icon::Close, Action::StopPicking),
        };
        self.icon_button(canvas, icon, center, Some(action));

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
            0 if from_camera => gallery.camera().unwrap_or("Camera").to_owned(),
            0 => "Select photos".into(),
            _ => format!("{count} selected"),
        };
        let title = canvas.fitted(&title, TITLE, true, label.width - self.dp(16.0));
        canvas.centered(&title, label.center(), TITLE, true, INK);

        let bottom = self.size[1] - self.insets[1] - self.dp(12.0);
        let size = [self.dp(202.0), self.dp(60.0)];
        let left = (self.size[0] - size[0]) / 2.0;
        let bar = Rect::new(left, bottom - size[1], size[0], size[1]);
        self.glass(canvas, bar, bar.height, TINT);
        let inner = bar.inset(self.dp(5.0), self.dp(5.0));
        let actions: &[_] = if from_camera {
            &[("Download", Icon::Download, Action::DownloadPicked)]
        } else {
            &[
                ("Share", Icon::Share, Action::SharePicked),
                ("Delete", Icon::Delete, Action::DeletePicked),
            ]
        };
        let width = inner.width / actions.len() as f32;
        for (index, &(title, icon, action)) in actions.iter().enumerate() {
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
            Notice::Downloading(done, all, share) => (
                match all {
                    1 => format!("Downloading… {:.0}%", share * 100.0),
                    _ => format!("Downloading {} of {all}… {:.0}%", done + 1, share * 100.0),
                },
                Some(("Cancel", Action::CancelDownload)),
            ),
            Notice::Downloaded(ids) => match ids[..] {
                [id] => (
                    "Downloaded to your gallery".into(),
                    Some(("Edit", Action::Open(id))),
                ),
                _ => (
                    format!("{} photos downloaded", ids.len()),
                    Some(("Show", Action::Close)),
                ),
            },
        };
        let height = self.dp(48.0);
        let top = self.insets[0] + self.dp(60.0);
        let bar = Rect::new(self.dp(16.0), top, self.size[0] - self.dp(32.0), height);
        self.glass(canvas, bar, height, TINT);
        let middle = bar.center()[1];
        if let Notice::Saving(share) | Notice::Downloading(_, _, share) = notice {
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
        if !matches!(notice, Notice::Saving(_) | Notice::Downloading(..)) {
            right -= self.dp(24.0);
            self.icon_button(canvas, Icon::Close, [right, middle], Some(Action::Dismiss));
            right -= self.dp(20.0);
        }
        if let Some((title, action)) = button {
            self.text_button(canvas, title, right, middle, action);
        }
    }

    fn lay_out_message(&self, canvas: &mut Canvas<Target>) {
        let message = match (&self.message, self.screen) {
            (Some(message), _) => message,
            (None, Screen::Opening) => "Opening photo…",
            (None, Screen::Gallery | Screen::Camera | Screen::Editor(_)) => return,
        };
        let width = canvas.text_width(message, BODY, false) + self.dp(32.0);
        let pill = Rect::around(self.area().center(), width, self.dp(36.0));
        canvas.paint(pill, self.dp(18.0), TINT, Paint::Glass);
        canvas.centered(message, pill.center(), BODY, false, INK);
    }

    /// The crop window, or the area measured for white balance.
    fn lay_out_overlay(&self, canvas: &mut Canvas<Target>) {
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
        let slider = self.state.slider();
        let panel = Rect {
            height: self.dp(self.panel_height()),
            ..dock
        };
        let radius = self.dp(26.0);
        self.glass(canvas, panel, radius, TINT);
        let tabs = Rect {
            y: dock.bottom() - self.dp(64.0),
            height: self.dp(64.0),
            ..dock
        };
        self.lay_out_tabs(canvas, tabs);
        if self.state.section == Section::Looks {
            let selected = edit.look();
            let mut top = panel.y;
            if edit.has_strength() {
                let strength = Tool::LookStrength;
                let [value, initial] = [edit.get(strength), edit.initial(strength)];
                let row = Rect::new(panel.x, top, panel.width, self.dp(LOOK_RULER));
                let ruler = Rect {
                    x: row.x + self.dp(14.0),
                    width: row.width - self.dp(14.0 + 60.0),
                    ..row
                };
                self.lay_out_ruler(canvas, ruler, strength, value, initial, edit.top(strength));
                let label = [row.right() - self.dp(32.0), row.center()[1]];
                canvas.centered(&strength.display(value), label, SMALL, true, INK);
                top = row.bottom();
            }
            let looks = LOOKS.iter().enumerate();
            let pictures = Pictures {
                row: Section::Looks as usize,
                body: Rect {
                    y: top,
                    height: panel.bottom() - top,
                    ..panel
                },
                top: top + self.dp(10.0),
                width: self.dp(LOOK_WIDTH),
                label: LOOK_LABEL,
                selected,
                choices: looks
                    .map(|(index, look)| (look.name, Action::Look(index)))
                    .collect(),
            };
            let outside = canvas.clip(panel, radius);
            self.lay_out_pictures(canvas, pictures);
            canvas.unclip(outside);
            return;
        }
        let mut y = panel.y + self.dp(8.0);
        let coarse = slider == Some(Tool::CoarseFraction);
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
            if let Some(tool) = slider {
                let [value, initial] = [edit.get(tool), edit.initial(tool)];
                self.lay_out_ruler(canvas, rect, tool, value, initial, edit.top(tool));
            } else {
                let hint = self.state.section.hint(&edit);
                canvas.centered(hint, rect.center(), BODY, false, MUTED);
            }
            y += rect.height;
        }

        let headings = Rect::new(panel.x, y, panel.width, self.dp(HEADINGS));
        self.lay_out_headings(canvas, headings, &edit);
        y += headings.height;

        let section = self.state.section;
        let chips: Vec<Chip> = section
            .controls(&edit)
            .into_iter()
            .map(|control| self.chip(control, slider, &edit))
            .collect();
        let row = Rect::new(panel.x, y, panel.width, self.dp(48.0));
        self.lay_out_chips(canvas, row, (panel, radius), section as usize, &chips);
    }

    fn chip(&self, control: Control, slider: Option<Tool>, edit: &Edit) -> Chip {
        let (action, selected) = match control.kind {
            Kind::Slider(tool) => (Action::Tool(tool), slider == Some(tool)),
            Kind::Mode(tool) => (Action::Tool(tool), false),
            Kind::List(sheet) => (Action::Show(sheet), false),
            Kind::AutoGrain => (Action::AutoGrain, edit.auto_grain(self.picture()) == *edit),
            Kind::BorderStyle => (Action::BorderStyle, false),
        };
        Chip {
            label: control.title.into(),
            value: control.value,
            icon: (control.kind == Kind::AutoGrain).then_some(Icon::Auto),
            selected,
            chevron: matches!(control.kind, Kind::List(_)),
            action: control.ready.then_some(action),
        }
    }

    /// The sections of the open tab. A dot marks one that was changed since its look was chosen, and
    /// the open one then has an arrow, which takes the changes back.
    fn lay_out_headings(&self, canvas: &mut Canvas<Target>, row: Rect, edit: &Edit) {
        let base = edit.untouched();
        let mut headings = Vec::new();
        if self.state.panel() == Panel::Adjust {
            let cropped = edit.geometry != Geometry::default();
            headings.push(("Crop", false, cropped, Action::Crop));
        }
        for &section in self.state.panel().sections() {
            let open = section == self.state.section;
            let changed = section.reset(edit, &base) != *edit;
            let action = if open && changed {
                Action::Reset(section)
            } else {
                Action::Section(section)
            };
            headings.push((section.title(), open, changed, action));
        }
        let inner = row.inset(self.dp(10.0), 0.0);
        // The same gap between all of them, since the mark of a change has to fit there.
        let texts = headings
            .iter()
            .map(|&(title, open, ..)| canvas.text_width(title, BODY, open));
        let spare = (inner.width - texts.sum::<f32>()) / headings.len() as f32;
        let mut left = inner.x;
        for (title, open, changed, action) in headings {
            let width = canvas.text_width(title, BODY, open) + spare;
            let slot = Rect::new(left, row.y, width, row.height);
            left += width;
            let [x, middle] = slot.center();
            let color = if open { ACCENT } else { MUTED };
            canvas.centered(title, [x, middle], BODY, open, color);
            let half = canvas.text_width(title, BODY, open) / 2.0;
            if open {
                let line = Rect::around([x, middle + self.dp(12.0)], 2.0 * half, self.dp(2.0));
                canvas.fill(line, line.height, ACCENT);
            }
            if open && changed {
                canvas.icon(Icon::Undo, [x + half + self.dp(12.0), middle], 13.0, INK);
            } else if changed {
                let dot = [x + half + self.dp(7.0), middle - self.dp(4.0)];
                let dot = Rect::around(dot, self.dp(5.0), self.dp(5.0));
                canvas.fill(dot, dot.width, INK);
            }
            canvas.target(slot, Target::Act(action));
        }
    }

    fn lay_out_tabs(&self, canvas: &mut Canvas<Target>, bar: Rect) {
        const TABS: [(&str, Icon); Panel::ALL.len()] = [
            ("Looks", Icon::Looks),
            ("Adjust", Icon::Adjust),
            ("Lens", Icon::Lens),
            ("Film", Icon::Film),
            ("Print", Icon::Print),
            ("Table", Icon::Table),
        ];
        self.glass(canvas, bar, bar.height, TINT);
        let inner = bar.inset(self.dp(4.0), self.dp(4.0));
        let width = inner.width / TABS.len() as f32;
        let droplet = Rect::new(
            inner.x + self.tab.value * width,
            inner.y,
            width,
            inner.height,
        );
        canvas.fill(droplet, inner.height, [1.0, 1.0, 1.0, 0.14]);
        for (index, (title, icon)) in TABS.into_iter().enumerate() {
            let near = 1.0 - (self.tab.value - index as f32).abs().min(1.0);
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
    /// None for one that does nothing yet.
    action: Option<Action>,
}

impl Chip {
    fn new(label: &str, action: Action) -> Self {
        Self {
            label: label.into(),
            value: None,
            icon: None,
            selected: false,
            chevron: false,
            action: Some(action),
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
        let (ink, color) = match self.action {
            None => (DISABLED, DISABLED),
            Some(_) if self.selected => (INK, ACCENT),
            Some(_) => (INK, MUTED),
        };
        let [mut x, y] = back.center();
        if let Some(icon) = self.icon {
            canvas.icon(icon, [x, y], 20.0, if self.selected { ACCENT } else { INK });
        }
        if self.chevron {
            let center = [back.right() - canvas.dp(16.0), y];
            let color = if self.action.is_some() {
                MUTED
            } else {
                DISABLED
            };
            canvas.icon(Icon::Down, center, 13.0, color);
            x -= canvas.dp(8.5);
        }
        match &self.value {
            Some(value) => {
                canvas.centered(value, [x, y - canvas.dp(8.0)], BODY, true, ink);
                canvas.centered(&self.label, [x, y + canvas.dp(9.0)], SMALL, true, color);
            }
            None => canvas.centered(&self.label, [x, y], BODY, true, color),
        }
        if let Some(action) = self.action {
            canvas.target(slot, Target::Act(action));
        }
    }
}

/// Side of the close-up above the slider.
const CLOSE_UP: f32 = 148.0;

/// Behind the values on a chart.
const LABEL: Color = [0.07, 0.07, 0.07, 0.72];

/// The faults that a lens loses as it stops down.
const FAULTS: [Tool; 5] = [
    Tool::LensVignette,
    Tool::LensHaze,
    Tool::LensSoftness,
    Tool::LensWarmth,
    Tool::LensSaturation,
];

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
