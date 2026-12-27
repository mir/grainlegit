//! The open photo's edit, its history, and the drafts of tools that need Apply.

use crate::controls::{Panel, Section};
use crate::edit::{Edit, NEUTRAL_CURVE, Tool};
use crate::geometry::Geometry;
use grainlegit_renderer::Sample;

const HISTORY: usize = 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sheet {
    Stock,
    Format,
    Filter,
    Paper,
    Folds,
    Aging,
    Ratio,
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Crop {
        geometry: Geometry,
        tool: Tool,
    },
    Curves {
        points: [[f32; 5]; 4],
        channel: usize,
    },
    Balance {
        /// Pixel of the edited frame.
        point: Option<[u32; 2]>,
        sample: Option<Sample>,
    },
}

pub struct State {
    pub edit: Edit,
    pub section: Section,
    /// The section that each tab opens with.
    last: [Section; Panel::ALL.len()],
    /// The slider that was chosen last. [Self::slider] is the one that shows.
    pub tool: Tool,
    pub sheet: Option<Sheet>,
    pub mode: Option<Mode>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// The edit before a slider moved.
    before: Option<Edit>,
    /// The last turn of a print, also of one that was undone.
    turn: u32,
}

impl State {
    pub fn new(edit: Edit) -> Self {
        Self {
            edit,
            section: Section::Looks,
            last: Panel::ALL.map(|panel| panel.sections()[0]),
            tool: Tool::LookStrength,
            sheet: None,
            mode: None,
            undo: Vec::new(),
            redo: Vec::new(),
            before: None,
            turn: 0,
        }
    }

    pub fn panel(&self) -> Panel {
        self.section.panel()
    }

    /// Opens a tab at the section that was last open there.
    pub fn select_panel(&mut self, panel: Panel) {
        self.select_section(self.last[panel as usize]);
    }

    pub fn select_section(&mut self, section: Section) {
        self.section = section;
        self.last[section.panel() as usize] = section;
    }

    /// Opens the same place of the menu as for another photo.
    pub fn stay_at(&mut self, other: &Self) {
        self.section = other.section;
        self.last = other.last;
        self.tool = other.tool;
    }

    /// The slider that shows, if there is one to move.
    pub fn slider(&self) -> Option<Tool> {
        self.section.slider(&self.edit, self.tool)
    }

    /// Takes back what was changed in a section since its look was chosen.
    pub fn reset(&mut self, section: Section) {
        self.commit(section.reset(&self.edit, &self.edit.untouched()));
    }

    pub fn select_tool(&mut self, tool: Tool) {
        match tool {
            Tool::Curves => {
                self.mode = Some(Mode::Curves {
                    points: self.edit.curves,
                    channel: 0,
                });
            }
            Tool::WhiteBalance => {
                self.mode = Some(Mode::Balance {
                    point: None,
                    sample: None,
                });
            }
            _ => self.tool = tool,
        }
    }

    /// Chooses a look, whose print is always another one. Choosing the same look again changes nothing
    /// else.
    pub fn select_look(&mut self, look: usize) {
        let mut edit = if self.edit.look() == Some(look) {
            self.edit.clone()
        } else {
            self.edit.with_look(look)
        };
        if edit.paper > 0 {
            self.turn = self.turn.max(edit.mounted.turn()).wrapping_add(1);
            edit.mounted.roll(self.turn);
        }
        self.commit(edit);
    }

    pub fn select_stock(&mut self, stock: usize) {
        self.commit(self.edit.clone().with_stock(stock));
        self.tool = Tool::StockStrength;
        self.sheet = None;
    }

    pub fn select_paper(&mut self, paper: usize) {
        let mut edit = self.edit.clone();
        edit.paper = paper;
        self.commit(edit);
        self.tool = Tool::PaperStrength;
        self.sheet = None;
    }

    /// Folds the print. The same fold again misses in another way.
    pub fn fold(&mut self, folds: u32) {
        let mut edit = self.edit.clone();
        if folds > 0 {
            edit.mounted.folded = edit.mounted.folded.wrapping_add(1);
        }
        edit.mounted.folds = folds;
        self.commit(edit);
        self.tool = Tool::FoldWear;
        self.sheet = None;
    }

