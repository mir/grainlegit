//! Photos by day: those of the phone, which are the home screen, or those of a camera.

use crate::canvas::*;
use crate::haptics::Haptic;
use crate::icons::Icon;
use crate::import::Status;
use crate::motion::Scroll;
use crate::scene::{Paint, Rect};
use crate::ui::{Action, Target};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Sides of the square pictures, and how many of them the GPU holds.
pub const PICTURE_EDGE: u32 = 320;
pub const PICTURES: u32 = 128;
const COLUMNS: usize = 4;

/// How much of the phone's photos the app may see. It always sees those it saved.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Access {
    #[default]
    None,
    Partial,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub id: i64,
    /// Local days since 1970.
    pub day: i64,
}

/// A picture to load into a layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wanted {
    pub id: i64,
    pub layer: u32,
}

#[derive(Clone, Copy)]
struct Slot {
    layer: u32,
    ready: bool,
    /// The last layout that showed it.
    used: u64,
}

/// A finger that picks every photo between where it started and where it is.
struct Sweep {
    anchor: usize,
    current: usize,
    /// What was picked before.
    base: HashSet<i64>,
    /// Whether it picks photos, or drops them.
    adding: bool,
    at: [f32; 2],
}

enum Row {
    /// Room above the first row.
    Top,
    Access,
    Text(&'static str),
    /// How it goes with the camera.
    Status,
    /// The day and its photos.
    Day(i64, Range<usize>),
    Shots(Range<usize>),
}

#[derive(Default)]
pub struct Gallery {
    /// The camera whose photos these are, if they are not the phone's. They are only for picking.
    camera: Option<Status>,
    access: Access,
    /// The latest first. None until they are read.
    photos: Option<Vec<Shot>>,
    /// These get a dot, or those of a camera that are on the phone already a mark.
    edited: Vec<i64>,
    today: i64,
    pub scroll: Scroll,
    /// How much room the last layout left for the buttons above the photos.
    headroom: f32,
    slots: HashMap<i64, Slot>,
    wanted: Vec<Wanted>,
    layouts: u64,

    /// The picked photos, while picking.
    picked: Option<HashSet<i64>>,
    sweep: Option<Sweep>,
    /// The photos of the last layout and where they were.
    cells: Vec<(Rect, usize)>,
    size: [f32; 2],
    insets: [f32; 2],
    density: f32,
    /// Where the photos of a day were taken. None for days that are not known or still searched.
    places: HashMap<i64, Option<String>>,
    unplaced: Vec<(i64, Vec<i64>)>,
    /// Whether a finger holds the bar at the side, and for how long nothing moved.
    jumping: bool,
    rest: f32,
    /// Where the list was at the last step.
    last: f32,
}

/// The bar at the side shows for this long after the last movement, and for this many rows.
const BAR_TIME: f32 = 1.5;
const BAR_ITEMS: usize = 200;
const BAR_HEIGHT: f32 = 48.0;

/// "Today", "3 May" or "3 May 2025".
fn day_label(day: i64, today: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (year, month, date) = civil(day);
    let name = MONTHS[month as usize - 1];
    match today - day {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ if civil(today).0 == year => format!("{date} {name}"),
        _ => format!("{date} {name} {year}"),
    }
}

/// Year, month and day of the month, from days since 1970.
pub fn civil(day: i64) -> (i64, i64, i64) {
    // Counts from 1 March 0000, so that leap days come last.
    let day = day + 719_468;
    let era = day.div_euclid(146_097);
    let of_era = day.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let date = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    (year, month, date)
}

/// Days since 1970, the reverse of [civil].
pub fn day_number(year: i64, month: i64, date: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let month = (month + 9) % 12;
    let of_year = (153 * month + 2) / 5 + date - 1;
    let days = 365 * year + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    days + of_year - 719_468
}

/// The round mark on something that can be picked.
fn lay_out_mark(canvas: &mut Canvas<Target>, center: [f32; 2], picked: bool) {
    let size = canvas.dp(22.0);
    let mark = Rect::around(center, size, size);
    if picked {
        canvas.fill(mark, size, ACCENT);
        canvas.icon(Icon::Check, center, 15.0, DARK);
    } else {
        canvas.fill(mark, size, [0.0, 0.0, 0.0, 0.2]);
        let ring = Paint::Ring(canvas.dp(1.5));
        canvas.paint(mark, size, [1.0, 1.0, 1.0, 0.9], ring);
    }
}

/// Scales the middle of an RGBA picture to a square of [PICTURE_EDGE].
pub fn square(rgba: &[u8], [width, height]: [u32; 2]) -> Vec<u8> {
    let side = width.min(height);
    let [left, top] = [(width - side) / 2, (height - side) / 2];
    let at = |x: u32, y: u32| {
        let index = ((top + y) * width + left + x) as usize * 4;
        &rgba[index..index + 4]
    };
    // For each pixel of the result, two pixels of the picture and the share of the second.
    let places: Vec<_> = (0..PICTURE_EDGE)
        .map(|i| {
            let place = (i as f32 + 0.5) * side as f32 / PICTURE_EDGE as f32 - 0.5;
            let place = place.clamp(0.0, (side - 1) as f32);
            let low = place as u32;
            (low, (low + 1).min(side - 1), place.fract())
        })
        .collect();
    let mut result = Vec::with_capacity((PICTURE_EDGE * PICTURE_EDGE * 4) as usize);
    for &(y0, y1, v) in &places {
        for &(x0, x1, u) in &places {
            let [a, b, c, d] = [at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1)];
            for i in 0..4 {
                let mix = |a: u8, b: u8, t: f32| f32::from(a) + (f32::from(b) - f32::from(a)) * t;
                let [above, below] = [mix(a[i], b[i], u), mix(c[i], d[i], u)];
                result.push((above + (below - above) * v).round() as u8);
            }
        }
    }
    result
}

