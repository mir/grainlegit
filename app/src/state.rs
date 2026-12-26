//! The open photo's edit, its history, and the drafts of tools that need Apply.

use crate::edit::{Edit, NEUTRAL_CURVE, Tool};
use crate::geometry::Geometry;
use grainlegit_renderer::Sample;

const HISTORY: usize = 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Panel {
    Looks,
    Lens,
    Film,
    Print,
    Adjust,
}

impl Panel {
    pub const ALL: [Self; 5] = [
        Self::Looks,
        Self::Lens,
        Self::Film,
        Self::Print,
        Self::Adjust,
    ];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sheet {
    Stock,
    Format,
    Filter,
    Paper,
    Folds,
    Ground,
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
    pub panel: Panel,
    pub tool: Tool,
    pub sheet: Option<Sheet>,
    pub mode: Option<Mode>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// The edit before a slider moved.
    before: Option<Edit>,
}

impl State {
    pub fn new(edit: Edit) -> Self {
        Self {
            edit,
            panel: Panel::Looks,
            tool: Tool::LookStrength,
            sheet: None,
            mode: None,
            undo: Vec::new(),
            redo: Vec::new(),
            before: None,
        }
    }

    pub fn select_panel(&mut self, panel: Panel) {
        self.panel = panel;
        self.tool = match panel {
            Panel::Lens => Tool::LensAperture,
            Panel::Film if self.edit.stock > 0 => Tool::StockStrength,
            Panel::Film => Tool::CameraExposure,
            Panel::Print if self.edit.paper > 0 => Tool::PaperStrength,
            Panel::Print => Tool::PaperContrast,
            Panel::Looks => Tool::LookStrength,
            Panel::Adjust => Tool::Exposure,
        };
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

    pub fn select_stock(&mut self, stock: usize) {
        self.commit(self.edit.clone().with_stock(stock));
        self.tool = if stock == 0 {
            Tool::CameraExposure
        } else {
            Tool::StockStrength
        };
        self.sheet = None;
    }

    pub fn select_paper(&mut self, paper: usize) {
        let mut edit = self.edit.clone();
        // Since model 3, only papers, development and the lens have changed, and since model 5 only
        // papers and the lens, so a new sheet can be a current one if that leaves the film alone.
        let same_film =
            edit.film_model >= 5 || edit.film_model >= 3 && edit.get(Tool::Development) == 0.0;
        if same_film && edit.paper != paper {
            // The last model with the older lens has the current papers, but not the current cloth.
            let older = edit.has_older_lens();
            edit = edit.updated();
            if older {
                edit.film_model = 6;
            }
        }
        edit.paper = paper;
        self.commit(edit);
        self.select_panel(Panel::Print);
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
        self.tool = if folds > 0 {
            Tool::FoldWear
        } else {
            Tool::Border
        };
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

    pub fn set_look_strength(&mut self, strength: f32) {
        // From where the drag began, so that passing through zero does not lose any changes.
        let start = self.before.as_ref().unwrap_or(&self.edit);
        self.edit = start.with_look_strength(strength);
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
