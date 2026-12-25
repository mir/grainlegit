//! Crop, straightening and perspective, as transforms between the photo and the edited frame.

use serde_json::{Value, json};

pub const RATIOS: [&str; 7] = ["Free", "Original", "1:1", "4:5", "3:2", "4:3", "16:9"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// Quarter turns clockwise.
    pub turns: u32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub straighten: f32,
    pub horizontal: f32,
    pub vertical: f32,
    /// Index into [RATIOS].
    pub ratio: usize,
    /// Keep the crop inside the photo.
    pub constrain: bool,
    /// Size and centre of the crop, relative to the turned photo's bounds.
    pub size: [f32; 2],
    pub center: [f32; 2],
}

impl Default for Geometry {
    fn default() -> Self {
        Self {
            turns: 0,
            flip_x: false,
            flip_y: false,
            straighten: 0.0,
            horizontal: 0.0,
            vertical: 0.0,
            ratio: 0,
            constrain: true,
            size: [1.0; 2],
            center: [0.5; 2],
        }
    }
}

impl Geometry {
    pub fn without_crop(self) -> Self {
        Self {
            ratio: 0,
            constrain: false,
            size: [1.0; 2],
            center: [0.5; 2],
            ..self
        }
    }

    /// Moves the photo to its turned, tilted and straightened place, which the crop then cuts.
    fn transform(&self, photo: [u32; 2]) -> Matrix {
        let size = photo.map(f64::from);
        let full = [0.0, 0.0, size[0], size[1]];
        let flip = |flip| if flip { -1.0 } else { 1.0 };
        let turned = Matrix::rotate(f64::from(self.turns * 90))
            .then(Matrix::scale(flip(self.flip_x), flip(self.flip_y)));
        let [left, top, right, bottom] = turned.bounds(full);
        let turned = turned.then(Matrix::translate(-left, -top));
        let [w, h] = [right - left, bottom - top];
        let corners = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
        let tilted = corners.map(|[x, y]| {
            let [x, y] = [x - w / 2.0, y - h / 2.0];
            let tilt = x / w * f64::from(self.horizontal) + y / h * f64::from(self.vertical);
            let scale = 1.0 + tilt / 90.0;
            [x / scale + w / 2.0, y / scale + h / 2.0]
        });
        turned
            .then(Matrix::quad(corners, tilted))
            .then(Matrix::translate(-w / 2.0, -h / 2.0))
            .then(Matrix::rotate(self.straighten.into()))
            .then(Matrix::translate(w / 2.0, h / 2.0))
    }

    /// Size of the crop in pixels, before it is made to fit.
    fn span(&self, photo: [u32; 2], extent: [f64; 2]) -> [f64; 2] {
        let mut sides = photo.map(f64::from);
        if self.turns % 2 == 1 {
            sides.reverse();
        }
        let original = sides[0] / sides[1];
        let ratio = [0.0, original, 1.0, 0.8, 1.5, 4.0 / 3.0, 16.0 / 9.0][self.ratio];
        let mut span: [f64; 2] =
            std::array::from_fn(|axis| extent[axis] * f64::from(self.size[axis]));
        if ratio > 0.0 {
            span[0] = span[0].min(span[1] * ratio);
            span[1] = span[0] / ratio;
        }
        span
    }

    /// Crops to this size around this point, both in pixels of the turned photo.
    fn with_crop(self, bounds: [f64; 4], center: [f64; 2], span: [f64; 2]) -> Self {
        let extent = [bounds[2] - bounds[0], bounds[3] - bounds[1]];
        // Both sides shrink together, so that the crop keeps its shape.
        let most = (extent[0] / span[0]).min(extent[1] / span[1]).min(1.0);
        Self {
            size: std::array::from_fn(|axis| {
                let size = span[axis] * most / extent[axis];
                // Rounding must not cost a full crop its last pixel.
                if size > 0.9999 { 1.0 } else { size as f32 }
            }),
            center: std::array::from_fn(|axis| {
                ((center[axis] - bounds[axis]) / extent[axis]).clamp(0.0, 1.0) as f32
            }),
            ..self
        }
    }