impl Gallery {
    /// For the photos of a camera.
    pub fn of_camera() -> Self {
        Self {
            camera: Some(Status::default()),
            picked: Some(HashSet::new()),
            ..Self::default()
        }
    }

    pub fn set_status(&mut self, status: Status) {
        self.camera = Some(status);
    }

    /// The name of the camera, once it is connected.
    pub fn camera(&self) -> Option<&str> {
        match &self.camera {
            Some(Status::Ready(name)) => Some(name),
            _ => None,
        }
    }

    pub fn today(&self) -> i64 {
        self.today
    }

    /// Another gallery uses the layers now, so all pictures have to load again.
    pub fn forget_all(&mut self) {
        self.slots.clear();
        self.wanted.clear();
    }

    pub fn set_photos(&mut self, access: Access, photos: Vec<Shot>, today: i64) {
        if self.access != access {
            // Without access there were no places either.
            self.places.clear();
        }
        self.access = access;
        if let Some(picked) = &mut self.picked {
            let there: HashSet<i64> = photos.iter().map(|shot| shot.id).collect();
            picked.retain(|id| there.contains(id));
        }
        if self.photos.is_none() {
            self.rest = BAR_TIME;
        }
        // It counts photos, which may have moved.
        self.sweep = None;
        self.photos = Some(photos);
        self.today = today;
    }

    /// All photos, the latest first.
    pub fn ids(&self) -> Vec<i64> {
        self.photos.iter().flatten().map(|shot| shot.id).collect()
    }

    pub fn set_edited(&mut self, edited: Vec<i64>) {
        self.edited = edited;
    }

    /// The picture of a photo whose file changed has to load again.
    pub fn forget(&mut self, id: i64) {
        self.slots.remove(&id);
    }

    pub fn set_place(&mut self, day: i64, place: Option<String>) {
        self.places.insert(day, place);
    }

    /// Days whose place a layout asked for since the last call, with their photos.
    pub fn take_unplaced(&mut self) -> Vec<(i64, Vec<i64>)> {
        std::mem::take(&mut self.unplaced)
    }

    // Picking.

    pub fn picking(&self) -> bool {
        self.picked.is_some()
    }

    /// How many photos are picked, and how many there are.
    pub fn picked_count(&self) -> (usize, usize) {
        let picked = self.picked.as_ref().map_or(0, HashSet::len);
        (picked, self.photos.as_ref().map_or(0, Vec::len))
    }

    /// The picked photos, the latest first.
    pub fn picked(&self) -> Vec<i64> {
        let Some(picked) = &self.picked else {
            return Vec::new();
        };
        let mut ids = self.ids();
        ids.retain(|id| picked.contains(id));
        ids
    }

    pub fn stop_picking(&mut self) {
        self.picked = None;
        self.sweep = None;
    }

