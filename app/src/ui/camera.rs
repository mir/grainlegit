//! Where the photo is on the screen.

use super::{Screen, Ui};
use crate::geometry::Layout;
use crate::scene::Rect;
use crate::state::Mode;
use grainlegit_renderer::View;

impl Ui {
    /// Size of the edited frame with its border, or of the uncropped one while cropping.
    pub(super) fn frame(&self) -> [u32; 2] {
        let picture = self.picture();
        match self.state.mode {
            Some(Mode::Crop { .. }) => picture,
            _ => self.state.edit.framed(picture),
        }
    }

    /// Width of the border around the picture, in pixels.
    pub(super) fn inset(&self) -> u32 {
        (self.frame()[0] - self.picture()[0]) / 2
    }

    /// The same as [Self::frame] without a border.
    pub(super) fn picture(&self) -> [u32; 2] {
        let Some(photo) = self.photo() else {
            return [1; 2];
        };
        match self.state.mode {
            Some(Mode::Crop { geometry, .. }) => {
                Layout::new(photo, &geometry.without_crop()).output
            }
            _ => Layout::new(photo, &self.state.edit.geometry).output,
        }
    }

    /// Where the photo can be: everything above the controls.
    pub(super) fn area(&self) -> Rect {
        let top = self.insets[0];
        let bottom = self.size[1] - self.insets[1] - self.dock_height();
        Rect::new(0.0, top, self.size[0], (bottom - top).max(1.0))
    }

    /// Scale at which the whole frame shows.
    pub(super) fn fit(&self) -> f32 {
        let frame = self.frame().map(|v| v as f32);
        let area = self.area();
        (area.width / frame[0]).min(area.height / frame[1]).min(1.0)
    }

    /// The largest scale. A pixel of the photo is then as large as one of a plain screen, so that also
    /// a small photo comes closer, and grain can be looked at.
    pub(super) fn closest(&self) -> f32 {
        self.density.max(1.0)
    }

    /// Whether there is something that the controls act on.
    pub(super) fn ready(&self) -> bool {
        self.screen != Screen::Opening
    }

    pub(super) fn can_zoom(&self) -> bool {
        self.state.mode.is_none()
    }

    /// The camera that shows the crop as large as fits, in the middle.
    pub(super) fn crop_camera(&self) -> Option<([f32; 2], f32)> {
        let (whole, crop) = self.crop_layouts()?;
        let area = self.area();
        // Room for the fingers around the handles.
        let area = area.inset(
            self.dp(36.0).min(area.width / 3.0),
            self.dp(60.0).min(area.height / 3.0),
        );
        let [width, height] = crop.output.map(|v| v as f32);
        let center = [0, 1].map(|i| (crop.center()[i] - whole.origin[i]) as f32);
        Some((center, (area.width / width).min(area.height / height)))
    }

    /// Frame pixel in the middle of the area, and the scale.
    pub(super) fn camera(&self) -> ([f32; 2], f32) {
        if let Some((center, scale)) = self.crop_camera() {
            // After a corner moved, the view glides from where it was held.
            let (held, held_scale) = self.crop_held;
            let share = self.crop_hold.value;
            return if share == 0.0 {
                (center, scale)
            } else {
                (
                    [0, 1].map(|i| center[i] + (held[i] - center[i]) * share),
                    scale * (held_scale / scale).powf(share),
                )
            };
        }
        let frame = self.frame().map(|v| v as f32);
        let fit = self.fit();
        let (center, scale) = match self.zoom {
            Some(zoom) if self.can_zoom() => zoom,
            _ => (frame.map(|v| v / 2.0), fit),
        };
        let scale = scale.clamp(fit, self.closest());
        let area = self.area();
        let area = [area.width, area.height];
        let center = std::array::from_fn(|i| {
            let half = area[i] / scale / 2.0;
            if 2.0 * half >= frame[i] {
                frame[i] / 2.0
            } else {
                center[i].clamp(half, frame[i] - half)
            }
        });
        (center, scale)
    }

    pub(super) fn view(&self) -> View {
        let (center, scale) = self.camera();
        let middle = self.area().center();
        // The photo is drawn under the controls too, so the target's middle is elsewhere.
        let mut center: [f32; 2] =
            std::array::from_fn(|i| center[i] + (self.size[i] / 2.0 - middle[i]) / scale);
        center[0] -= self.slide.value / scale;
        if scale == 1.0 {
            // Frame pixels cover exactly one screen pixel each.
            center = [0, 1].map(|i| (center[i] - self.size[i] / 2.0).round() + self.size[i] / 2.0);
        }
        let warp = match (self.state.mode, self.photo()) {
            (Some(Mode::Crop { geometry, .. }), Some(photo)) => {
                let layout = Layout::new(photo, &geometry.without_crop());
                Some(layout.to_photo.floats())
            }
            _ => None,
        };
        View {
            viewport: self.size.map(|v| v as u32),
            center,
            scale,
            compare: self.comparing,
            warp,
        }
    }

    pub(super) fn to_frame(&self, at: [f32; 2]) -> [f32; 2] {
        let (center, scale) = self.camera();
        let middle = self.area().center();
        [0, 1].map(|i| center[i] + (at[i] - middle[i]) / scale)
    }

    pub(super) fn to_screen(&self, at: [f32; 2]) -> [f32; 2] {
        let (center, scale) = self.camera();
        let middle = self.area().center();
        [0, 1].map(|i| middle[i] + (at[i] - center[i]) * scale)
    }

    pub(super) fn photo_rect(&self) -> Rect {
        let frame = self.frame().map(|v| v as f32);
        let [x, y] = self.to_screen([0.0; 2]);
        let (_, scale) = self.camera();
        Rect::new(x, y, frame[0] * scale, frame[1] * scale)
    }

    /// The whole photo and the crop, while cropping.
    fn crop_layouts(&self) -> Option<(Layout, Layout)> {
        let (Some(Mode::Crop { geometry, .. }), Some(photo)) = (self.state.mode, self.photo())
        else {
            return None;
        };
        let whole = Layout::new(photo, &geometry.without_crop());
        Some((whole, Layout::new(photo, &geometry)))
    }

    /// The crop on the screen, and the whole photo.
    pub(super) fn crop_window(&self) -> Option<(Rect, Rect)> {
        let (whole, crop) = self.crop_layouts()?;
        let bounds = self.photo_rect();
        let (_, scale) = self.camera();
        let [x, y] = [0, 1].map(|i| (crop.origin[i] - whole.origin[i]) as f32 * scale);
        let [width, height] = crop.output.map(|v| v as f32 * scale);
        Some((Rect::new(bounds.x + x, bounds.y + y, width, height), bounds))
    }
}
