//! Turns touches into gestures, and gestures into changes.

use super::{
    Action, DOUBLE_TAP, Finger, Gesture, LONG_PRESS, Request, Ruler, SLOP, Target, Touch, Ui,
};
use crate::controls::Panel;
use crate::edit::Tool;
use crate::geometry::{Geometry, Reframe};
use crate::haptics::{Haptic, cross_lines};
use crate::motion::Scroll;
use crate::scene::Rect;
use crate::state::Mode;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CropDrag {
    geometry: Geometry,
    window: Rect,
    photo: Rect,
    /// Which corner moves.
    corner: [f32; 2],
}

/// The crop and the fingers when they took hold of the photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hold {
    geometry: Geometry,
    /// Of the camera.
    scale: f32,
    /// Middle of the fingers.
    middle: [f32; 2],
    /// From the first finger to the second.
    apart: Option<[f32; 2]>,
    /// How far the fingers turned before the photo followed, so that zooming alone keeps it level.
    slack: Option<f32>,
    /// Whether the photo already moves.
    moving: bool,
}

impl CropDrag {
    fn moved(&self, delta: [f32; 2]) -> Geometry {
        let photo = [self.photo.width, self.photo.height];
        let window = [self.window.width, self.window.height];
        let origin = [self.photo.x, self.photo.y];
        let center = self.window.center();
        let relative =
            |center: [f32; 2]| [0, 1].map(|i| ((center[i] - origin[i]) / photo[i]).clamp(0.0, 1.0));
        let corner = self.corner;
        let grow = [0, 1].map(|i| delta[i] * corner[i]);
        let size = if self.geometry.ratio == 0 {
            [0, 1].map(|i| (window[i] + grow[i]).clamp(photo[i] * 0.05, photo[i]))
        } else {
            let squared = window[0] * window[0] + window[1] * window[1];
            let resize = (grow[0] * window[0] + grow[1] * window[1]) / squared;
            let limit = (photo[0] / window[0]).min(photo[1] / window[1]).max(0.1);
            window.map(|v| v * (1.0 + resize).clamp(0.1, limit))
        };
        Geometry {
            size: [0, 1].map(|i| (size[i] / photo[i]).clamp(0.001, 1.0)),
            center: relative([0, 1].map(|i| center[i] + (size[i] - window[i]) * corner[i] / 2.0)),
            ..self.geometry
        }
    }
}

impl Ui {
    fn set_ruler(&mut self, tool: Tool, value: f32) {
        if let (photo, Some(Mode::Crop { geometry, .. })) = (self.photo(), &mut self.state.mode) {
            match tool {
                Tool::Horizontal => geometry.horizontal = value,
                Tool::Vertical => geometry.vertical = value,
                _ => {
                    if let Some(photo) = photo {
                        *geometry = geometry.straightened(photo, value);
                    }
                }
            }
        } else if tool == Tool::Tears {
            // There are only whole tears. Each stop that the thumb passes makes others.
            let count = value.round();
            if count != self.state.edit.get(tool) {
                self.state.tear(count);
            }
        } else {
            self.state.edit.set(tool, value);
        }
    }

    fn set_ruler_once(&mut self, ruler: &Ruler, value: f32) {
        self.state.begin();
        self.tear_again(ruler);
        self.set_ruler(ruler.tool, value);
        self.state.finish();
    }

    /// Touching the slider for tears makes other ones, also if their number stays.
    fn tear_again(&mut self, ruler: &Ruler) {
        let count = self.state.edit.get(Tool::Tears);
        if ruler.tool == Tool::Tears && count > 0.0 {
            self.state.tear(count);
        }
    }