    pub fn pick(&mut self, id: i64) {
        if let Some(picked) = &mut self.picked
            && !picked.remove(&id)
        {
            picked.insert(id);
        }
    }

    pub fn pick_all(&mut self, all: bool) {
        let ids = if all { self.ids() } else { Vec::new() };
        self.picked = Some(ids.into_iter().collect());
    }

    /// Picks a whole day, or drops it if it was whole.
    pub fn pick_day(&mut self, day: i64) {
        let photos = self.photos.iter().flatten();
        let ids: Vec<i64> = photos.filter(|s| s.day == day).map(|s| s.id).collect();
        if let Some(picked) = &mut self.picked {
            if ids.iter().all(|id| picked.contains(id)) {
                picked.retain(|id| !ids.contains(id));
            } else {
                picked.extend(ids);
            }
        }
    }

    /// The photo at a point of the last layout. Cells reach halfway into the gaps around them.
    fn photo_at(&self, at: [f32; 2]) -> Option<usize> {
        let slack = -self.density - 1.0;
        let mut cells = self.cells.iter();
        let found = cells.find(|(rect, _)| rect.inset(slack, slack).contains(at));
        found.map(|(_, index)| *index)
    }

    /// Starts picking with a finger that rested on a photo. Returns whether there is one.
    pub fn start_sweep(&mut self, at: [f32; 2]) -> bool {
        let Some(index) = self.photo_at(at) else {
            return false;
        };
        let id = self.photos.as_ref().map(|photos| photos[index].id);
        let base = self.picked.clone().unwrap_or_default();
        self.sweep = Some(Sweep {
            anchor: index,
            current: index,
            adding: id.is_some_and(|id| !base.contains(&id)),
            base,
            at,
        });
        self.apply_sweep();
        true
    }

    /// Returns whether this changed what is picked.
    fn apply_sweep(&mut self) -> bool {
        let (Some(sweep), Some(photos)) = (&self.sweep, &self.photos) else {
            return false;
        };
        let range = sweep.anchor.min(sweep.current)..=sweep.anchor.max(sweep.current);
        let mut next = sweep.base.clone();
        for shot in &photos[range] {
            if sweep.adding {
                next.insert(shot.id);
            } else {
                next.remove(&shot.id);
            }
        }
        let changed = self.picked.as_ref() != Some(&next);
        self.picked = Some(next);
        changed
    }

    pub fn sweep(&mut self, at: [f32; 2]) -> Option<Haptic> {
        let index = self.photo_at(at);
        let sweep = self.sweep.as_mut()?;
        sweep.at = at;
        let index = index.filter(|index| *index != sweep.current)?;
        sweep.current = index;
        self.apply_sweep().then_some(Haptic::Tick)
    }

    pub fn end_sweep(&mut self) {
        self.sweep = None;
    }

    /// Pixels a second that a sweep near the top or bottom scrolls.
    fn sweep_speed(&self) -> f32 {
        let Some(sweep) = &self.sweep else {
            return 0.0;
        };
        let fastest = 2160.0 * self.density;
        let top = self.insets[0] + 64.0 * self.density;
        let bottom = self.insets[1] + 96.0 * self.density;
        let above = top - sweep.at[1];
        let below = sweep.at[1] - (self.size[1] - bottom);
        if above > 0.0 {
            -fastest * (above / top).clamp(0.2, 1.0)
        } else if below > 0.0 {
            fastest * (below / bottom).clamp(0.2, 1.0)
        } else {
            0.0
        }
    }

    // The bar at the side.

    /// Where the bar moves, if it shows.
    fn track(&self) -> Option<Rect> {
        let shots = self.photos.as_ref().map_or(0, Vec::len);
        let shows = shots >= BAR_ITEMS && self.rest < BAR_TIME;
        let top = self.insets[0] + 8.0 * self.density;
        let bottom = self.size[1] - self.insets[1] - self.footroom() * self.density;
        let width = 36.0 * self.density;
        let track = Rect::new(self.size[0] - width, top, width, bottom - top);
        (shows && self.scroll.limit > 0.0).then_some(track)
    }

    /// Room under the photos, in dp. The buttons for picked photos need more.
    fn footroom(&self) -> f32 {
        // The button for the camera needs some too.
        if self.picking() { 96.0 } else { 76.0 }
    }

