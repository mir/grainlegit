//! What the controls do, and what the models found.

use super::{Action, Osor, Request, STOCK_ROW, Ui, WORK_SHOWS};
use crate::edit::Tool;
use crate::gallery::Tab;
use crate::geometry::Geometry;
use crate::motion::Scroll;
use crate::retouch::Retouch;
use crate::selection::Segmentation;
use crate::state::{Erase, Mode, Sheet, Work};
use grainlegit_renderer::{FILM_MODEL, Sample};

impl Ui {
    pub(super) fn act(&mut self, action: Action) {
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
            Action::Crop => {
                state.crop();
                self.crop_hold.jump(0.0);
            }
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

    pub(super) fn change_crop(&mut self, change: impl FnOnce(&mut Geometry)) {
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
        } else if !self.browsing() {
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
    pub(super) fn work(&self) -> Option<&'static str> {
        self.working
            .filter(|since| self.now - since >= WORK_SHOWS)?;
        Some(match self.state.erase.as_ref()?.work {
            None => "Preparing selection…",
            Some(Work::Finding) => "Finding object…",
            Some(Work::Removing) => "Removing…",
            Some(Work::Refining) => "Refining…",
        })
    }
}