    /// Moves the thumb to a finger. It holds on the default within about a step of it.
    fn slide(&mut self, ruler: &Ruler, x: f32, lifted: bool) {
        let position = ruler.position(x);
        let stops = ruler.tool.stops(ruler.top) as f32;
        let default = ruler.tool.position(ruler.initial, ruler.top);
        let sticks = !matches!(ruler.tool, Tool::LensAperture | Tool::Tears)
            && (ruler.tool.spec().min..=ruler.top).contains(&ruler.initial)
            && ((position - default) * stops).abs() < 1.0;
        let value = if sticks {
            ruler.initial
        } else if lifted {
            ruler.tool.value_at(position, ruler.top)
        } else {
            ruler.tool.drag_value(position, ruler.top)
        };
        let step = |position: f32| (position * stops).round() as i32;
        let (at, reset) = (step(position), (0.0..=1.0).contains(&default));
        let click = self.stops.step(
            at,
            stops as i32,
            reset.then(|| step(default)),
            ruler.tool == Tool::LensAperture,
            self.now,
        );
        self.haptics.extend(click);
        self.held = Some(if sticks { default } else { position });
        self.set_ruler(ruler.tool, value);
    }

    /// Ends whatever the fingers were doing.
    pub(super) fn release(&mut self) {
        if let Gesture::Slide(ruler) = self.gesture
            && let Some(position) = self.held
        {
            self.slide(&ruler, ruler.rect.x + position * ruler.rect.width, true);
            self.state.finish();
        }
        if matches!(self.gesture, Gesture::Tabs(_)) {
            self.tab.target = self.state.panel() as usize as f32;
        }
        match self.gesture {
            Gesture::Row(row) => self.rows[row].hold(),
            Gesture::List => self.scroller().hold(),
            _ => {}
        }
        self.shown().end_sweep();
        self.shown().end_jump();
        self.sheet.target = 0.0;
        self.crop_hold.target = 0.0;
        if self.landing.is_none() {
            self.slide.target = 0.0;
        }
        self.gesture = Gesture::None;
        self.fingers.clear();
        self.held = None;
        self.thumb.target = 0.0;
        self.comparing = false;
    }

    /// Opens the photo of a finished swipe, without waiting for the glide.
    fn land(&mut self) {
        if let Some(step) = self.landing.take() {
            self.slide.jump(0.0);
            self.requests.push(Request::Turn(step));
        }
    }

    /// Distance between the middles of the open photo and the next.
    pub(super) fn page_width(&self) -> f32 {
        self.size[0] + self.dp(16.0)
    }

    fn down(&mut self, at: [f32; 2]) {
        self.land();
        let mut under = self
            .targets
            .iter()
            .rev()
            .filter(|(rect, _)| rect.contains(at));
        let first = under.next().map_or(Target::Photo, |(_, target)| *target);
        // What scrolls lies under what it contains.
        let (mut row, mut list, mut sheet) = (None, false, false);
        for target in std::iter::once(first).chain(under.map(|(_, target)| *target)) {
            match target {
                Target::Row(index) if row.is_none() => row = Some(index),
                Target::List => list = true,
                Target::Sheet => {
                    sheet = true;
                    break;
                }
                Target::Panel | Target::Act(Action::CloseSheet) => break,
                _ => {}
            }
        }
        if let Some(row) = row {
            self.rows[row].hold();
        }
        // A touch that stops the scrolling does nothing else. The end of a fling looks still for more
        // than a second, and then a tap means what is under it.
        let visible = self.dp(100.0);
        let stops = list && self.scroller().faster(visible);
        if list {
            self.scroller().hold();
        }
        let second = self.tapped.take();
        self.gesture = match first {
            Target::Act(action) => Gesture::Press {
                action: (!stops).then_some(action),
                row,
                sheet,
                list,
            },
            Target::Bar => {
                self.shown().jump(at[1]);
                Gesture::Bar
            }
            _ if !self.ready() && !matches!(first, Target::Photo) => Gesture::None,
            Target::Ruler(ruler) => Gesture::Ruler {
                ruler,
                second: second.is_some_and(|(tapped, ..)| tapped.tool == ruler.tool),
            },
            Target::Row(_) | Target::List | Target::Panel | Target::Sheet => Gesture::Press {
                action: None,
                row,
                sheet,
                list,
            },
            Target::Tabs(rect) => Gesture::Tabs(rect),
            Target::Compare => {
                self.comparing = true;
                Gesture::Compare
            }
            Target::Curve(rect) => {
                let point = ((at[0] - rect.x) / rect.width * 4.0)
                    .round()
                    .clamp(0.0, 4.0);
                match self.state.mode {
                    Some(Mode::Curves { points, channel }) => Gesture::Curve {
                        rect,
                        point: point as usize,
                        from: points[channel][point as usize],
                    },
                    _ => Gesture::None,
                }
            }
            Target::Photo => self.touch_photo(at),
        };
        // A tap on another control is final at once.
        if let Some((ruler, value, _)) = second
            && !matches!(self.gesture, Gesture::Ruler { second: true, .. })
        {
            self.set_ruler_once(&ruler, value);
        }
    }

