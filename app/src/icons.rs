//! Line icons, drawn in a square of 24 units.

use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Icon {
    Down,
    Back,
    Delete,
    Close,
    Undo,
    Redo,
    Compare,
    Check,
    Rotate,
    FlipX,
    FlipY,
    Auto,
    Lens,
    Film,
    Adjust,
    Share,
    Looks,
    Print,
    Table,
    Camera,
    Download,
}

/// Points along a cubic curve, without the first one.
pub fn cubic(points: [[f32; 2]; 4], steps: usize) -> impl Iterator<Item = [f32; 2]> {
    (1..=steps).map(move |step| {
        let t = step as f32 / steps as f32;
        let s = 1.0 - t;
        let weights = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
        std::array::from_fn(|axis| (0..4).map(|i| weights[i] * points[i][axis]).sum())
    })
}

impl Icon {
    /// The icon as connected lines.
    pub fn lines(self) -> Vec<Vec<[f32; 2]>> {
        let line = |points: &[f32]| points.chunks_exact(2).map(|p| [p[0], p[1]]).collect();
        let circle = |x: f32, y: f32, radius: f32| {
            (0..=20)
                .map(|i| (i as f32 / 20.0 * TAU).sin_cos())
                .map(|(sin, cos)| [x + radius * cos, y + radius * sin])
                .collect()
        };
        let curve = |from: [f32; 2], a: [f32; 2], b: [f32; 2], to: [f32; 2]| {
            std::iter::once(from)
                .chain(cubic([from, a, b, to], 10))
                .collect::<Vec<_>>()
        };
        match self {
            // Two overlapping pictures.
            Icon::Looks => vec![
                line(&[4., 8., 15., 8., 15., 20., 4., 20., 4., 8.]),
                line(&[8., 8., 8., 4., 20., 4., 20., 16., 15., 16.]),
            ],
            // A picture on its paper.
            Icon::Print => vec![
                line(&[4., 3., 20., 3., 20., 21., 4., 21., 4., 3.]),
                line(&[7.5, 6.5, 16.5, 6.5, 16.5, 15., 7.5, 15., 7.5, 6.5]),
            ],
            Icon::Table => vec![
                line(&[2.5, 9., 21.5, 9., 21.5, 12., 2.5, 12., 2.5, 9.]),
                line(&[5., 12., 5., 20.5]),
                line(&[19., 12., 19., 20.5]),
                line(&[8., 9., 9.5, 5., 16., 5., 14.5, 9.]),
            ],
            Icon::Share => vec![
                circle(17.5, 5.5, 2.5),
                circle(6.5, 12., 2.5),
                circle(17.5, 18.5, 2.5),
                line(&[15.3, 6.8, 8.7, 10.7]),
                line(&[8.7, 13.3, 15.3, 17.2]),
            ],
            Icon::Camera => vec![
                line(&[
                    3., 7.5, 7.5, 7.5, 9., 4.5, 15., 4.5, 16.5, 7.5, 21., 7.5, 21., 19.5, 3., 19.5,
                    3., 7.5,
                ]),
                circle(12., 13., 3.8),
            ],
            Icon::Download => vec![
                line(&[12., 3.5, 12., 15.]),
                line(&[7., 10.5, 12., 15.5, 17., 10.5]),
                line(&[4., 16., 4., 20., 20., 20., 20., 16.]),
            ],
            Icon::Down => vec![line(&[5., 9., 12., 16., 19., 9.])],
            Icon::Back => vec![line(&[15., 5., 8., 12., 15., 19.])],
            Icon::Delete => vec![
                line(&[4., 6.5, 20., 6.5]),
                line(&[9., 6., 9., 3.5, 15., 3.5, 15., 6.]),
                line(&[6., 7., 7., 20.5, 17., 20.5, 18., 7.]),
                line(&[10., 11., 10., 16.5]),
                line(&[14., 11., 14., 16.5]),
            ],
            Icon::Close => vec![line(&[6., 6., 18., 18.]), line(&[18., 6., 6., 18.])],
            Icon::Undo => vec![
                line(&[8., 5., 3., 10., 8., 15.]),
                line(&[3., 10., 13., 10.]),
                curve([13., 10.], [18., 10.], [21., 13.], [21., 17.]),
            ],
            Icon::Redo => vec![
                line(&[16., 5., 21., 10., 16., 15.]),
                line(&[21., 10., 11., 10.]),
                curve([11., 10.], [6., 10.], [3., 13.], [3., 17.]),
            ],
            Icon::Compare => vec![
                line(&[9., 5., 4., 5., 4., 19., 9., 19.]),
                line(&[15., 5., 20., 5., 20., 19., 15., 19.]),
                line(&[12., 3., 12., 21.]),
            ],
            Icon::Check => vec![line(&[4., 12., 9., 17., 20., 6.])],
            Icon::Rotate => vec![
                line(&[4., 3., 4., 10., 11., 10.]),
                curve([4., 10.], [6., 3.], [16., 3.], [20., 10.]),
                curve([20., 10.], [24., 19.], [11., 24.], [6., 17.]),
            ],
            Icon::FlipX => vec![
                line(&[12., 3., 12., 21.]),
                line(&[9., 6., 3., 18., 9., 18., 9., 6.]),
                line(&[15., 6., 21., 18., 15., 18., 15., 6.]),
            ],
            Icon::FlipY => vec![
                line(&[3., 12., 21., 12.]),
                line(&[6., 9., 18., 3., 18., 9., 6., 9.]),
                line(&[6., 15., 18., 21., 18., 15., 6., 15.]),
            ],
            Icon::Auto => vec![
                line(&[
                    11., 4., 12.8, 10.2, 19., 12., 12.8, 13.8, 11., 20., 9.2, 13.8, 3., 12., 9.2,
                    10.2, 11., 4.,
                ]),
                line(&[19., 2.5, 19., 7.5]),
                line(&[16.5, 5., 21.5, 5.]),
            ],
            Icon::Lens => vec![
                circle(12., 12., 8.5),
                line(&[12., 3.5, 15., 11.]),
                line(&[19.4, 7.8, 12.8, 13.6]),
                line(&[19.4, 16.2, 10.2, 15.]),
                line(&[12., 20.5, 9., 13.]),
                line(&[4.6, 16.2, 11.2, 10.4]),
                line(&[4.6, 7.8, 13.8, 9.]),
            ],
            Icon::Film => {
                let mut lines = vec![
                    line(&[5., 4., 19., 4., 19., 20., 5., 20., 5., 4.]),
                    line(&[8.5, 4., 8.5, 20.]),
                    line(&[15.5, 4., 15.5, 20.]),
                ];
                for y in [8., 12., 16.] {
                    lines.push(line(&[5., y, 8.5, y]));
                    lines.push(line(&[15.5, y, 19., y]));
                }
                lines
            }
            Icon::Adjust => [(7., 15.), (12., 9.), (17., 13.)]
                .into_iter()
                .flat_map(|(y, x)| {
                    [
                        line(&[4., y, x - 2.5, y]),
                        line(&[x + 2.5, y, 20., y]),
                        circle(x, y, 2.5),
                    ]
                })
                .collect(),
        }
    }
}
