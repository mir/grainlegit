//! The open photo's edit, its history, and the drafts of tools that need Apply.

use crate::edit::{Edit, NEUTRAL_CURVE, Tool};
use crate::geometry::Geometry;
use crate::retouch::Retouch;
use crate::selection::Selection;
use std::sync::atomic::{AtomicU64, Ordering};

const HISTORY: usize = 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Panel {
    Lens,
    Film,
    Adjust,
}

impl Panel {
    pub const ALL: [Self; 3] = [Self::Lens, Self::Film, Self::Adjust];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sheet {
    Stock,
    Format,
    Ratio,
    Save,
    /// The licence of OSOR.
    License,
}

/// Colour of a tapped area, and the gains that make it neutral.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub color: [f32; 3],
    pub gains: [f32; 3],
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
    /// With [State::erase].
    Erase,
}

/// What a finger does while erasing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Brush {
    /// A tap selects an object.
    Tap,
    Add,
    Subtract,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Work {
    Finding,
    Removing,
    /// The first fill shows already.
    Refining,
}

pub struct Erase {
    /// Tells apart the answers to this one and to others.
    pub number: u64,
    pub selection: Selection,
    /// What is removed so far.
    pub draft: Vec<Retouch>,
    pub brush: Brush,
    /// Radius of the brush, in dp.
    pub radius: f32,
    pub work: Option<Work>,
}

impl Erase {
    pub fn idle(&self) -> bool {
        self.work.is_none() && !self.selection.painting()
    }

    pub fn can_undo(&self) -> bool {
        self.idle() && (self.selection.can_undo() || !self.draft.is_empty())
    }

    /// Takes back the last change of the selection, or else the last removal.
    pub fn undo(&mut self) {
        if !self.can_undo() {
        } else if self.selection.can_undo() {
            self.selection.undo();
        } else {
            self.draft.pop();
        }
    }

    /// The last removal, if parts of it can be turned off to compare.
    pub fn refined(&mut self) -> Option<&mut Retouch> {
        let last = self.draft.last_mut();
        last.filter(|last| last.detail.is_some() || last.grain.is_some())
    }
}

pub struct State {
    pub edit: Edit,
    pub panel: Panel,
    pub tool: Tool,
    pub sheet: Option<Sheet>,
    pub mode: Option<Mode>,
    pub erase: Option<Erase>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// The edit before a slider moved.
    before: Option<Edit>,
}

impl State {
    pub fn new(edit: Edit) -> Self {
        Self {
            edit,
            panel: Panel::Adjust,
            tool: Tool::Exposure,
            sheet: None,
            mode: None,
            erase: None,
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

    pub fn crop(&mut self) {
        self.mode = Some(Mode::Crop {
            geometry: self.edit.geometry,
            tool: Tool::Straighten,
        });
    }

    /// Starts to remove things from an edited frame of this size.
    pub fn start_erasing(&mut self, frame: [u32; 2], can_select: bool) {
        static LAST: AtomicU64 = AtomicU64::new(0);
        self.mode = Some(Mode::Erase);
        self.erase = Some(Erase {
            number: LAST.fetch_add(1, Ordering::Relaxed) + 1,
            selection: Selection::new(frame),
            draft: self.edit.retouches.clone(),
            brush: if can_select { Brush::Tap } else { Brush::Add },
            radius: Tool::BrushSize.spec().initial,
            work: None,
        });
    }

    /// Leaves the open tool without its draft.
    pub fn cancel(&mut self) {
        self.mode = None;
        self.erase = None;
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
        let working = self.erase.as_ref().is_some_and(|erase| !erase.idle());
        !working && !matches!(self.mode, None | Some(Mode::Balance { sample: None, .. }))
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
            Some(Mode::Erase) => {
                edit.retouches = self.erase.take().map_or(edit.retouches, |e| e.draft);
            }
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
        if let Some(erase) = &self.erase {
            edit.retouches.clone_from(&erase.draft);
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