    fn touch_photo(&mut self, at: [f32; 2]) -> Gesture {
        let Some(Mode::Crop { geometry, .. }) = self.state.mode else {
            return Gesture::Photo { tap: true };
        };
        let Some((window, photo)) = self.crop_window() else {
            return Gesture::None;
        };
        let reach = self.dp(24.0);
        let near = |low: f32, high: f32, at: f32| (at - low).abs().min((at - high).abs()) <= reach;
        let corner =
            near(window.x, window.right(), at[0]) && near(window.y, window.bottom(), at[1]);
        let center = window.center();
        if !corner {
            return self.hold_photo();
        }
        let corner = [0, 1].map(|i| if at[i] < center[i] { -1.0 } else { 1.0 });
        // The view stays while the corner moves.
        self.crop_held = self.camera();
        self.crop_hold.jump(1.0);
        Gesture::Crop(CropDrag {
            geometry,
            window,
            photo,
            corner,
        })
    }

    /// Starts to move the photo under the crop, with the fingers where they are.
    fn hold_photo(&mut self) -> Gesture {
        let (Some(Mode::Crop { geometry, .. }), Some((_, scale))) =
            (self.state.mode, self.crop_camera())
        else {
            return Gesture::None;
        };
        self.crop_hold.target = 0.0;
        self.stops.reset();
        let (middle, apart) = self.pair();
        Gesture::Reframe(Hold {
            geometry,
            scale,
            middle,
            apart,
            slack: None,
            moving: false,
        })
    }

    /// Middle of the first two fingers, and the way from one to the other.
    fn pair(&self) -> ([f32; 2], Option<[f32; 2]>) {
        match self.fingers[..] {
            [a, b, ..] => (
                [0, 1].map(|i| (a.at[i] + b.at[i]) / 2.0),
                Some([0, 1].map(|i| b.at[i] - a.at[i])),
            ),
            [a] => (a.at, None),
            [] => ([0.0; 2], None),
        }
    }

    /// Moves, zooms and rotates the photo with the fingers, under the crop.
    fn reframe(&mut self, mut hold: Hold) {
        /// Degrees that fingers turn by accident while they zoom.
        const TWIST: f32 = 4.0;
        let Some(photo) = self.photo() else {
            return;
        };
        let (middle, apart) = self.pair();
        let from = hold.geometry.straighten;
        let (mut zoom, mut straighten) = (1.0, from);
        if let (Some(before), Some(after)) = (hold.apart, apart) {
            // Fingers that nearly touch have no direction.
            let least = self.dp(24.0);
            let [near, far] = [before, after].map(|[x, y]| x.hypot(y).max(least));
            zoom = f64::from(far / near);
            let angle = |[x, y]: [f32; 2]| y.atan2(x).to_degrees();
            let turn = (angle(after) - angle(before) + 540.0).rem_euclid(360.0) - 180.0;
            if hold.slack.is_none() && turn.abs() > TWIST {
                hold.slack = Some(TWIST.copysign(turn));
            }
            if let Some(slack) = hold.slack {
                let limits = Tool::Straighten.spec();
                straighten = (from + turn - slack).clamp(limits.min, limits.max);
                // Level is easy to find, like on the slider.
                if straighten.abs() < 0.5 {
                    straighten = 0.0;
                }
                let stops = Tool::Straighten.stops(limits.max) as f32;
                let step = |value: f32| {
                    ((value - limits.min) / (limits.max - limits.min) * stops).round() as i32
                };
                let click = self.stops.step(
                    step(straighten),
                    stops as i32,
                    Some(step(0.0)),
                    false,
                    self.now,
                );
                self.haptics.extend(click);
            }
        }
        let window = self.area().center();
        let place = |at: [f32; 2]| [0, 1].map(|i| f64::from((at[i] - window[i]) / hold.scale));
        let next = hold.geometry.reframed(
            photo,
            &Reframe {
                straighten,
                zoom,
                from: place(hold.middle),
                to: place(middle),
            },
        );
        self.change_crop(|geometry| *geometry = next);
        hold.moving = true;
        if apart.is_none() {
            // At an edge, turning back moves the photo at once.
            hold.geometry = next;
            hold.middle = middle;
        }
        self.gesture = Gesture::Reframe(hold);
    }