    /// Straightens around the middle of the crop, which keeps its size where the photo allows.
    pub fn straightened(self, photo: [u32; 2], degrees: f32) -> Self {
        let next = Self {
            straighten: degrees,
            ..self
        };
        if !self.constrain && self.size == [1.0; 2] {
            return next;
        }
        let full = [0.0, 0.0, f64::from(photo[0]), f64::from(photo[1])];
        let (from, to) = (self.transform(photo), next.transform(photo));
        let [left, top, right, bottom] = from.bounds(full);
        let span = self.span(photo, [right - left, bottom - top]);
        let center = Layout::new(photo, &self).center();
        let center = to.map(from.inverse().map(center));
        next.with_crop(to.bounds(full), center, span)
    }

    /// Moves, zooms and rotates the photo under a crop that stays where it is.
    pub fn reframed(self, photo: [u32; 2], change: &Reframe) -> Self {
        let next = Self {
            straighten: change.straighten,
            ..self
        };
        let full = [0.0, 0.0, f64::from(photo[0]), f64::from(photo[1])];
        let (from, to) = (self.transform(photo), next.transform(photo));
        let layout = Layout::new(photo, &self);
        let start = layout.output.map(f64::from);
        let bounds = to.bounds(full);
        let extent = [bounds[2] - bounds[0], bounds[3] - bounds[1]];
        // As small as the corners can make it, unless it is smaller already.
        let closest = (0..2)
            .map(|axis| start[axis] / (0.05 * extent[axis]))
            .fold(f64::MAX, f64::min)
            .max(1.0);
        let zoom = change.zoom.min(closest);
        let area = if self.constrain {
            let [w, h] = [full[2], full[3]];
            [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(|corner| to.map(corner))
        } else {
            let [left, top, right, bottom] = bounds;
            [[left, top], [right, top], [right, bottom], [left, bottom]]
        };
        let (span, room) = largest(&area, start.map(|v| v / zoom));
        // The size that fits decides how far the photo really zooms.
        let zoom = start[0] / span[0];
        let center = layout.center();
        let held = to.map(
            from.inverse()
                .map([0, 1].map(|axis| center[axis] + change.from[axis])),
        );
        let center = [0, 1].map(|axis| held[axis] - change.to[axis] / zoom);
        next.with_crop(bounds, nearest(&room, center), span)
    }

    pub fn save(&self) -> Value {
        json!({
            "turns": self.turns, "flipH": self.flip_x, "flipV": self.flip_y,
            "straighten": f64::from(self.straighten), "horizontal": f64::from(self.horizontal),
            "vertical": f64::from(self.vertical), "ratio": self.ratio, "constrain": self.constrain,
            "width": f64::from(self.size[0]), "height": f64::from(self.size[1]),
            "x": f64::from(self.center[0]), "y": f64::from(self.center[1]),
        })
    }

    pub fn restore(saved: &Value) -> Option<Self> {
        let number = |name: &str| saved[name].as_f64().map(|v| v as f32);
        Some(Self {
            turns: saved["turns"].as_u64()? as u32 % 4,
            flip_x: saved["flipH"].as_bool()?,
            flip_y: saved["flipV"].as_bool()?,
            straighten: number("straighten")?,
            horizontal: number("horizontal")?,
            vertical: number("vertical")?,
            ratio: (saved["ratio"].as_u64()? as usize).min(RATIOS.len() - 1),
            constrain: saved["constrain"].as_bool()?,
            size: [number("width")?, number("height")?],
            center: [number("x")?, number("y")?],
        })
    }
}

/// What fingers do to the photo under the crop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reframe {
    /// The new angle.
    pub straighten: f32,
    /// How many times larger the photo gets.
    pub zoom: f64,
    /// Where the fingers were and are, from the middle of the crop in its pixels.
    pub from: [f64; 2],
    pub to: [f64; 2],
}

