//! Where the photo is on the screen.

use super::{Screen, Ui};
use crate::geometry::Layout;
use crate::scene::Rect;
use crate::state::Mode;
use grainlegit_renderer::View;

impl Ui {
    /// Size of the edited frame, or of the uncropped one while cropping.
    pub(super) fn frame(&self) -> [u32; 2] {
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
        let area = if matches!(self.state.mode, Some(Mode::Crop { .. })) {
            // Room for the fingers around the handles.
            area.inset(
                self.dp(36.0).min(area.width / 3.0),
                self.dp(60.0).min(area.height / 3.0),
            )
        } else {
            area
        };
        (area.width / frame[0]).min(area.height / frame[1]).min(1.0)
    }

    /// Whether there is something that the controls act on.
    pub(super) fn ready(&self) -> bool {
        self.screen != Screen::Opening
    }

    pub(super) fn can_zoom(&self) -> bool {
        matches!(self.state.mode, None | Some(Mode::Erase))
    }

    /// Frame pixel in the middle of the area, and the scale.
    pub(super) fn camera(&self) -> ([f32; 2], f32) {
        let frame = self.frame().map(|v| v as f32);
        let fit = self.fit();
        let (center, scale) = match self.zoom {
            Some(zoom) if self.can_zoom() => zoom,
            _ => (frame.map(|v| v / 2.0), fit),
        };
        let scale = scale.clamp(fit, 1.0);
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

    /// The crop on the screen.
    pub(super) fn crop_window(&self) -> Option<(Rect, Rect)> {
        let (Some(Mode::Crop { geometry, .. }), Some(photo)) = (self.state.mode, self.photo())
        else {
            return None;
        };
        let whole = Layout::new(photo, &geometry.without_crop());
        let crop = Layout::new(photo, &geometry);
        let bounds = self.photo_rect();
        let (_, scale) = self.camera();
        let [x, y] = [0, 1].map(|i| (crop.origin[i] - whole.origin[i]) as f32 * scale);
        let [width, height] = crop.output.map(|v| v as f32 * scale);
        Some((Rect::new(bounds.x + x, bounds.y + y, width, height), bounds))
    }
}