    /// Middle of the fingers, and their mean distance from it.
    fn pinch(&self) -> ([f32; 2], f32) {
        let count = self.fingers.len().max(1) as f32;
        let middle: [f32; 2] =
            [0, 1].map(|i| self.fingers.iter().map(|f| f.at[i]).sum::<f32>() / count);
        let spread = self
            .fingers
            .iter()
            .map(|f| (f.at[0] - middle[0]).hypot(f.at[1] - middle[1]))
            .sum::<f32>()
            / count;
        (middle, spread)
    }

    fn moved(&mut self, before: Finger, finger: Finger, pinch: ([f32; 2], f32)) {
        let slop = self.dp(SLOP);
        let total = [0, 1].map(|i| finger.at[i] - finger.start[i]);
        let step = [0, 1].map(|i| finger.at[i] - before.at[i]);
        let seconds = (finger.time - before.time) as f32;
        let far = total[0].abs().max(total[1].abs()) > slop;
        let sideways = total[0].abs() > total[1].abs();
        match self.gesture {
            Gesture::Press {
                row, sheet, list, ..
            } if far => {
                self.gesture = match row {
                    Some(row) if sideways => Gesture::Row(row),
                    _ if list && self.scroller().limit > 0.0 => Gesture::List,
                    _ if sheet && !sideways => Gesture::Sheet,
                    _ => Gesture::Press {
                        action: None,
                        row,
                        sheet,
                        list,
                    },
                };
                // What went beyond the slop already counts, or the content would stay behind.
                let start = [0, 1].map(|i| {
                    let beyond = total[i] - total[i].clamp(-slop, slop);
                    beyond.clamp(-step[i].abs(), step[i].abs())
                });
                self.scrolled(start, seconds);
            }
            Gesture::Row(_) | Gesture::List | Gesture::Sheet => self.scrolled(step, seconds),
            Gesture::Sweep => {
                let haptic = self.shown().sweep(finger.at);
                self.haptics.extend(haptic);
            }
            Gesture::Bar => self.shown().jump(finger.at[1]),
            Gesture::Ruler { .. } if far && !sideways => self.gesture = Gesture::None,
            Gesture::Ruler { ruler, .. } if far => {
                self.gesture = Gesture::Slide(ruler);
                self.state.begin();
                self.tear_again(&ruler);
                self.thumb.target = 1.0;
                self.stops.reset();
                self.slide(&ruler, finger.at[0], false);
            }
            Gesture::Slide(ruler) => self.slide(&ruler, finger.at[0], false),
            Gesture::Tabs(rect) if far || self.tab.target.fract() != 0.0 => {
                let count = Panel::ALL.len() as f32;
                let share = (finger.at[0] - rect.x) / rect.width * count - 0.5;
                let target = share.clamp(0.0, count - 1.0) + 1e-4;
                if self.tab.target.fract() == 0.0 {
                    // It glides to the finger, and from then on goes along with it.
                    self.tab.target = target;
                } else {
                    self.tab.shift(target - self.tab.target);
                }
            }
            Gesture::Curve { rect, point, from } => {
                if let Some(Mode::Curves { points, channel }) = &mut self.state.mode {
                    // Points move slower than the finger, for precision.
                    let value = &mut points[*channel][point];
                    let next = (from - total[1] / (3.0 * rect.height)).clamp(0.0, 1.0);
                    self.haptics.extend(cross_lines(*value, next, 4, point));
                    *value = next;
                }
            }
            Gesture::Photo { tap: true }
                if far
                    && sideways
                    && self.fingers.len() == 1
                    && self.state.mode.is_none()
                    && self.zoom.is_none() =>
            {
                self.gesture = Gesture::Swipe { velocity: 0.0 };
                self.moved(before, finger, pinch);
            }
            Gesture::Swipe { velocity } => {
                let next = &self.beside[usize::from(total[0] < 0.0)];
                // Without a photo there, it only gives way a little.
                let share = if next.is_some() { 1.0 } else { 0.25 };
                self.slide.jump(total[0] * share);
                let velocity = 0.6 * step[0] / seconds.max(0.001) + 0.4 * velocity;
                self.gesture = Gesture::Swipe { velocity };
            }
            Gesture::Photo { tap } => {
                self.gesture = Gesture::Photo {
                    tap: tap && !far && self.fingers.len() == 1,
                };
                if self.can_zoom() && !(tap && !far && self.fingers.len() == 1) {
                    self.transform(pinch);
                }
            }
            Gesture::Crop(drag) if far || self.crop_changed(&drag) => {
                self.change_crop(|geometry| *geometry = drag.moved(total));
            }
            Gesture::Reframe(hold) if far || hold.moving || self.fingers.len() > 1 => {
                self.reframe(hold);
            }
            _ => {}
        }
    }