    /// Scrolls to where a finger holds the bar.
    pub fn jump(&mut self, y: f32) {
        let Some(track) = self.track() else {
            return;
        };
        self.jumping = true;
        self.rest = 0.0;
        let bar = BAR_HEIGHT * self.density;
        let share = (y - track.y - bar / 2.0) / (track.height - bar).max(1.0);
        let scroll = &mut self.scroll;
        scroll.hold();
        scroll.offset = share.clamp(0.0, 1.0) * scroll.limit;
    }

    pub fn end_jump(&mut self) {
        self.jumping = false;
    }

    /// `held` is whether a finger drags the photos.
    pub fn step(&mut self, seconds: f32, small: f32, held: bool) -> Option<Haptic> {
        self.scroll.step(seconds, small, held);
        let offset = self.scroll.offset;
        self.rest += seconds;
        if std::mem::replace(&mut self.last, offset) != offset || self.jumping {
            self.rest = 0.0;
        }
        let speed = self.sweep_speed();
        if speed == 0.0 {
            return None;
        }
        let scroll = &mut self.scroll;
        scroll.offset = (scroll.offset + speed * seconds).clamp(0.0, scroll.limit);
        let at = self.sweep.as_ref()?.at;
        self.sweep(at)
    }

    /// Whether something changes with time.
    pub fn animating(&self) -> bool {
        self.scroll.moving() || self.track().is_some() || self.sweep_speed() != 0.0
    }

    /// The pictures that a layout asked for since the last call.
    pub fn take_wanted(&mut self) -> Vec<Wanted> {
        std::mem::take(&mut self.wanted)
    }

    /// Returns whether the layer still waits for this picture.
    pub fn loaded(&mut self, picture: Wanted) -> bool {
        match self.slots.get_mut(&picture.id) {
            Some(slot) if slot.layer == picture.layer => {
                slot.ready = true;
                true
            }
            _ => false,
        }
    }

    /// The layer with a photo's picture, if it is there. Otherwise asks for it.
    fn picture(&mut self, id: i64) -> Option<u32> {
        if let Some(slot) = self.slots.get_mut(&id) {
            slot.used = self.layouts;
            return slot.ready.then_some(slot.layer);
        }
        let layer = if (self.slots.len() as u32) < PICTURES {
            let mut taken = [false; PICTURES as usize];
            for slot in self.slots.values() {
                taken[slot.layer as usize] = true;
            }
            taken.iter().position(|taken| !taken)? as u32
        } else {
            let (&oldest, slot) = self.slots.iter().min_by_key(|(_, slot)| slot.used)?;
            if slot.used == self.layouts {
                return None;
            }
            let layer = slot.layer;
            self.slots.remove(&oldest);
            layer
        };
        let used = self.layouts;
        self.slots.insert(
            id,
            Slot {
                layer,
                ready: false,
                used,
            },
        );
        self.wanted.push(Wanted { id, layer });
        None
    }

    fn rows(&self) -> (Vec<Row>, Vec<i64>) {
        let mut rows = vec![Row::Top];
        if !matches!(self.camera, None | Some(Status::Ready(_))) {
            rows.push(Row::Status);
        }
        let Some(photos) = &self.photos else {
            return (rows, Vec::new());
        };
        if self.camera.is_some() {
            if photos.is_empty() && self.camera().is_some() {
                rows.push(Row::Text("No JPEG photos on the camera."));
            }
        } else if self.access != Access::Full {
            rows.push(Row::Access);
        } else if photos.is_empty() {
            rows.push(Row::Text("No photos on this phone yet."));
        }
        let mut start = 0;
        for day in photos.chunk_by(|a, b| a.day == b.day) {
            let end = start + day.len();
            rows.push(Row::Day(day[0].day, start..end));
            for first in (start..end).step_by(COLUMNS) {
                rows.push(Row::Shots(first..(first + COLUMNS).min(end)));
            }
            start = end;
        }
        (rows, self.ids())
    }