    /// Keeps the print like this for years. The same choice again damages it in other places.
    pub fn set_aging(&mut self, aging: u32) {
        let mut edit = self.edit.clone();
        if aging > 0 && aging == edit.mounted.aging {
            edit.mounted.aging_turn = edit.mounted.aging_turn.wrapping_add(1);
        }
        edit.mounted.aging = aging;
        if aging > 0 && edit.get(Tool::Age) == 0.0 {
            // Otherwise the choice would show nothing.
            edit.set(Tool::Age, Tool::Age.spec().initial);
        }
        self.commit(edit);
        self.tool = Tool::Age;
        self.sheet = None;
    }

    /// Tears the print this many times, always in other places and other ways.
    pub fn tear(&mut self, count: f32) {
        self.edit.set(Tool::Tears, count);
        self.edit.mounted.torn = self.edit.mounted.torn.wrapping_add(1);
    }

    pub fn crop(&mut self) {
        self.mode = Some(Mode::Crop {
            geometry: self.edit.geometry,
            tool: Tool::Straighten,
        });
    }

    /// Leaves the open tool without its draft.
    pub fn cancel(&mut self) {
        self.mode = None;
    }

    fn record(&mut self, previous: Edit) {
        self.undo.push(previous);
        if self.undo.len() > HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn commit(&mut self, edit: Edit) {
        if edit != self.edit {
            let previous = std::mem::replace(&mut self.edit, edit);
            self.record(previous);
        }
    }

    pub fn begin(&mut self) {
        self.before = Some(self.edit.clone());
    }

    /// Everything since [Self::begin] becomes one undo step.
    pub fn finish(&mut self) {
        if let Some(previous) = self.before.take()
            && previous != self.edit
        {
            self.record(previous);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        self.before = None;
        if let Some(edit) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.edit, edit));
        }
    }

    pub fn redo(&mut self) {
        self.before = None;
        if let Some(edit) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.edit, edit));
        }
    }

    pub fn can_apply(&self) -> bool {
        !matches!(self.mode, None | Some(Mode::Balance { sample: None, .. }))
    }

    pub fn apply(&mut self) {
        let mut edit = self.edit.clone();
        match self.mode {
            Some(Mode::Crop { geometry, .. }) => edit.geometry = geometry,
            Some(Mode::Curves { points, .. }) => edit.curves = points,
            Some(Mode::Balance {
                sample: Some(sample),
                ..
            }) => edit.balance = sample.gains,
            _ => return,
        }
        self.mode = None;
        self.commit(edit);
    }

    pub fn reset_curve(&mut self) {
        if let Some(Mode::Curves { points, channel }) = &mut self.mode {
            points[*channel] = NEUTRAL_CURVE;
        }
    }

    /// The edit with the open tool's draft, for the preview.
    pub fn preview(&self) -> Edit {
        let mut edit = self.edit.clone();
        match self.mode {
            Some(Mode::Curves { points, .. }) => edit.curves = points,
            Some(Mode::Balance {
                sample: Some(sample),
                ..
            }) => edit.balance = sample.gains,
            _ => {}
        }
        edit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_drag_is_one_undo_step() {
        let mut state = State::new(Edit::default());
        state.begin();
        for step in 1..=10 {
            state.edit.set(Tool::Exposure, step as f32 / 10.0);
        }
        state.finish();
        state.undo();
        assert_eq!(state.edit, Edit::default());
        assert!(!state.can_undo());
        state.redo();
        assert_eq!(state.edit.get(Tool::Exposure), 1.0);
    }

    #[test]
    fn a_draft_changes_the_edit_only_when_applied() {
        let mut state = State::new(Edit::default());
        state.crop();
        let turned = Geometry {
            turns: 1,
            ..Default::default()
        };
        if let Some(Mode::Crop { geometry, .. }) = &mut state.mode {
            *geometry = turned;
        }
        assert_eq!(state.edit, Edit::default());
        state.apply();
        assert_eq!(state.edit.geometry, turned);
        state.undo();
        assert_eq!(state.edit, Edit::default());
    }
}