    /// Moves what a finger scrolls or pulls by as much as the finger.
    fn scrolled(&mut self, step: [f32; 2], seconds: f32) {
        match self.gesture {
            Gesture::Row(row) => self.rows[row].drag(step[0], seconds),
            Gesture::List => self.scroller().drag(step[1], seconds),
            Gesture::Sheet => self.sheet.jump((self.sheet.value + step[1]).max(0.0)),
            _ => {}
        }
    }

    fn crop_changed(&self, drag: &CropDrag) -> bool {
        matches!(self.state.mode, Some(Mode::Crop { geometry, .. }) if geometry != drag.geometry)
    }

    /// Moves and zooms the photo so that what was between the fingers stays there.
    fn transform(&mut self, (from, spread): ([f32; 2], f32)) {
        let (to, wider) = self.pinch();
        let (_, scale) = self.camera();
        let factor = if spread > self.density {
            wider / spread
        } else {
            1.0
        };
        let fit = self.fit();
        let next = (scale * factor).clamp(fit, self.closest());
        let anchor = self.to_frame(from);
        let middle = self.area().center();
        let center = [0, 1].map(|i| anchor[i] - (to[i] - middle[i]) / next);
        self.zoom = (next > fit).then_some((center, next));
        // Stay inside the photo, so that turning back moves it at once.
        if self.zoom.is_some() {
            self.zoom = Some(self.camera());
        }
    }