    pub(crate) fn lay_out(
        &mut self,
        canvas: &mut Canvas<Target>,
        [width, height]: [f32; 2],
        insets: [f32; 2],
    ) {
        self.layouts += 1;
        self.size = [width, height];
        self.insets = insets;
        self.density = canvas.density;
        self.cells.clear();
        let gap = canvas.dp(2.0);
        let cell = (width - gap * (COLUMNS - 1) as f32) / COLUMNS as f32;
        let (rows, ids) = self.rows();
        // The buttons for picking cover the first rows, unless there is room to pull them down.
        let headroom = canvas.dp(if self.picking() { 52.0 } else { 0.0 });
        let row_height = |row: &Row| match row {
            Row::Top => insets[0] + canvas.dp(4.0) + headroom,
            Row::Access => canvas.dp(112.0),
            Row::Text(_) => canvas.dp(48.0),
            Row::Status => canvas.dp(36.0 + 22.0 * self.explained().1.len() as f32 + 24.0),
            Row::Day(..) => canvas.dp(32.0),
            Row::Shots(_) => cell + gap,
        };
        let heights: Vec<f32> = rows.iter().map(row_height).collect();
        let content = heights.iter().sum::<f32>() + insets[1] + canvas.dp(self.footroom());
        let settled = !self.scroll.moving() && !self.jumping;
        // The photos stay under the finger that starts to pick them.
        let more = headroom - std::mem::replace(&mut self.headroom, headroom);
        let scroll = &mut self.scroll;
        scroll.limit = (content - height).max(0.0);
        scroll.offset = (scroll.offset + more).clamp(0.0, scroll.limit);
        self.last += more;
        let mut y = -scroll.offset;
        canvas.target(Rect::new(0.0, 0.0, width, height), Target::List);
        // The day at the top of the screen.
        let mut first_day = None;
        for (row, row_height) in rows.into_iter().zip(heights) {
            // One more row than fits, so that its pictures are ready in time.
            if y > height + cell {
                break;
            }
            if let (Row::Day(day, _), true) = (&row, y <= insets[0] || first_day.is_none()) {
                first_day = Some(*day);
            }
            if y + row_height + cell < 0.0 {
                y += row_height;
                continue;
            }
            match row {
                Row::Top => {}
                Row::Text(text) => {
                    let at = [canvas.dp(20.0), y + canvas.dp(20.0)];
                    canvas.text(text, at, BODY, false, MUTED);
                }
                Row::Day(day, range) => {
                    if settled && self.camera.is_none() && !self.places.contains_key(&day) {
                        self.places.insert(day, None);
                        self.unplaced.push((day, ids[range.clone()].to_vec()));
                    }
                    let place = Rect::new(0.0, y, width, row_height);
                    self.lay_out_day(canvas, place, day, &ids[range]);
                }
                Row::Status => self.lay_out_status(canvas, Rect::new(0.0, y, width, row_height)),
                Row::Access => self.lay_out_access(canvas, Rect::new(0.0, y, width, row_height)),
                Row::Shots(range) => {
                    for (column, index) in range.enumerate() {
                        let id = &ids[index];
                        let x = column as f32 * (cell + gap);
                        let place = Rect::new(x, y, cell, cell);
                        canvas.fill(place, 0.0, WELL);
                        if let Some(layer) = self.picture(*id) {
                            canvas.paint(place, 0.0, ACCENT, Paint::Picture(layer));
                        }
                        self.cells.push((place, index));
                        if self.camera.is_some() && self.edited.contains(id) {
                            let inset = canvas.dp(15.0);
                            let center = [place.right() - inset, place.bottom() - inset];
                            let size = canvas.dp(20.0);
                            let mark = Rect::around(center, size, size);
                            canvas.fill(mark, size, [0.0, 0.0, 0.0, 0.5]);
                            canvas.icon(Icon::Download, center, 13.0, INK);
                        }
                        if let Some(picked) = &self.picked {
                            let picked = picked.contains(id);
                            if picked {
                                canvas.fill(place, 0.0, [0.0, 0.0, 0.0, 0.3]);
                            }
                            let inset = canvas.dp(17.0);
                            lay_out_mark(canvas, [place.right() - inset, y + inset], picked);
                            canvas.target(place, Target::Act(Action::Pick(*id)));
                            continue;
                        }
                        if self.edited.contains(id) {
                            let dot = [place.right() - canvas.dp(10.0), y + canvas.dp(10.0)];
                            let dot = Rect::around(dot, canvas.dp(8.0), canvas.dp(8.0));
                            canvas.fill(dot, dot.width, ACCENT);
                        }
                        canvas.target(place, Target::Act(Action::Open(*id)));
                    }
                }
            }
            y += row_height;
        }
        // Keeps the clock readable over photos.
        const STEPS: usize = 24;
        let shade = insets[0] + canvas.dp(12.0);
        for step in 0..STEPS {
            let edge = |step: usize| (shade * step as f32 / STEPS as f32).round();
            let part = Rect::new(0.0, edge(step), width, edge(step + 1) - edge(step));
            let alpha = 0.85 * (1.0 - (step as f32 + 0.5) / STEPS as f32);
            canvas.fill(part, 0.0, [0.0, 0.0, 0.0, alpha]);
        }
        self.lay_out_bar(canvas, first_day);
    }

