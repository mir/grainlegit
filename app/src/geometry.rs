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
        let flip = |flip| if flip { -1.0 } else { 1.0 };
        let turned = Matrix::rotate(f64::from(geometry.turns * 90))
            .then(Matrix::scale(flip(geometry.flip_x), flip(geometry.flip_y)));
        let [left, top, right, bottom] = turned.bounds(full);
        let turned = turned.then(Matrix::translate(-left, -top));
        let [w, h] = [right - left, bottom - top];
        let corners = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
        let tilted = corners.map(|[x, y]| {
            let [x, y] = [x - w / 2.0, y - h / 2.0];
            let tilt =
                x / w * f64::from(geometry.horizontal) + y / h * f64::from(geometry.vertical);
            let scale = 1.0 + tilt / 90.0;
            [x / scale + w / 2.0, y / scale + h / 2.0]
        });
        let transform = turned
            .then(Matrix::quad(corners, tilted))
            .then(Matrix::translate(-w / 2.0, -h / 2.0))
            .then(Matrix::rotate(geometry.straighten.into()))
            .then(Matrix::translate(w / 2.0, h / 2.0));
        let inverse = transform.inverse();
        let bounds = transform.bounds(full);
        let extent = [bounds[2] - bounds[0], bounds[3] - bounds[1]];
        let ratio = [0.0, w / h, 1.0, 0.8, 1.5, 4.0 / 3.0, 16.0 / 9.0][geometry.ratio];
        let mut span: [f64; 2] =
            std::array::from_fn(|axis| extent[axis] * f64::from(geometry.size[axis]));
        if ratio > 0.0 {
            span[0] = span[0].min(span[1] * ratio);
            span[1] = span[0] / ratio;
        }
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
}