    fn lifted(&mut self, finger: Finger) {
        const PAUSE: f64 = 0.05;
        let gesture = std::mem::replace(&mut self.gesture, Gesture::None);
        match gesture {
            // A finger that stopped before it lifted does not throw the row.
            Gesture::Row(row) if self.now - finger.time > PAUSE => self.rows[row].hold(),
            Gesture::List if self.now - finger.time > PAUSE => self.scroller().hold(),
            Gesture::Press {
                action: Some(action),
                ..
            } if self.ready() || matches!(action, Action::Close | Action::Dismiss) => {
                self.act(action)
            }
            Gesture::Ruler { ruler, second } => {
                if second {
                    self.set_ruler_once(&ruler, ruler.initial);
                    self.haptics.push(Haptic::Confirm);
                } else {
                    let value = ruler.tool.value_at(ruler.position(finger.at[0]), ruler.top);
                    self.tapped = Some((ruler, value, self.now));
                }
            }
            Gesture::Slide(ruler) => {
                self.slide(&ruler, finger.at[0], true);
                self.state.finish();
                self.held = None;
                self.thumb.target = 0.0;
            }
            Gesture::Tabs(rect) => {
                let count = Panel::ALL.len();
                let share = (finger.at[0] - rect.x) / rect.width * count as f32;
                self.act(Action::Panel(Panel::ALL[(share as usize).min(count - 1)]));
            }
            Gesture::Sheet => {
                if self.sheet.value > self.dp(96.0) {
                    self.act(Action::CloseSheet);
                }
                self.sheet.target = 0.0;
            }
            Gesture::Crop(_) => self.crop_hold.target = 0.0,
            Gesture::Compare => self.comparing = false,
            Gesture::Sweep => self.shown().end_sweep(),
            Gesture::Bar => self.shown().end_jump(),
            Gesture::Swipe { velocity } => {
                let velocity = if self.now - finger.time > PAUSE {
                    0.0
                } else {
                    velocity
                };
                let distance = finger.at[0] - finger.start[0];
                let turns = if velocity.abs() > self.dp(400.0) {
                    velocity * distance > 0.0
                } else {
                    distance.abs() > self.page_width() / 3.0
                };
                let step = if distance < 0.0 { 1 } else { -1 };
                let turns = turns && self.beside[usize::from(step > 0)].is_some();
                self.landing = turns.then_some(step);
                let end = self.landing.map_or(0.0, |step| -step as f32);
                self.slide.throw(velocity, end * self.page_width());
            }
            Gesture::Photo { tap: false } => {
                // Close to full size, it is worth to have each pixel on one of the screen.
                if let Some((_, scale)) = &mut self.zoom
                    && (*scale - 1.0).abs() < 0.05
                {
                    *scale = 1.0;
                }
            }
            Gesture::Photo { tap: true } => {
                let at = self.to_frame(finger.at);
                let (picture, inset) = (self.picture(), self.inset() as f32);
                let inside = (0..2).all(|i| {
                    let end = inset + picture[i] as f32;
                    (inset..end).contains(&at[i])
                });
                if let Some(Mode::Balance { point, .. }) = &mut self.state.mode
                    && inside
                {
                    let at = at.map(|v| v as u32);
                    *point = Some(at);
                    let geometry = self.state.edit.geometry;
                    let at = at.map(|v| v - inset as u32);
                    self.requests.push(Request::Sample(geometry, at));
                }
            }
            _ => {}
        }
    }

    /// `time` is in seconds, from any fixed moment.
    pub fn touch(&mut self, touch: Touch, id: i32, at: [f32; 2], time: f64) {
        self.now = self.now.max(time);
        match touch {
            Touch::Down => {
                self.fingers.retain(|finger| finger.id != id);
                self.fingers.push(Finger {
                    id,
                    start: at,
                    at,
                    time,
                });
                if self.fingers.len() == 1 {
                    self.down(at);
                } else if matches!(self.gesture, Gesture::Crop(_) | Gesture::Reframe(_)) {
                    self.gesture = self.hold_photo();
                } else if matches!(self.gesture, Gesture::Photo { .. } | Gesture::Swipe { .. }) {
                    // Fingers rarely land together, and the first may have begun to swipe.
                    self.slide.target = 0.0;
                    self.gesture = Gesture::Photo { tap: false };
                }
            }
            Touch::Move => {
                let pinch = self.pinch();
                let Some(index) = self.fingers.iter().position(|finger| finger.id == id) else {
                    return;
                };
                let before = self.fingers[index];
                let finger = Finger { at, time, ..before };
                self.fingers[index] = finger;
                // Only the photo follows more than one finger.
                if index == 0 || matches!(self.gesture, Gesture::Photo { .. } | Gesture::Reframe(_))
                {
                    self.moved(before, finger, pinch);
                }
            }
            Touch::Up => {
                let Some(index) = self.fingers.iter().position(|finger| finger.id == id) else {
                    return;
                };
                let finger = self.fingers.remove(index);
                let photo = matches!(self.gesture, Gesture::Photo { .. } | Gesture::Reframe(_));
                if matches!(self.gesture, Gesture::Reframe(_)) && !self.fingers.is_empty() {
                    self.gesture = self.hold_photo();
                }
                if index == 0 && !photo || self.fingers.is_empty() {
                    self.lifted(Finger { at, ..finger });
                }
            }
            Touch::Cancel => self.release(),
        }
    }