    /// A day, where it was, and whether all of it is picked.
    fn lay_out_day(&self, canvas: &mut Canvas<Target>, row: Rect, day: i64, ids: &[i64]) {
        const SIZE: f32 = 9.0;
        const GAP: f32 = 5.0;
        let middle = row.y + canvas.dp(17.0);
        let mut x = canvas.dp(16.0);
        let mut right = row.right() - canvas.dp(14.0);
        if let Some(picked) = &self.picked {
            let whole = ids.iter().all(|id| picked.contains(id));
            lay_out_mark(canvas, [right - canvas.dp(11.0), middle], whole);
            canvas.target(row, Target::Act(Action::PickDay(day)));
            right -= canvas.dp(34.0);
        }
        let label = day_label(day, self.today);
        canvas.text(&label, [x, middle], SIZE, false, INK);
        x += canvas.text_width(&label, SIZE, false) + canvas.dp(GAP);
        if let Some(Some(place)) = self.places.get(&day) {
            canvas.text("|", [x, middle], SIZE, false, MUTED);
            x += canvas.text_width("|", SIZE, false) + canvas.dp(GAP);
            let place = canvas.fitted(place, SIZE, false, right - x);
            canvas.text(&place, [x, middle], SIZE, false, INK);
        }
    }

    fn lay_out_bar(&self, canvas: &mut Canvas<Target>, day: Option<i64>) {
        let Some(track) = self.track() else {
            return;
        };
        let scroll = &self.scroll;
        let height = canvas.dp(BAR_HEIGHT);
        let y = track.y + (track.height - height) * scroll.offset / scroll.limit;
        let width = canvas.dp(8.0);
        let bar = Rect::new(track.right() - canvas.dp(4.0) - width, y, width, height);
        let fade = ((BAR_TIME - self.rest) / 0.25).clamp(0.0, 1.0);
        canvas.fill(bar, width, [1.0, 1.0, 1.0, 0.75 * fade]);
        canvas.target(track, Target::Bar);
        if let (true, Some(day)) = (self.jumping, day) {
            // With the year, whatever it is.
            let label = day_label(day, i64::MIN / 4);
            let width = canvas.text_width(&label, TITLE, true) + canvas.dp(24.0);
            let right = bar.x - canvas.dp(10.0);
            let middle = bar.center()[1];
            let pill = Rect::around([right - width / 2.0, middle], width, canvas.dp(32.0));
            canvas.fill(pill, pill.height, [0.17, 0.17, 0.17, 1.0]);
            canvas.centered(&label, pill.center(), TITLE, true, INK);
        }
    }

    /// What to say while the camera is not connected: a title, and lines below it.
    fn explained(&self) -> (String, Vec<&str>) {
        const PROFILE: [&str; 4] = [
            "In the camera's network menu:",
            "1. Connect to smart device",
            "2. Wi-Fi connection (STA mode)",
            "3. Create profile, with this phone's Wi-Fi",
        ];
        match self.camera.as_ref().unwrap_or(&Status::Looking) {
            Status::Looking => (
                "Looking for your camera…".into(),
                vec!["Turn it on, and keep it nearby."],
            ),
            Status::New => {
                let lines = vec![
                    "In its network menu, choose:",
                    "1. Connect to smart device",
                    "2. Pairing (Bluetooth)",
                    "3. Start pairing",
                ];
                ("Step 1 of 3: pair your camera".into(), lines)
            }
            Status::Waking => ("Asking your camera for its Wi-Fi…".into(), Vec::new()),
            Status::Comparing => (
                "Step 2 of 3: compare the code".into(),
                vec!["If the phone and the camera show the same, confirm it on both."],
            ),
            Status::Joining => ("Joining the camera's Wi-Fi…".into(), Vec::new()),
            Status::Approving => (
                "Step 3 of 3: join the camera's Wi-Fi".into(),
                vec!["When Android asks, tap Connect. It asks only once."],
            ),
            Status::Connecting => ("Connecting to your camera…".into(), Vec::new()),
            Status::Pairing(code) => (
                format!("Does the camera show {code}?"),
                vec![
                    "Then confirm on the camera.",
                    "If it shows another code, cancel there.",
                ],
            ),
            Status::Taken => {
                let mut lines = vec!["Each of its profiles is for one device."];
                lines.extend(PROFILE);
                ("The camera is paired with another device".into(), lines)
            }
            Status::Failed(error) => ("Trying again…".into(), vec![error]),
            Status::Ready(name) => (name.clone(), Vec::new()),
        }
    }