/// The largest crop of this shape, up to this size, that fits in a convex area, and where its
/// middle can be.
fn largest(area: &[[f64; 2]; 4], span: [f64; 2]) -> ([f64; 2], Vec<[f64; 2]>) {
    let room = middles(area, span);
    if !room.is_empty() {
        return (span, room);
    }
    let (mut fits, mut exceeds) = (0.0, 1.0);
    for _ in 0..40 {
        let trial = (fits + exceeds) / 2.0;
        if middles(area, span.map(|v| v * trial)).is_empty() {
            exceeds = trial;
        } else {
            fits = trial;
        }
    }
    let span = span.map(|v| v * fits);
    (span, middles(area, span))
}

/// Corners of the part of a convex area where a crop of this size can have its middle.
fn middles(area: &[[f64; 2]; 4], [width, height]: [f64; 2]) -> Vec<[f64; 2]> {
    const CLOSE: f64 = 1e-6;
    let cross = |a: [f64; 2], b: [f64; 2]| a[0] * b[1] - a[1] * b[0];
    let minus = |a: [f64; 2], b: [f64; 2]| [a[0] - b[0], a[1] - b[1]];
    // A flipped photo has its corners the other way around.
    let turn = cross(minus(area[1], area[0]), minus(area[2], area[1])).signum();
    let mut room = area.to_vec();
    for i in 0..4 {
        let side = minus(area[(i + 1) % 4], area[i]);
        let length = side[0].hypot(side[1]);
        // Points inwards.
        let normal = [-side[1] * turn / length, side[0] * turn / length];
        let reach = (normal[0].abs() * width + normal[1].abs() * height) / 2.0;
        let inside = |point: [f64; 2]| {
            let [x, y] = minus(point, area[i]);
            x * normal[0] + y * normal[1] - reach
        };
        let mut next = Vec::new();
        for (index, &point) in room.iter().enumerate() {
            let after = room[(index + 1) % room.len()];
            let (a, b) = (inside(point), inside(after));
            if a >= -CLOSE {
                next.push(point);
            }
            if (a >= -CLOSE) != (b >= -CLOSE) {
                let share = (a / (a - b)).clamp(0.0, 1.0);
                next.push([0, 1].map(|axis| point[axis] + (after[axis] - point[axis]) * share));
            }
        }
        room = next;
    }
    room
}