    /// Advances the animations.
    pub fn tick(&mut self, time: f64) {
        let last = self.ticked.unwrap_or(self.now);
        let seconds = ((time - last) as f32).clamp(0.0, 0.05);
        self.now = self.now.max(time);
        let pixel = 0.25;
        for (index, row) in self.rows.iter_mut().enumerate() {
            row.step(seconds, pixel, self.gesture == Gesture::Row(index));
        }
        let held = self.gesture == Gesture::List;
        self.list.step(seconds, pixel, held);
        if self.browsing() {
            let haptic = self.shown().step(seconds, pixel, held);
            self.haptics.extend(haptic);
        }
        if self.waits_for_long_press()
            && let Some(finger) = self.fingers.first().copied()
            && self.now - finger.time >= LONG_PRESS
            && self.shown().start_sweep(finger.at)
        {
            self.gesture = Gesture::Sweep;
            self.haptics.push(Haptic::Hold);
        }
        self.thumb.step(seconds, 0.002);
        self.tab.step(seconds, 0.001);
        self.sheet.step(seconds, pixel);
        self.slide.step(seconds, 1.0);
        self.crop_hold.step(seconds, 0.001);
        if self.landing.is_some() && !self.slide.moving() {
            self.land();
        }
        if let Some((ruler, value, at)) = self.tapped
            && self.now - at >= DOUBLE_TAP
        {
            self.tapped = None;
            self.set_ruler_once(&ruler, value);
        }
        self.ticked = self.animating().then_some(time);
    }

    /// Whether a finger is on the screen.
    pub fn touched(&self) -> bool {
        !self.fingers.is_empty()
    }

    /// Whether a finger rests on a photo of the gallery.
    fn waits_for_long_press(&self) -> bool {
        let photo = |action| matches!(action, Action::Open(_) | Action::Pick(_));
        self.browsing()
            && matches!(self.gesture, Gesture::Press { action: Some(action), .. } if photo(action))
    }