    fn lay_out_status(&self, canvas: &mut Canvas<Target>, row: Rect) {
        let well = row.inset(canvas.dp(16.0), canvas.dp(6.0));
        canvas.fill(well, canvas.dp(18.0), WELL);
        let x = well.x + canvas.dp(16.0);
        let room = well.width - canvas.dp(32.0);
        let (title, lines) = self.explained();
        let mut middle = well.y + canvas.dp(24.0);
        let title = canvas.fitted(&title, TITLE, true, room);
        canvas.text(&title, [x, middle], TITLE, true, INK);
        for line in lines {
            middle += canvas.dp(22.0);
            let line = canvas.fitted(line, BODY, false, room);
            canvas.text(&line, [x, middle], BODY, false, MUTED);
        }
    }

    fn lay_out_access(&self, canvas: &mut Canvas<Target>, row: Rect) {
        let well = row.inset(canvas.dp(16.0), canvas.dp(6.0));
        canvas.fill(well, canvas.dp(18.0), WELL);
        let (text, button) = match self.access {
            Access::Partial => ("Showing the photos you allowed.", "Choose more"),
            _ => (
                "Allow photo access to browse your gallery here.",
                "Allow access",
            ),
        };
        let x = well.x + canvas.dp(16.0);
        canvas.text(text, [x, well.y + canvas.dp(24.0)], TITLE, false, INK);
        let width = canvas.text_width(button, BODY, true) + canvas.dp(36.0);
        let pill = Rect::new(x, well.y + canvas.dp(46.0), width, canvas.dp(40.0));
        canvas.fill(pill, pill.height, PROMINENT);
        canvas.centered(button, pill.center(), BODY, true, DARK);
        canvas.target(pill, Target::Act(Action::Allow));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_have_names() {
        // 24 December 2026.
        let today = 20_811;
        assert_eq!(civil(today), (2026, 12, 24));
        assert_eq!(civil(0), (1970, 1, 1));
        for day in (-1000..40_000).step_by(7) {
            let (year, month, date) = civil(day);
            assert_eq!(day_number(year, month, date), day);
        }
        assert_eq!(civil(19_782), (2024, 2, 29));
        assert_eq!(day_label(today, today), "Today");
        assert_eq!(day_label(today - 1, today), "Yesterday");
        assert_eq!(day_label(today - 23, today), "1 Dec");
        assert_eq!(day_label(19_782, today), "29 Feb 2024");
    }

    #[test]
    fn pictures_keep_the_middle() {
        // A wide picture: red, then green in the middle, then blue.
        let rgba: Vec<u8> = (0..100)
            .flat_map(|_| 0..300)
            .flat_map(|x| match x / 100 {
                0 => [255, 0, 0, 255],
                1 => [0, 255, 0, 255],
                _ => [0, 0, 255, 255],
            })
            .collect();
        let result = square(&rgba, [300, 100]);
        assert_eq!(result.len() as u32, PICTURE_EDGE * PICTURE_EDGE * 4);
        assert!(result.chunks_exact(4).all(|p| p == [0, 255, 0, 255]));
    }

    #[test]
    fn old_pictures_make_room_for_new_ones() {
        let mut gallery = Gallery::default();
        for id in 0..i64::from(PICTURES) {
            gallery.layouts += 1;
            assert_eq!(gallery.picture(id), None);
        }
        let first = gallery.take_wanted()[0];
        assert!(gallery.loaded(first));
        gallery.layouts += 1;
        assert_eq!(gallery.picture(0), Some(first.layer));
        // The second is the oldest now, and what loads for it later is not wanted.
        gallery.picture(1000);
        let wanted = gallery.take_wanted();
        assert_eq!(wanted, [Wanted { id: 1000, layer: 1 }]);
        assert!(!gallery.loaded(Wanted { id: 1, layer: 1 }));
    }
}
