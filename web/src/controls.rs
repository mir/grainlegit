//! The edit as the page shows it, and what its controls do.

use crate::editor::Inner;
use grainlegit_app::controls::{chip_title, controls};
use grainlegit_app::edit::{Edit, FORMATS, Tool, paper_name, stock_name};
use grainlegit_app::geometry::{Geometry, RATIOS};
use grainlegit_app::looks::LOOKS;
use grainlegit_app::state::Panel;
use grainlegit_renderer::{BorderStyle, FILTERS, FOLDS, GROUNDS, PAPERS, negative_stocks};
use serde_json::{Value, json};

const CROP: [Tool; 3] = [Tool::Straighten, Tool::Horizontal, Tool::Vertical];

pub fn menu() -> Value {
    json!({
        "look": LOOKS.iter().map(|look| look.name).collect::<Vec<_>>(),
        "stock": (0..=negative_stocks().len()).map(stock_name).collect::<Vec<_>>(),
        "paper": (0..=PAPERS.len()).map(paper_name).collect::<Vec<_>>(),
        "format": FORMATS.map(|(name, _)| name),
        "filter": FILTERS.iter().map(|filter| filter.name).collect::<Vec<_>>(),
        "folds": FOLDS,
        "ground": GROUNDS.map(|(name, _)| name),
        "ratio": RATIOS,
    })
}

fn find(name: &str) -> Option<Tool> {
    Tool::ALL
        .iter()
        .copied()
        .find(|tool| tool.spec().name == name)
}

/// The value of a tool, some of which belong to the crop.
fn value(edit: &Edit, tool: Tool) -> f32 {
    match tool {
        Tool::Straighten => edit.geometry.straighten,
        Tool::Horizontal => edit.geometry.horizontal,
        Tool::Vertical => edit.geometry.vertical,
        _ => edit.get(tool),
    }
}

fn slider(edit: &Edit, tool: Tool, title: &str) -> Value {
    let (value, top) = (value(edit, tool), edit.top(tool));
    json!({
        "tool": tool.spec().name,
        "title": title,
        "text": tool.display(value),
        "position": tool.position(value, top),
        "usual": tool.position(edit.initial(tool), top),
        "steps": tool.stops(top),
    })
}

pub fn state(inner: &Inner) -> Value {
    let edit = &inner.state.edit;
    let film = edit.native().film;
    let panel = |panel: Panel, first: Option<(Tool, &'static str)>| -> Vec<Value> {
        first
            .into_iter()
            .chain(controls(edit, panel))
            // The page has no curves and no picker for the white balance.
            .filter(|(tool, _)| !matches!(tool, Tool::Curves | Tool::WhiteBalance))
            .filter(|(tool, _)| *tool != Tool::CoarseFraction || !edit.stock_grain_mix)
            .map(|(tool, title)| slider(edit, tool, title))
            .collect()
    };
    let mut mount = Vec::new();
    if film.mounts() {
        mount.push(Tool::Border);
        if edit.get(Tool::Border) > 0.0 {
            mount.push(Tool::Tears);
        }
    }
    let folded = film.creases() && edit.mounted.folds > 0;
    if folded {
        mount.extend([Tool::FoldThickness, Tool::FoldWear]);
    }
    let mount: Vec<_> = mount
        .into_iter()
        .map(|tool| slider(edit, tool, chip_title(tool)))
        .collect();
    let bordered = film.mounts() && edit.get(Tool::Border) > 0.0;
    let style = film
        .border_style()
        .filter(|_| bordered)
        .map(|style| match style {
            BorderStyle::Carrier => "Black film border",
            BorderStyle::Brushed => "Brushed edge",
        });
    let crop = inner.layouts().map(|(whole, crop)| {
        let [left, top] = [0, 1].map(|axis| crop.origin[axis] - whole.origin[axis]);
        json!({
            "whole": whole.output,
            "rect": [left, top, f64::from(crop.output[0]), f64::from(crop.output[1])],
            "turns": edit.geometry.turns,
            "flipX": edit.geometry.flip_x,
            "flipY": edit.geometry.flip_y,
        })
    });
    // What the previews of each kind depend on.
    let mut blank = edit.clone();
    blank.paper = 0;
    json!({
        "frame": inner.frame(),
        "undo": inner.state.can_undo(),
        "redo": inner.state.can_redo(),
        "look": edit.look(),
        "stock": edit.stock,
        "paper": edit.paper,
        "format": edit.format,
        "filter": edit.is_mono().then_some(edit.filter),
        "folds": film.creases().then_some(edit.mounted.folds),
        "ground": (bordered || folded).then_some(edit.mounted.ground),
        "ratio": edit.geometry.ratio,
        "border": style.map(|name| json!({"name": name, "on": edit.mounted.exposed})),
        "crop": crop,
        "keys": {
            "look": edit.with_look(0).save().to_string(),
            "stock": edit.clone().with_stock(0).save().to_string(),
            "paper": blank.save().to_string(),
        },
        "sliders": {
            "look": edit.look().map(|_| slider(edit, Tool::LookStrength, "Strength")),
            "lens": panel(Panel::Lens, None),
            "film": panel(Panel::Film, (edit.stock > 0).then_some((Tool::StockStrength, "Stock strength"))),
            "print": panel(Panel::Print, (edit.paper > 0).then_some((Tool::PaperStrength, "Paper strength"))),
            "mount": mount,
            "adjust": panel(Panel::Adjust, None),
            "crop": CROP.map(|tool| slider(edit, tool, tool.spec().title)),
        },
    })
}

