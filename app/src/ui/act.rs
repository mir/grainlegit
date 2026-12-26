//! What the controls do.

use super::sheet::{LOOK_WIDTH, PICTURE_GAP};
use super::{Action, PICTURE_ROW, Request, Ui};
use crate::edit::Tool;
use crate::gallery::Tab;
use crate::geometry::Geometry;
use crate::motion::Scroll;
use crate::state::{Mode, Panel, Sheet};
use grainlegit_renderer::Sample;

impl Ui {
    /// Scrolls the row of looks to the one that the photo has.
    pub(super) fn scroll_to_look(&mut self) {
        if let Some(look) = self.state.edit.look() {
            // Leave a part of the look before it, which shows that the row scrolls.
            let step = self.dp(LOOK_WIDTH + PICTURE_GAP);
            self.rows[Panel::Looks as usize].offset = step * (look as f32 - 0.5).max(0.0);
        }
    }

    pub(super) fn act(&mut self, action: Action) {
        let state = &mut self.state;
        match action {
            Action::Undo => state.undo(),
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
                if panel == Panel::Looks {
                    self.scroll_to_look();
                }
            }
            Action::Tool(tool) => state.select_tool(tool),
            Action::Crop => {
                state.crop();
                self.crop_hold.jump(0.0);
            }
            Action::AutoGrain => {
                let frame = self.picture();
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
                state.commit(state.edit.updated());
            }
            Action::Show(sheet) => {
                state.sheet = Some(sheet);
                self.sheet.jump(600.0 * self.density);
                self.sheet.target = 0.0;
                self.list = Scroll::default();
                let selected = match sheet {
                    Sheet::Stock => self.state.edit.stock,
                    Sheet::Paper => self.state.edit.paper,
                    _ => 0,
                };
                let step = self.thumbnail_width() + self.dp(PICTURE_GAP);
                self.rows[PICTURE_ROW].offset = step * selected as f32;
            }
            Action::CloseSheet => state.sheet = None,
            Action::Look(look) => state.commit(state.edit.with_look(look)),
            Action::Paper(paper) => state.select_paper(paper),
            Action::Filter(filter) => {
                let mut edit = state.edit.clone();
                edit.filter = filter;
                state.commit(edit);
                state.sheet = None;
            }
            Action::Stock(stock) => state.select_stock(stock),
            Action::Format(format) => {
                let mut edit = state.edit.clone();
                edit.format = format;
                state.commit(edit);
                state.sheet = None;
            }
            Action::BorderStyle => {
                let mut edit = state.edit.clone();
                edit.mounted.exposed ^= true;
                state.commit(edit);
            }
            Action::Place => {
                let mut edit = state.edit.clone();
                edit.mounted.placed += 1;
                state.commit(edit);
            }
            Action::Fold(folds) => {
                state.fold(folds);
                if folds > 0 {
                    // The slider for the wear is close to the end. The layout stops there.
                    self.rows[Panel::Print as usize].offset = f32::MAX;
                }
            }
            Action::Ground(ground) => {
                let mut edit = state.edit.clone();
                edit.mounted.ground = ground;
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

    /// `at` is a pixel of the picture, without its border.
    pub fn set_sample(&mut self, at: [u32; 2], measured: Result<Sample, String>) {
        let inset = self.inset();
        if let Some(Mode::Balance { point, sample }) = &mut self.state.mode
            && *point == Some(at.map(|v| v + inset))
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
}