/// The point of a convex area, given by its corners, that is nearest to another.
fn nearest(area: &[[f64; 2]], to: [f64; 2]) -> [f64; 2] {
    let sides = || (0..area.len()).map(|i| (area[i], area[(i + 1) % area.len()]));
    let across = |(a, b): ([f64; 2], [f64; 2])| {
        (b[0] - a[0]) * (to[1] - a[1]) - (b[1] - a[1]) * (to[0] - a[0])
    };
    let size: f64 = sides().map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum();
    if size.abs() > 1e-3 && sides().all(|side| across(side) * size >= 0.0) {
        return to;
    }
    let distance = |p: &[f64; 2]| (p[0] - to[0]).hypot(p[1] - to[1]);
    sides()
        .map(|(a, b)| {
            let side = [b[0] - a[0], b[1] - a[1]];
            let length = side[0] * side[0] + side[1] * side[1];
            let along = (to[0] - a[0]) * side[0] + (to[1] - a[1]) * side[1];
            let share = if length > 0.0 {
                (along / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            [a[0] + side[0] * share, a[1] + side[1] * share]
        })
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(to)
}

/// A projective transform, by rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix([f64; 9]);

impl Matrix {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);

    pub fn scale(x: f64, y: f64) -> Self {
        Self([x, 0.0, 0.0, 0.0, y, 0.0, 0.0, 0.0, 1.0])
    }

    pub fn translate(x: f64, y: f64) -> Self {
        Self([1.0, 0.0, x, 0.0, 1.0, y, 0.0, 0.0, 1.0])
    }

    fn rotate(degrees: f64) -> Self {
        // Quarter turns stay exact.
        let (sin, cos) = match degrees {
            90.0 => (1.0, 0.0),
            180.0 => (0.0, -1.0),
            270.0 => (-1.0, 0.0),
            _ => degrees.to_radians().sin_cos(),
        };
        Self([cos, -sin, 0.0, sin, cos, 0.0, 0.0, 0.0, 1.0])
    }

    /// This transform, and then another.
    pub fn then(self, next: Self) -> Self {
        let (a, b) = (next.0, self.0);
        Self(std::array::from_fn(|i| {
            (0..3).map(|k| a[i / 3 * 3 + k] * b[k * 3 + i % 3]).sum()
        }))
    }

    pub fn inverse(self) -> Self {
        let [a, b, c, d, e, f, g, h, i] = self.0;
        let determinant = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        Self(
            [
                e * i - f * h,
                c * h - b * i,
                b * f - c * e,
                f * g - d * i,
                a * i - c * g,
                c * d - a * f,
                d * h - e * g,
                b * g - a * h,
                a * e - b * d,
            ]
            .map(|v| v / determinant),
        )
    }

    pub fn map(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let m = &self.0;
        let w = m[6] * x + m[7] * y + m[8];
        [
            (m[0] * x + m[1] * y + m[2]) / w,
            (m[3] * x + m[4] * y + m[5]) / w,
        ]
    }

    /// Left, top, right and bottom around a mapped rectangle.
    pub fn bounds(&self, [left, top, right, bottom]: [f64; 4]) -> [f64; 4] {
        let corners = [[left, top], [right, top], [right, bottom], [left, bottom]];
        corners.map(|corner| self.map(corner)).iter().fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[l, t, r, b], [x, y]| [l.min(*x), t.min(*y), r.max(*x), b.max(*y)],
        )
    }

    /// Moves four points to four others.
    fn quad(from: [[f64; 2]; 4], to: [[f64; 2]; 4]) -> Self {
        let mut rows = [[0.0; 9]; 8];
        for i in 0..4 {
            let ([x, y], [u, v]) = (from[i], to[i]);
            rows[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
            rows[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
        }
        for column in 0..8 {
            let pivot = (column..8)
                .max_by(|&a, &b| rows[a][column].abs().total_cmp(&rows[b][column].abs()))
                .expect("a row");
            rows.swap(column, pivot);
            let pivot = rows[column].map(|v| v / rows[column][column]);
            rows[column] = pivot;
            for (index, row) in rows.iter_mut().enumerate() {
                if index != column {
                    let factor = row[column];
                    for (value, pivot) in row.iter_mut().zip(pivot) {
                        *value -= factor * pivot;
                    }
                }
            }
        }
        Self(std::array::from_fn(
            |i| if i < 8 { rows[i][8] } else { 1.0 },
        ))
    }

    pub fn floats(&self) -> [f32; 9] {
        self.0.map(|v| v as f32)
    }
}

/// A photo's edited frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub photo: [u32; 2],
    pub output: [u32; 2],
    /// Corner of the crop in the turned photo.
    pub origin: [f64; 2],
    pub to_photo: Matrix,
}

impl Layout {
    pub fn new(photo: [u32; 2], geometry: &Geometry) -> Self {
        let size = photo.map(f64::from);
        let full = [0.0, 0.0, size[0], size[1]];
        let transform = geometry.transform(photo);
        let inverse = transform.inverse();
        let bounds = transform.bounds(full);
        let extent = [bounds[2] - bounds[0], bounds[3] - bounds[1]];
        let mut span = geometry.span(photo, extent);
        let mut center: [f64; 2] = std::array::from_fn(|axis| {
            let [low, high] = [bounds[axis], bounds[axis + 2]];
            (low + extent[axis] * f64::from(geometry.center[axis]))
                .max(low + span[axis] / 2.0)
                .min(high - span[axis] / 2.0)
        });
        let contains = |[x, y]: [f64; 2], [w, h]: [f64; 2]| {
            let [w, h] = [w / 2.0, h / 2.0];
            [
                [x - w, y - h],
                [x + w, y - h],
                [x + w, y + h],
                [x - w, y + h],
            ]
            .iter()
            .all(|corner| {
                let [x, y] = inverse.map(*corner);
                (-0.001..=size[0] + 0.001).contains(&x) && (-0.001..=size[1] + 0.001).contains(&y)
            })
        };
        let mut shrunk = false;
        if geometry.constrain {
            if !contains(center, [0.0; 2]) {
                center = transform.map(size.map(|v| v / 2.0));
            }
            if !contains(center, span) {
                shrunk = true;
                let (mut fits, mut exceeds) = (0.0, 1.0);
                for _ in 0..18 {
                    let trial = (fits + exceeds) / 2.0;
                    if contains(center, span.map(|v| v * trial)) {
                        fits = trial;
                    } else {
                        exceeds = trial;
                    }
                }
                span = span.map(|v| v * fits);
            }
        }
        let output = span.map(|v| (if shrunk { v.floor() } else { v.round() }).max(1.0));
        let origin = std::array::from_fn(|axis| center[axis] - output[axis] / 2.0);
        Self {
            photo,
            output: output.map(|v| v as u32),
            origin,
            to_photo: Matrix::translate(origin[0], origin[1]).then(inverse),
        }
    }

    /// Middle of the crop in the turned photo.
    pub fn center(&self) -> [f64; 2] {
        [0, 1].map(|axis| self.origin[axis] + f64::from(self.output[axis]) / 2.0)
    }

    /// The part of the photo that a rectangle of the output shows, as left, top, right, bottom.
    pub fn photo_region(&self, output: [u32; 4]) -> Option<[u32; 4]> {
        let [left, top, right, bottom] = self.to_photo.bounds(output.map(f64::from));
        let low = |v: f64, size: u32| (v.floor() - 2.0).clamp(0.0, size.into()) as u32;
        let high = |v: f64, size: u32| (v.ceil() + 2.0).clamp(0.0, size.into()) as u32;
        let [w, h] = self.photo;
        let region = [low(left, w), low(top, h), high(right, w), high(bottom, h)];
        (region[0] < region[2] && region[1] < region[3]).then_some(region)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHOTO: [u32; 2] = [4000, 3000];

    fn close(a: [f64; 2], b: [f64; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01,
            "{a:?} {b:?}"
        );
    }

    #[test]
    fn default_geometry_changes_nothing() {
        let layout = Layout::new(PHOTO, &Geometry::default());
        assert_eq!(layout.output, PHOTO);
        close(layout.to_photo.map([123.0, 456.0]), [123.0, 456.0]);
    }

    #[test]
    fn a_quarter_turn_moves_the_left_edge_to_the_top() {
        let turned = Geometry {
            turns: 1,
            ..Default::default()
        };
        let layout = Layout::new(PHOTO, &turned);
        assert_eq!(layout.output, [3000, 4000]);
        close(layout.to_photo.map([0.0, 0.0]), [0.0, 3000.0]);
        close(layout.to_photo.map([3000.0, 0.0]), [0.0, 0.0]);
    }

    #[test]
    fn constrained_crops_stay_inside_the_photo() {
        for straighten in [-45.0, -7.0, 3.5, 30.0] {
            for [horizontal, vertical] in [[0.0, 0.0], [20.0, -30.0]] {
                for ratio in 0..RATIOS.len() {
                    let layout = Layout::new(
                        PHOTO,
                        &Geometry {
                            straighten,
                            horizontal,
                            vertical,
                            ratio,
                            ..Default::default()
                        },
                    );
                    let [w, h] = layout.output.map(f64::from);
                    let [left, top, right, bottom] = layout.to_photo.bounds([0.0, 0.0, w, h]);
                    assert!(left > -1.0 && top > -1.0 && right < 4001.0 && bottom < 3001.0);
                    assert!(w > 100.0 && h > 100.0);
                }
            }
        }
    }

    #[test]
    fn a_ratio_sets_the_shape_of_the_crop() {
        let square = Geometry {
            ratio: 2,
            ..Default::default()
        };
        assert_eq!(Layout::new(PHOTO, &square).output, [3000, 3000]);
    }

    /// Where a point beside the middle of the crop is in the photo, with the photo's scale.
    fn seen(geometry: &Geometry, start: &Layout, at: [f64; 2]) -> [f64; 2] {
        let layout = Layout::new(PHOTO, geometry);
        let zoom = f64::from(start.output[0]) / f64::from(layout.output[0]);
        layout
            .to_photo
            .map([0, 1].map(|i| f64::from(layout.output[i]) / 2.0 + at[i] / zoom))
    }

    #[test]
    fn reframing_keeps_the_photo_under_the_fingers() {
        for flip_x in [false, true] {
            for (turns, vertical) in [(0, 0.0), (1, 0.0), (2, 15.0)] {
                let geometry = Geometry {
                    turns,
                    flip_x,
                    vertical,
                    straighten: 5.0,
                    size: [0.4, 0.3],
                    ..Default::default()
                };
                let start = Layout::new(PHOTO, &geometry);
                let change = Reframe {
                    straighten: 17.0,
                    zoom: 1.5,
                    from: [100.0, -50.0],
                    to: [160.0, 20.0],
                };
                let next = geometry.reframed(PHOTO, &change);
                let before = seen(&geometry, &start, change.from);
                let after = seen(&next, &start, change.to);
                let off = (before[0] - after[0]).hypot(before[1] - after[1]);
                assert!(off < 2.0, "{before:?} {after:?}");
                let output = Layout::new(PHOTO, &next).output;
                for axis in 0..2 {
                    let zoom = f64::from(start.output[axis]) / f64::from(output[axis]);
                    assert!((zoom - 1.5).abs() < 0.01, "{zoom}");
                }
            }
        }
    }

    #[test]
    fn reframing_stops_at_the_edges_of_the_photo() {
        for straighten in [0.0, -20.0, 45.0] {
            for to in [[9000.0, 0.0], [-9000.0, 9000.0], [0.0, -9000.0]] {
                let geometry = Geometry {
                    straighten,
                    size: [0.3, 0.3],
                    ..Default::default()
                };
                let start = Layout::new(PHOTO, &geometry).output;
                let mut change = Reframe {
                    straighten,
                    zoom: 1.0,
                    from: [0.0; 2],
                    to,
                };
                // It moves to the edge without getting smaller.
                let moved = Layout::new(PHOTO, &geometry.reframed(PHOTO, &change));
                for (a, b) in moved.output.into_iter().zip(start) {
                    assert!(a.abs_diff(b) <= 1, "{:?} {start:?}", moved.output);
                }
                // Zooming out ends at the largest crop of the same shape.
                change.zoom = 0.01;
                let whole = Layout::new(PHOTO, &geometry.reframed(PHOTO, &change));
                let [w, h] = whole.output.map(f64::from);
                let shape = f64::from(start[0]) / f64::from(start[1]);
                assert!((w / h - shape).abs() < 0.01 && w > 1500.0);
                let [left, top, right, bottom] = whole.to_photo.bounds([0.0, 0.0, w, h]);
                assert!(left > -1.0 && top > -1.0 && right < 4001.0 && bottom < 3001.0);
            }
        }
    }

    #[test]
    fn pinching_the_whole_photo_out_changes_nothing() {
        let change = Reframe {
            straighten: 0.0,
            zoom: 0.5,
            from: [300.0, 200.0],
            to: [-100.0, 80.0],
        };
        for photo in [PHOTO, [12000, 9001]] {
            let geometry = Geometry::default().reframed(photo, &change);
            assert_eq!(geometry, Geometry::default());
        }
    }

    #[test]
    fn straightening_and_back_restores_the_crop() {
        let crop = Geometry {
            size: [0.4, 0.2],
            center: [0.25, 0.7],
            ..Default::default()
        };
        for geometry in [Geometry::default(), crop] {
            let mut turned = geometry;
            for step in (1..=60).chain((0..60).rev()) {
                turned = turned.straightened(PHOTO, step as f32 / 2.0);
            }
            let [before, after] = [geometry, turned].map(|g| Layout::new(PHOTO, &g));
            assert_eq!(before.output, after.output);
            for axis in 0..2 {
                assert!((before.origin[axis] - after.origin[axis]).abs() < 0.5);
            }
        }
    }
}