/// The edit with another look, film or paper, for its preview.
pub fn choice(edit: &Edit, kind: &str, index: usize) -> Edit {
    let mut edit = edit.clone();
    match kind {
        "look" if index < LOOKS.len() => edit.with_look(index),
        "stock" if index <= negative_stocks().len() => {
            edit = edit.with_stock(index);
            if index > 0 {
                // At full strength the stocks are easy to tell apart.
                edit.set(Tool::StockStrength, edit.top(Tool::StockStrength));
            }
            edit
        }
        "paper" if index <= PAPERS.len() => {
            edit.paper = index;
            edit
        }
        _ => edit,
    }
}

pub fn choose(inner: &mut Inner, kind: &str, index: usize) {
    let frame = inner.layouts().map(|(_, crop)| crop.output);
    let state = &mut inner.state;
    let mut edit = state.edit.clone();
    match kind {
        "undo" => return state.undo(),
        "redo" => return state.redo(),
        "stock" if index <= negative_stocks().len() => return state.select_stock(index),
        "paper" if index <= PAPERS.len() => return state.select_paper(index),
        "folds" if index < FOLDS.len() => return state.fold(index as u32),
        "look" if index < LOOKS.len() => edit = edit.with_look(index),
        "format" if index < FORMATS.len() => edit.format = index,
        "filter" if index < FILTERS.len() => edit.filter = index,
        "ground" if index < GROUNDS.len() => edit.mounted.ground = index as u32,
        "ratio" if index < RATIOS.len() => {
            // The largest crop of this shape.
            edit.geometry = Geometry {
                ratio: index,
                size: [1.0; 2],
                center: [0.5; 2],
                ..edit.geometry
            };
        }
        "border" => edit.mounted.exposed ^= true,
        "grain" => edit = edit.auto_grain(frame.unwrap_or([1, 1])),
        "turn" => {
            let geometry = &mut edit.geometry;
            geometry.turns = (geometry.turns + 1) % 4;
            geometry.size.reverse();
            // Clockwise, the top goes to the right.
            geometry.center = [1.0 - geometry.center[1], geometry.center[0]];
        }
        "flipX" => edit.geometry.flip_x ^= true,
        "flipY" => edit.geometry.flip_y ^= true,
        "uncrop" => edit.geometry = Geometry::default(),
        "clear" => edit = Edit::default(),
        _ => return,
    }
    state.commit(edit);
}

pub fn slide(inner: &mut Inner, tool: &str, position: f32) {
    let Some(tool) = find(tool) else {
        return;
    };
    let state = &mut inner.state;
    let value = tool.value_at(position, state.edit.top(tool));
    let photo = inner.size();
    set(inner, tool, value, photo);
}

pub fn reset(inner: &mut Inner, tool: &str) {
    let Some(tool) = find(tool) else {
        return;
    };
    let value = inner.state.edit.initial(tool);
    let photo = inner.size();
    inner.state.begin();
    set(inner, tool, value, photo);
    inner.state.finish();
}

fn set(inner: &mut Inner, tool: Tool, value: f32, photo: Option<[u32; 2]>) {
    let state = &mut inner.state;
    match tool {
        Tool::LookStrength => state.set_look_strength(value),
        Tool::Tears if value != state.edit.get(tool) => state.tear(value),
        Tool::Straighten => {
            if let Some(photo) = photo {
                state.edit.geometry = state.edit.geometry.straightened(photo, value);
            }
        }
        Tool::Horizontal => state.edit.geometry.horizontal = value,
        Tool::Vertical => state.edit.geometry.vertical = value,
        _ => state.edit.set(tool, value),
    }
}