    /// Whether [Self::tick] has something left to do.
    pub fn animating(&self) -> bool {
        self.rows.iter().chain([&self.list]).any(Scroll::moving)
            || [
                &self.thumb,
                &self.tab,
                &self.sheet,
                &self.slide,
                &self.crop_hold,
            ]
            .iter()
            .any(|spring| spring.moving())
            || self.tapped.is_some()
            || self.browsing()
                && if self.on_camera() {
                    &self.camera
                } else {
                    &self.gallery
                }
                .animating()
            || self.waits_for_long_press()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Screen;

    #[test]
    fn a_tap_opens_a_photo_once_the_gallery_looks_still() {
        // Whether a tap opens a photo, so many seconds after a flick, and how fast the list then is.
        let tapped = |after: f64| {
            let mut ui = Ui::default();
            ui.density = 3.0;
            ui.browse();
            ui.targets = vec![
                (Rect::new(0.0, 0.0, 1000.0, 2000.0), Target::List),
                (
                    Rect::new(0.0, 0.0, 1000.0, 2000.0),
                    Target::Act(Action::Open(7)),
                ),
            ];
            ui.gallery.scroll.limit = 1e6;
            ui.gallery.scroll.drag(-40.0, 0.008);
            ui.tick(1.0);
            let mut time = 1.0;
            let mut before = 0.0;
            while time < 1.0 + after {
                time += 0.008;
                before = ui.gallery.scroll.offset;
                ui.tick(time);
            }
            let step = ui.gallery.scroll.offset - before;
            ui.touch(Touch::Down, 1, [500.0; 2], time);
            ui.touch(Touch::Up, 1, [500.0; 2], time + 0.05);
            (step, !ui.requests.is_empty())
        };
        let (step, opened) = tapped(0.3);
        assert!(step > 5.0 && !opened, "a fast list only stops: {step}");
        let (step, opened) = tapped(1.5);
        assert!(step > 0.0 && step < 1.0 && opened, "it looks still: {step}");
    }

    /// Drags a finger over a target with a frame after each move, then rests it for some frames.
    /// Returns the screen after each frame, and how far the finger then was beyond the slop.
    fn dragged<T>(
        ui: &mut Ui,
        target: Target,
        way: [f32; 2],
        read: impl Fn(&Ui) -> T,
    ) -> Vec<(T, f32)> {
        let start = [500.0, 1000.0];
        ui.targets = vec![(Rect::new(0.0, 0.0, 1000.0, 2000.0), target)];
        ui.touch(Touch::Down, 1, start, 1.0);
        ui.tick(1.0);
        let mut seen = Vec::new();
        for frame in 1..=40 {
            let time = 1.0 + f64::from(frame) * 0.008;
            // Faster and slower, and then at rest.
            let distance = [7.0, 40.0, 90.0, 95.0, 180.0, 300.0][(frame as usize - 1).min(5)];
            if frame <= 6 {
                let at = [0, 1].map(|i| start[i] + way[i] * distance);
                ui.touch(Touch::Move, 1, at, time - 0.002);
            }
            ui.tick(time);
            seen.push((read(ui), (distance - SLOP * ui.density).max(0.0)));
        }
        seen
    }

    #[test]
    fn what_scrolls_stays_under_the_finger() {
        let near = |seen: Vec<(f32, f32)>| {
            for (moved, finger) in seen {
                assert!((moved - finger).abs() < 0.01, "{moved} for {finger}");
            }
        };
        let mut ui = Ui::default();
        ui.screen = Screen::Editor([100; 2]);
        ui.density = 3.0;
        ui.rows[0].limit = 1e4;
        ui.list.limit = 1e4;
        near(dragged(&mut ui, Target::Row(0), [-1.0, 0.0], |ui| {
            ui.rows[0].offset
        }));
        // A finger that Android takes away throws nothing.
        ui.touch(Touch::Cancel, 1, [0.0; 2], 2.0);
        assert!(!ui.rows[0].moving());

        let mut ui = Ui::default();
        ui.screen = Screen::Editor([100; 2]);
        ui.density = 3.0;
        ui.list.limit = 1e4;
        near(dragged(&mut ui, Target::List, [0.0, -1.0], |ui| {
            ui.list.offset
        }));

        let mut ui = Ui::default();
        ui.screen = Screen::Editor([100; 2]);
        ui.density = 3.0;
        near(dragged(&mut ui, Target::Sheet, [0.0, 1.0], |ui| {
            ui.sheet.value
        }));

        let mut ui = Ui::default();
        ui.density = 3.0;
        ui.browse();
        ui.gallery.scroll.limit = 1e4;
        near(dragged(&mut ui, Target::List, [0.0, -1.0], |ui| {
            ui.gallery.scroll.offset
        }));
    }

    #[test]
    fn the_tab_goes_along_with_the_finger() {
        let mut ui = Ui::default();
        ui.screen = Screen::Editor([100; 2]);
        let bar = Rect::new(0.0, 0.0, 600.0, 100.0);
        ui.targets = vec![(bar, Target::Tabs(bar))];
        ui.tab.jump(0.0);
        ui.touch(Touch::Down, 1, [50.0, 50.0], 1.0);
        ui.tick(1.0);
        let mut time = 1.0;
        // Reaches the finger first.
        for frame in 0..100 {
            time += 0.008;
            if frame == 0 {
                ui.touch(Touch::Move, 1, [80.0, 50.0], time);
            }
            ui.tick(time);
        }
        for step in 1..=10 {
            time += 0.008;
            let x = 80.0 + 30.0 * step as f32;
            ui.touch(Touch::Move, 1, [x, 50.0], time);
            ui.tick(time);
            let middle = (ui.tab.value + 0.5) * 100.0;
            assert!((middle - x).abs() < 0.5, "{middle} for {x}");
        }
    }

    #[test]
    fn a_moving_finger_does_not_slow_animations() {
        let grown = |touches: bool| {
            let mut ui = Ui::default();
            ui.tick(1.0);
            ui.thumb.target = 1.0;
            ui.tick(1.0);
            for frame in 1..=4 {
                let time = 1.0 + f64::from(frame) * 0.008;
                if touches {
                    ui.touch(Touch::Move, 1, [0.0; 2], time - 0.001);
                }
                ui.tick(time);
            }
            ui.thumb.value
        };
        assert!(grown(false) > 0.1);
        assert_eq!(grown(true), grown(false));
    }
}
